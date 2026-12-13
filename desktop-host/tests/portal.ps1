param(
    [ValidateRange(1,3600)][int]$Seconds=30,
    [switch]$Picker,
    [ValidateSet('release','speed')][string]$Profile='release'
)
$ErrorActionPreference='Stop'
$project=Split-Path $PSScriptRoot -Parent
$exe=Get-Item (Join-Path $project "target\$Profile\DesktopTiles.exe")
$out=Join-Path $project ("target\portal-"+[guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory $out | Out-Null
Write-Output $out
Add-Type -Path (Join-Path $PSScriptRoot 'Probe.cs')
Add-Type -Path (Join-Path $PSScriptRoot 'Render.cs')
Add-Type -AssemblyName System.Drawing
$frames=[ordered]@{}
$checks=[Collections.Generic.List[string]]::new()
$h=[IntPtr]::Zero
$proc=$null
function Assert-Probe([bool]$ok,[string]$test){
    if(!$ok){throw $test}
    $checks.Add($test)
}
function Send-Probe([uint32]$msg,[int]$wp=0,[int]$lp=0){
    if($proc.HasExited -or [Probe]::Pid($h) -ne $proc.Id){throw "Own HWND lost, exit $($proc.ExitCode)"}
    $r=[IntPtr]::Zero
    if(![Probe]::SendMessageTimeoutW($h,$msg,$wp,$lp,2,2500,[ref]$r).ToInt64()){throw "Timeout $msg"}
    $r.ToInt64()
}

function Get-Counters{
    $keys='Frames','Status','Items','First','End','Selection','Requested','Decoded','Cache','Scans','Opened','Sort','Dpi','MaxRow','VisibleFolders','Requests','Draws','Live','Batches','Overflows','Records','Patches','FirstSize','FirstModified','WatcherWakeups'
    $result=[ordered]@{}
    for($n=0;$n -lt $keys.Count;$n++){$result[$keys[$n]]=Send-Probe 0x800A $n}
    return $result
}
function Wait-Value([int]$key,[long]$expected){
    for($i=0;$i -lt 200;$i++){
        if((Send-Probe 0x800A $key) -eq $expected){return}
        Start-Sleep -Milliseconds 25
    }
    throw "Wait for $key = $expected failed $((Get-Counters)|ConvertTo-Json -Compress)"
}
function Send-Mouse([uint32]$msg,[double]$x,[double]$y,[int]$buttons=0){
    $xy=([int]($y*$scale) -shl 16) -bor [int]($x*$scale)
    [void](Send-Probe $msg $buttons $xy)
}
function Click-Card([double]$x,[double]$y){
    Send-Mouse 513 $x $y 1
    Send-Mouse 514 $x $y
}
function Get-Resources{
    $proc.Refresh()
    [ordered]@{Gdi=[Probe]::GetGuiResources($proc.Handle,0);User=[Probe]::GetGuiResources($proc.Handle,1)
        Handles=$proc.HandleCount;Threads=$proc.Threads.Count;WorkingSet=$proc.WorkingSet64
        PrivateBytes=$proc.PrivateMemorySize64;CpuMs=$proc.TotalProcessorTime.TotalMilliseconds}
}
function Get-Bounds {
    $r=[int[]]::new(4)
    if(![Probe]::GetWindowRect($h,$r)){throw 'No window bounds'}
    return $r
}
function Save-Frame([string]$name){
    $r=Get-Bounds
    $width=$r[2]-$r[0]
    $height=$r[3]-$r[1]
    if((Send-Probe 0x800D) -ne $width*$height*4){throw "Frame size mismatch for $name"}
    $frames[$name]=[ordered]@{Width=$width;Height=$height}
}
function Export-Frames {
    $stream=[IO.File]::OpenRead((Join-Path $out "$case.bgra"))
    try{
        foreach($name in $frames.Keys){
            $f=$frames[$name]
            $width=$f.Width
            $height=$f.Height
            $bytes=[byte[]]::new(($width*$height*4))
            if($stream.Read($bytes,0,$bytes.Length) -ne $bytes.Length){throw 'Incomplete frame'}
            $pin=[Runtime.InteropServices.GCHandle]::Alloc($bytes,[Runtime.InteropServices.GCHandleType]::Pinned)
            try{
                $bmp=[Drawing.Bitmap]::new($width,$height,($width*4),[Drawing.Imaging.PixelFormat]::Format32bppPArgb,$pin.AddrOfPinnedObject())
                try{$bmp.Save((Join-Path $out "$name.png"),[Drawing.Imaging.ImageFormat]::Png)}
                finally{$bmp.Dispose()}
            }finally{$pin.Free()}
            $f.CornerAlpha=[int]$bytes[3]
            $f.InsideAlpha=[int]$bytes[(($width*10+40)*4+3)]
            if($f.CornerAlpha -ne 0 -or $f.InsideAlpha -ne 240){throw "Unexpected alpha on $name"}
        }
        if($stream.Position -ne $stream.Length){throw 'Unexpected bytes after final frame'}
    }finally{$stream.Dispose()}
}

function Test-Picker([string]$selection){
    Add-Type -Path (Join-Path $PSScriptRoot 'Picker.cs')
    foreach($pick in @($true,$false)){
        $xy=if($pick){([int](245*$scale) -shl 16) -bor [int](235*$scale)}else{([int](28*$scale) -shl 16) -bor [int](32*$scale)}
        if([Probe]::Pid($h) -ne $proc.Id){throw 'Lost test window'}
        [void][Probe]::PostMessageW($h,513,1,$xy)
        [void][Probe]::PostMessageW($h,514,0,$xy)
        $dialog=[IntPtr]::Zero
        try{
            for($n=0;$n -lt 100;$n++){
                Start-Sleep -Milliseconds 50
                $dialog=[Probe]::FindWindowExW(0,0,'#32770','选择要显示的本地文件夹')
                if($dialog.ToInt64() -and [Probe]::Pid($dialog) -eq $proc.Id -and [Probe]::GetWindow($dialog,4) -eq $h -and [Probe]::IsWindowVisible($dialog)){break}
                $dialog=[IntPtr]::Zero
            }
            Assert-Probe ($dialog.ToInt64() -ne 0) 'Folder picker is owned by the portal'
            if($pick){
                Start-Sleep -Milliseconds 500
                Assert-Probe ([Picker]::SetFolder($dialog,$proc.Id,$selection)) 'Set local Unicode path in native folder picker'
            }
            if([Probe]::Pid($dialog) -ne $proc.Id){throw 'Lost owned dialog'}
            $button=if($pick){1}else{2}
            Start-Sleep -Milliseconds 250
            $ctrl=[Picker]::GetDlgItem($dialog,$button)
            if([Probe]::Pid($ctrl) -ne $proc.Id){throw "No owned dialog button $button"}
            [void][Probe]::PostMessageW($ctrl,0xF5,0,0)
            for($i=0;$i -lt 40 -and [Probe]::IsWindowVisible($dialog);$i++){Start-Sleep -Milliseconds 50}
            if($pick -and [Probe]::IsWindowVisible($dialog) -and [Probe]::Pid($ctrl) -eq $proc.Id){
                [void][Probe]::PostMessageW($ctrl,0xF5,0,0)
                for($i=0;$i -lt 40 -and [Probe]::IsWindowVisible($dialog);$i++){Start-Sleep -Milliseconds 50}
            }
            Assert-Probe (![Probe]::IsWindowVisible($dialog)) "Picker completed with button $button"
            Wait-Value 2 14
            Assert-Probe ((Send-Probe 0x800A 9) -eq 1) "Picker accepted folder once, cancel preserves binding ($button)"
        }finally{
            if($dialog.ToInt64() -and [Probe]::Pid($dialog) -eq $proc.Id -and [Probe]::GetWindow($dialog,4) -eq $h){
                [void][Probe]::PostMessageW($dialog,273,2,0)
                Start-Sleep -Milliseconds 100
            }
        }
    }
}
function Test-Window([string]$case,[string]$path,[int]$expected,[scriptblock]$test){
    $frames=[ordered]@{}
    $h=[IntPtr]::Zero
    $argsList='--diagnostics'
    if($path){$argsList+=' "'+$path+'"'}
    $proc=Start-Process -FilePath $exe.FullName -ArgumentList $argsList -PassThru -WindowStyle Hidden -RedirectStandardOutput (Join-Path $out "$case.bgra")
    try{
        for($n=0;$n -lt 125;$n++){
            Start-Sleep -Milliseconds 40
            if($proc.HasExited){throw "Startup failed $case $($proc.ExitCode)"}
            do{
                $h=[Probe]::FindWindowExW(0,$h,'DesktopTiles.FolderPortal','DesktopTiles')
            }until($h -eq [IntPtr]::Zero -or [Probe]::Pid($h) -eq $proc.Id)
            if($h -ne [IntPtr]::Zero){break}
        }
        if(!$h.ToInt64()){throw 'Missing portal window'}
        Wait-Value 1 $expected
        Start-Sleep -Milliseconds 180
        $scale=[RenderProbe]::GetDpiForWindow($h)/96.0
        $start=Get-Counters
        Assert-Probe ($start.Frames -ge 1 -and $start.Status -eq $expected) "$case state and first frame"
        Save-Frame $case
        & $test
        $end=Get-Counters
        [void](Send-Probe 16)
        if(!$proc.WaitForExit(3000) -or $proc.ExitCode -ne 0){throw "Bad exit $case"}
        Export-Frames
        $cases[$case]=[ordered]@{Start=$start;End=$end;Images=$frames}
    }finally{
        if(!$proc.HasExited -and $h -ne [IntPtr]::Zero -and [Probe]::Pid($h) -eq $proc.Id){
            [void][Probe]::PostMessageW($h,16,0,0)
            [void]$proc.WaitForExit(2500)
        }
        $proc.Dispose()
    }
}
$previous=[Probe]::SetThreadDpiAwarenessContext(-4)
$cases=[ordered]@{}
$stats=[ordered]@{}
try{
    $sample=Join-Path $out '设计工作室'
    $empty=Join-Path $out '空目录'
    $launch=Join-Path $out 'Launch test'
    $many=Join-Path $out 'Large'
    foreach($dir in $sample,$empty,$launch,$many){[void][IO.Directory]::CreateDirectory($dir)}
    foreach($folder in '交付资料','图标与插画','原型设计'){[void][IO.Directory]::CreateDirectory((Join-Path $sample $folder))}
    $names=@('01 项目日程.txt','02 设计方案.pdf','03 交互说明.docx','04 背景.png','05 线框图.svg','06 预算.xlsx','07 产品介绍.pptx','08 桌面磁贴设计规范与交付清单.md','09 源文件.zip','10 设计资料.txt')
    $stamp=[DateTime]::UtcNow.AddHours(-1)
    for($i=0;$i -lt $names.Count;$i++){
        $item=Join-Path $sample $names[$i]
        [IO.File]::WriteAllBytes($item,[byte[]]::new(($names.Count-$i)))
        [IO.File]::SetLastWriteTimeUtc($item,$stamp.AddMinutes($i))
    }
    Test-Window 'sample' $sample 3 {
        Assert-Probe ($start.Items -eq 13 -and $start.VisibleFolders -eq 3 -and $start.End -eq 12) 'Files and subfolders from disk'
        Wait-Value 7 $start.Requested
        Assert-Probe ($start.Requested -ge 2 -and $start.Requested -lt 12) 'Native type icons shared across visible items'
        Click-Card 399 110
        Wait-Value 5 4
        Start-Sleep -Milliseconds 80
        Save-Frame 'selected'
        Click-Card 354 29
        Wait-Value 1 3
        Assert-Probe ((Send-Probe 0x800A 5) -eq 13 -and (Send-Probe 0x800A 11) -eq 1) 'Modified time sort preserves selected file'
        Click-Card 354 29
        Wait-Value 1 3
        Assert-Probe ((Send-Probe 0x800A 5) -eq 4 -and (Send-Probe 0x800A 11) -eq 2) 'Size sort preserves selected file'
        Click-Card 354 29
        Wait-Value 1 3
        Assert-Probe ((Send-Probe 0x800A 11) -eq 0 -and (Send-Probe 0x800A 9) -eq 1) 'Name sort without rescanning'
        [IO.File]::WriteAllText((Join-Path $sample '新建文件.txt'),'test')
        Click-Card 407 28
        Wait-Value 2 14
        Assert-Probe ((Send-Probe 0x800A 9) -eq 2) 'Refresh picks up added file'
    }
    Test-Window 'welcome' '' 0 {
        if($Picker){Test-Picker $sample}
    }
    Test-Window 'empty' $empty 2 {}
    Test-Window 'missing' (Join-Path $out 'absent') 4 {}
    Test-Window 'unsupported' '\\offline.invalid\blocked' 6 {}
    $denied=Join-Path $out 'denied'
    [void][IO.Directory]::CreateDirectory($denied)
    $original=Get-Acl -LiteralPath $denied
    $restricted=Get-Acl -LiteralPath $denied
    $self=[Security.Principal.WindowsIdentity]::GetCurrent().User
    $deny=[Security.AccessControl.FileSystemAccessRule]::new($self,'ListDirectory','Deny')
    $restricted.AddAccessRule($deny)
    try{
        # Limit the ACL change to a new empty fixture and restore the saved descriptor.
        Set-Acl -LiteralPath $denied -AclObject $restricted
        Test-Window 'denied' $denied 5 {}
    }finally{ Set-Acl -LiteralPath $denied -AclObject $original }
    $marker=Join-Path $launch '0 测试程序 & 1.exe'
    $opened=[IO.Path]::ChangeExtension($marker,'opened')
    $binary=Join-Path $out 'marker.exe'
    rustc --edition 2024 -C target-feature=+crt-static (Join-Path $PSScriptRoot 'fixtures/portal_marker.rs') -o $binary
    if($LASTEXITCODE -or !(Test-Path -LiteralPath $binary)){throw 'Cannot build launch fixture'}
    Copy-Item -LiteralPath $binary -Destination $marker
    Test-Window 'launch' $launch 3 {
        Wait-Value 7 1
        Assert-Probe ($start.Items -eq 1 -and (Get-FileHash -LiteralPath $marker).Hash -eq (Get-FileHash -LiteralPath $binary).Hash) 'Only the freshly built marker is in the launch directory'
        Click-Card 65 116
        Wait-Value 5 1
        Assert-Probe (!(Test-Path -LiteralPath $opened) -and (Send-Probe 0x800A 10) -eq 0) 'Selection alone does not execute a file'
        Send-Mouse 515 65 116 1
        Send-Mouse 514 65 116
        Wait-Value 10 1
        for($i=0;$i -lt 100 -and !(Test-Path -LiteralPath $opened);$i++){Start-Sleep -Milliseconds 30}
        Assert-Probe (Test-Path -LiteralPath $opened) 'ShellExecuteExW launched the exact Unicode test executable'
    }
    $live=Join-Path $out '同步测试'
    $aside=Join-Path $out '已移走'
    [void][IO.Directory]::CreateDirectory($live)
    Test-Window 'live' $live 2 {
        Assert-Probe ($start.Live -eq 1 -and $start.Scans -eq 1) 'Watcher armed for empty folder'
        $a=Join-Path $live '草稿.txt'
        $b=Join-Path $live '定稿.txt'
        $sub=Join-Path $live '资料'
        [IO.File]::WriteAllText($a,'aa')
        Wait-Value 2 1
        Wait-Value 22 2
        Click-Card 65 110
        Wait-Value 5 1
        $initial=Get-Counters
        [IO.File]::AppendAllText($a,'bb')
        Wait-Value 22 4
        $stamp=[DateTime]::UtcNow.AddHours(-6)
        [IO.File]::SetLastWriteTimeUtc($a,$stamp)
        Wait-Value 23 ([IO.File]::GetLastWriteTimeUtc($a).ToFileTimeUtc())
        $modified=Get-Counters
        Assert-Probe ($modified.Patches -gt $initial.Patches -and $modified.Selection -eq 1) 'Metadata and size update preserves selection'
        [void][IO.Directory]::CreateDirectory($sub)
        Wait-Value 14 1
        Wait-Value 5 2
        Assert-Probe ((Send-Probe 0x800A 2) -eq 2) 'Subfolder creation repositions selection'
        [IO.File]::Move($a,$b)
        Wait-Value 5 0
        Start-Sleep -Milliseconds 150
        Save-Frame 'renamed'
        $renamed=Get-Counters
        Assert-Probe ($renamed.Scans -eq 1 -and $renamed.Items -eq 2) 'Rename clears stale selection without scanning'
        [IO.File]::Delete($b)
        [IO.Directory]::Delete($sub)
        Wait-Value 1 2
        $removed=Get-Counters
        Assert-Probe ($removed.Items -eq 0 -and $removed.Scans -eq 1) 'Deletion returns to empty state incrementally'
        Start-Sleep -Milliseconds 250
        $beforeSibling=Get-Counters
        [void][IO.Directory]::CreateDirectory((Join-Path $out 'sibling'))
        [IO.File]::WriteAllText((Join-Path $empty 'unrelated.txt'),'unrelated')
        Start-Sleep -Milliseconds 550
        $afterSibling=Get-Counters
        Assert-Probe ($beforeSibling.Requests -eq $afterSibling.Requests -and $beforeSibling.Frames -eq $afterSibling.Frames -and $beforeSibling.Scans -eq $afterSibling.Scans) 'Sibling changes do not invalidate the card'
        [IO.Directory]::Move($live,$aside)
        Wait-Value 1 4
        Assert-Probe ((Send-Probe 0x800A 17) -eq 0) 'Moved root becomes unavailable'
        [void][IO.Directory]::CreateDirectory($live)
        [IO.File]::WriteAllText((Join-Path $live '已恢复.txt'),'back')
        Wait-Value 1 3
        Wait-Value 17 1
        Start-Sleep -Milliseconds 180
        Save-Frame 'recovered'
        $recovered=Get-Counters
        Assert-Probe ($recovered.Items -eq 1 -and $recovered.Scans -gt $removed.Scans) 'Parent notification reattaches and rescans'
        [IO.File]::WriteAllText((Join-Path $live '第二份.txt'),'two')
        Wait-Value 2 2
        Assert-Probe ((Send-Probe 0x800A 9) -eq $recovered.Scans) 'Incremental update after recovery'
        $stats.Live=[ordered]@{Created=$initial;Modified=$modified;Renamed=$renamed;Removed=$removed;BeforeSibling=$beforeSibling;AfterSibling=$afterSibling;Recovered=$recovered}
    }
    $access=Join-Path $out 'rights'
    [void][IO.Directory]::CreateDirectory($access)
    $originalAccess=Get-Acl -LiteralPath $access
    $blockedAccess=Get-Acl -LiteralPath $access
    $blockedAccess.AddAccessRule($deny)
    Test-Window 'rights' $access 2 {
        try{
            Set-Acl -LiteralPath $access -AclObject $blockedAccess
            Wait-Value 1 5
            Assert-Probe ((Send-Probe 0x800A 17) -eq 0) 'Revoked folder listing permission detected'
        }finally{
            Set-Acl -LiteralPath $access -AclObject $originalAccess
        }
        Wait-Value 1 2
        Wait-Value 17 1
        Assert-Probe ((Send-Probe 0x800A 17) -eq 1) 'Permission restored automatically'
    }
    $burst=Join-Path $out 'burst'
    [void][IO.Directory]::CreateDirectory($burst)
    Test-Window 'burst' $burst 2 {
        $clock=[Diagnostics.Stopwatch]::StartNew()
        $longest=0
        $during=0
        for($i=0;$i -lt 1800;$i++){
            $a=Join-Path $burst "old-$i"
            $b=Join-Path $burst "新-$i.txt"
            [IO.File]::WriteAllText($a,'change')
            [IO.File]::Move($a,$b)
            if($i%3 -eq 0){[IO.File]::Delete($b)}
            if($i%60 -eq 0){
                $ping=[Diagnostics.Stopwatch]::StartNew()
                $during=Send-Probe 0x800A 18
                $longest=[Math]::Max([double]$longest,$ping.Elapsed.TotalMilliseconds)
            }
        }
        $clock.Stop()
        Wait-Value 2 1200
        Start-Sleep -Milliseconds 650
        $final=Get-Counters
        Assert-Probe ($final.Items -eq 1200 -and $final.Live -eq 1) 'Window converges after 1800 creates, 1800 renames and 600 deletes'
        Assert-Probe ($final.Batches -lt 150 -and $final.Records -gt 0) 'Burst notifications are coalesced'
        $stats.Burst=[ordered]@{ElapsedMs=$clock.Elapsed.TotalMilliseconds;MaxQueryMs=$longest;BatchesDuringWrites=$during;Final=$final}
        Save-Frame 'converged'
    }
    # Unique extensions make one request per visible file measurable.
    $count=4097
    for($i=0;$i -lt $count;$i++){
        $fixture=Join-Path $many ('item-{0:0000}.tile{0:0000}' -f $i)
        [IO.File]::Open($fixture,'CreateNew','Write','None').Dispose()
    }
    Test-Window 'large' $many 3 {
        Assert-Probe ($start.Items -eq $count -and $start.First -eq 0 -and $start.End -eq 12) '4097 real files with only 12 visible'
        Assert-Probe ($start.Requested -eq 12) 'No offscreen initial icon requests'
        Wait-Value 7 12
        [void](Send-Probe 522 (-60 -shl 16))
        Assert-Probe ((Send-Probe 0x800A 3) -eq 0) 'Partial wheel delta accumulated'
        [void](Send-Probe 522 (-60 -shl 16))
        Wait-Value 3 4
        Wait-Value 7 16
        for($page=1;$page -le 12;$page++){
            [void](Send-Probe 522 (-360 -shl 16))
            Wait-Value 7 (16+$page*12)
        }
        $limited=Get-Counters
        Assert-Probe ($limited.Decoded -eq 160 -and $limited.Cache -eq 128) '128 entry icon cache after 160 decodes'
        $stats.Cache=$limited
        for($i=0;$i -lt 60;$i++){[void](Send-Probe 522 (-1080 -shl 16))}
        Send-Mouse 513 461 355 1
        Send-Mouse 514 461 355
        Wait-Value 4 $count
        Click-Card 67 306
        Wait-Value 5 $count
        Start-Sleep -Milliseconds 450
        Save-Frame 'last'
        $bottom=Get-Counters
        Assert-Probe ($bottom.First -eq 4088 -and $bottom.End -eq 4097 -and $bottom.Scans -eq 1) 'Fast scrolling reaches last partial row without rescanning'
        Assert-Probe ($bottom.Cache -le 128 -and $bottom.Decoded -lt $count) 'Old scroll work discarded and cache bounded'
        $stats.Last=$bottom
        $size=Get-Bounds
        $width=$size[2]-$size[0]; $height=$size[3]-$size[1]
        if(![Probe]::SetWindowPos($h,0,0,0,([int](740*$scale)),([int](520*$scale)),0x16)){throw 'Resize failed'}
        Start-Sleep -Milliseconds 300
        $resized=Get-Counters
        Assert-Probe ($resized.End -eq $count -and $resized.End-$resized.First -gt 12 -and $resized.Selection -eq $count) 'Resize preserves selection and clamps viewport'
        $stats.Resized=$resized
        if(![Probe]::SetWindowPos($h,0,0,0,$width,$height,0x16)){throw 'Restore failed'}
        Start-Sleep -Milliseconds 700
        $idle0=Get-Counters
        Assert-Probe ($idle0.Selection -eq $count -and $idle0.End -eq $count) 'Selected last file remains visible after shrinking the window'
        $p0=Get-Resources
        $timer=[Diagnostics.Stopwatch]::StartNew()
        Start-Sleep -Seconds $Seconds
        $timer.Stop()
        $p1=Get-Resources
        $idle1=Get-Counters
        $stats.Idle=[ordered]@{Seconds=$timer.Elapsed.TotalSeconds;Before=$p0;After=$p1;CountersBefore=$idle0;CountersAfter=$idle1}
        foreach($key in 'Frames','Draws','Requests','Scans','Requested','Decoded','Batches','Records','WatcherWakeups'){
            Assert-Probe ($idle0[$key] -eq $idle1[$key]) "Idle $key unchanged"
        }
    }
    $report=[ordered]@{
        Time=[DateTimeOffset]::Now.ToString("o");Windows=[Environment]::OSVersion.Version.ToString()
        Profile=$Profile;Bytes=$exe.Length;SHA256=(Get-FileHash $exe.FullName).Hash
        Cases=$cases;Measures=$stats;Checks=$checks
    }
    $report|ConvertTo-Json -Depth 9|Set-Content -LiteralPath (Join-Path $out 'report.json') -Encoding utf8
    "Passed $($checks.Count) checks on $($cases.Count) windows"
}finally{[void][Probe]::SetThreadDpiAwarenessContext($previous)}

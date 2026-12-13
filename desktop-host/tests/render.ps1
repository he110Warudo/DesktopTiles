param(
    [ValidateRange(1,3600)][int]$Seconds=30,
    [ValidateRange(1,32)][int]$StressBatches=1,
    [ValidateSet('release','speed')][string]$Profile='release'
)
$ErrorActionPreference='Stop'
$project=Split-Path $PSScriptRoot -Parent
$exe=Get-Item (Join-Path $project "target\$Profile\DesktopRenderProbe.exe")
$out=Join-Path $project ("target\render-"+[guid]::NewGuid().ToString('N'))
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
function Read-Stats{
    $keys='Frames','Draws','Requests','Paints','Partials','Targets','Recoveries','Dpi','Selected','Dark','Hover'
    $r=[ordered]@{}
    for($n=0;$n -lt $keys.Count;$n++){$r[$keys[$n]]=Send-Probe 0x800A $n}
    return $r
}
function Wait-Frame([long]$previous){
    for($n=0;$n -lt 100;$n++){
        Start-Sleep -Milliseconds 12
        if((Send-Probe 0x800A 0) -gt $previous){return}
    }
    throw "No frame after #$previous"
}
function Click-Card([int]$x,[int]$y){
    $xy=($y -shl 16) -bor $x
    [void](Send-Probe 513 1 $xy)
    [void](Send-Probe 514 0 $xy)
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
    $stream=[IO.File]::OpenRead((Join-Path $out 'frames.bgra'))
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
$old=[Probe]::SetThreadDpiAwarenessContext(-4)
try{
    $proc=Start-Process $exe.FullName -ArgumentList '--diagnostics' -PassThru -WindowStyle Hidden -RedirectStandardOutput (Join-Path $out 'frames.bgra')
    for($n=0;$n -lt 80;$n++){
        Start-Sleep -Milliseconds 40
        if($proc.HasExited){throw "Early exit $($proc.ExitCode)"}
        do{
            $h=[Probe]::FindWindowExW(0,$h,'DesktopTiles.Phase1','DesktopTiles · 原生渲染验证')
        }until($h -eq [IntPtr]::Zero -or [Probe]::Pid($h) -eq $proc.Id)
        if($h -ne [IntPtr]::Zero){break}
    }
    if($h -eq [IntPtr]::Zero){throw 'No own HWND'}
    Wait-Frame 0
    Start-Sleep -Milliseconds 400
    $start=Read-Stats
    $dpi=[RenderProbe]::GetDpiForWindow($h)
    $scale=$dpi/96.0
    $r=Get-Bounds
    $w=$r[2]-$r[0]
    $height=$r[3]-$r[1]
    Assert-Probe ($start.Dpi -eq $dpi -and $start.Targets -eq 1 -and $start.Frames -ge 1) 'Initial paint at actual window DPI'
    $ex=[Probe]::GetWindowLongW($h,-20)
    Assert-Probe (($ex -band 0x8080088) -eq 0x8080080 -and [Probe]::GetForegroundWindow() -ne $h) 'Layered non-topmost nonactivating tool window'
    Assert-Probe (([Probe]::HitTest($h,($r[0]+[int](60*$scale)),($r[1]+[int](24*$scale))) -eq 2) -and
        ([Probe]::HitTest($h,($r[2]-2),($r[1]+[int]($height/2))) -eq 11)) 'Caption and right edge hit testing'
    Save-Frame system
    $x=[int](100*$scale)
    $y=[int](110*$scale)
    $xy=($y -shl 16) -bor $x
    [void](Send-Probe 0x200 0 $xy)
    Start-Sleep -Milliseconds 100
    [void](Send-Probe 0x2A3)
    Start-Sleep -Milliseconds 80
    $hover=Read-Stats
    Assert-Probe ($hover.Partials -gt $start.Partials -and $hover.Hover -eq 0) 'Enter and leave repaint a clipped region'
    Click-Card $x $y
    Wait-Frame $hover.Frames
    Assert-Probe ((Send-Probe 0x800A 8) -eq 1) 'Body click selects'
    $buttonY=[int](27*$scale)
    Click-Card ($w-[int](69*$scale)) $buttonY
    Start-Sleep -Milliseconds 100
    Assert-Probe ((Send-Probe 0x800A 9) -eq 1) 'Dark theme'
    Save-Frame dark
    $same=Read-Stats
    for($i=0;$i -lt 20;$i++){Click-Card ($w-[int](69*$scale)) $buttonY}
    Start-Sleep -Milliseconds 100
    Assert-Probe ((Send-Probe 0x800A 2) -eq $same.Requests) 'Twenty redundant clicks cause no invalidation'
    Click-Card $x $y
    Click-Card ($w-[int](101*$scale)) $buttonY
    Start-Sleep -Milliseconds 120
    $light=Read-Stats
    Assert-Probe ($light.Dark -eq 0 -and $light.Selected -eq 0) 'Light theme and deselection'
    Save-Frame light
    Click-Card ($w-[int](133*$scale)) $buttonY
    Start-Sleep -Milliseconds 100
    Assert-Probe ((Send-Probe 0x800A 9) -eq $start.Dark) 'System preference restored'
    foreach($target in @(96,144,192,$dpi)){
        $f=Send-Probe 0x800A
        if((Send-Probe 0x800C $target) -ne 1){throw 'Synthetic DPI change failed'}
        Wait-Frame $f
        $rect=Get-Bounds
        Assert-Probe (((Send-Probe 0x800A 7) -eq $target) -and
            ([math]::Abs(($rect[2]-$rect[0])-398*$target/96) -le 1) -and
            ([math]::Abs(($rect[3]-$rect[1])-192*$target/96) -le 1)) "Synthetic WM_DPICHANGED $target"
        if($target -eq 192){Save-Frame dpi192}
    }
    $before=Get-Resources
    $s0=Read-Stats
    $batchResults=[Collections.Generic.List[object]]::new()
    $cycles=32*$StressBatches
    for($i=0;$i -lt $cycles;$i++){
        $f=Send-Probe 0x800A
        $change=($i+1)%2
        if(![Probe]::SetWindowPos($h,0,0,0,($w+88*$change),($height+52*$change),0x16)){throw 'Resize failed'}
        Wait-Frame $f
        $f=Send-Probe 0x800A
        if((Send-Probe 0x800B) -ne 1){throw 'Fault injection failed'}
        Wait-Frame $f
        if(($i+1)%32 -eq 0){
            $batchResults.Add([ordered]@{Cycles=($i+1);Resources=Get-Resources;Counters=Read-Stats})
        }
    }
    $s1=Read-Stats
    $after=Get-Resources
    Assert-Probe ($s1.Recoveries-$s0.Recoveries -eq $cycles -and $s1.Targets-$s0.Targets -eq 2*$cycles) "$cycles resizes and $cycles injected target losses each recreate once"
    Assert-Probe ($after.Gdi -eq $before.Gdi -and $after.User -eq $before.User) 'GDI and USER counts return to baseline'
    Save-Frame restored
    foreach($mode in @(0,7)){
        [void][RenderProbe]::ShowWindowAsync($h,$mode)
        Start-Sleep -Milliseconds 160
        if($mode -eq 0){Assert-Probe (![Probe]::IsWindowVisible($h)) 'Window hidden'}
        else{Assert-Probe ([Probe]::IsIconic($h)) 'Window minimized'}
        $pause=Read-Stats
        Click-Card $x $y
        [void](Send-Probe 15)
        Start-Sleep -Milliseconds 120
        $stopped=Read-Stats
        Assert-Probe ($stopped.Draws -eq $pause.Draws -and $stopped.Requests -eq $pause.Requests) "No drawing or invalidation during ShowWindow $mode"
        [void][RenderProbe]::ShowWindowAsync($h,4)
        Wait-Frame $pause.Frames
        Assert-Probe ([Probe]::IsWindowVisible($h) -and ![Probe]::IsIconic($h)) "Fresh frame after ShowWindow $mode"
    }
    Start-Sleep -Milliseconds 800
    $idle0=Read-Stats
    $p0=Get-Resources
    $timer=[Diagnostics.Stopwatch]::StartNew()
    Start-Sleep -Seconds $Seconds
    $timer.Stop()
    $p1=Get-Resources
    $idle1=Read-Stats
    foreach($key in 'Frames','Draws','Requests','Paints'){
        Assert-Probe ($idle0[$key] -eq $idle1[$key]) "Idle $key unchanged"
    }
    [void](Send-Probe 16)
    Assert-Probe ($proc.WaitForExit(3000) -and $proc.ExitCode -eq 0) 'Clean exit'
    Export-Frames
    Assert-Probe ((Get-FileHash (Join-Path $out 'system.png')).Hash -eq (Get-FileHash (Join-Path $out 'restored.png')).Hash) 'Identical output after recovery'
    $report=[ordered]@{
        Time=[DateTimeOffset]::Now.ToString("o");Windows=[Environment]::OSVersion.Version.ToString()
        Profile=$Profile;Bytes=$exe.Length;SHA256=(Get-FileHash $exe.FullName).Hash;Dpi=$dpi
        Initial=$start;AfterHover=$hover;Images=$frames
        Stress=[ordered]@{Before=$before;After=$after;CountersBefore=$s0;CountersAfter=$s1;Batches=$batchResults}
        Idle=[ordered]@{Seconds=$timer.Elapsed.TotalSeconds;Before=$p0;After=$p1;CountersBefore=$idle0;CountersAfter=$idle1}
        Checks=$checks
    }
    $report|ConvertTo-Json -Depth 6 |Set-Content -LiteralPath (Join-Path $out 'report.json') -Encoding utf8
    "Passed $($checks.Count) checks, idle $($timer.Elapsed.TotalSeconds) s, $($p1.CpuMs-$p0.CpuMs) ms CPU"
}finally{
    if($null -ne $proc){
        if(!$proc.HasExited -and $h -ne [IntPtr]::Zero -and [Probe]::Pid($h) -eq $proc.Id){
            [void][Probe]::PostMessageW($h,16,0,0)
            [void]$proc.WaitForExit(2000)
        }
        $proc.Dispose()
    }
    [void][Probe]::SetThreadDpiAwarenessContext($old)
}

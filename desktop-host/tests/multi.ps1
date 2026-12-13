param([ValidateRange(1,3600)][int]$Seconds=30,
      [ValidateSet('release','speed')][string]$Profile='release')
$ErrorActionPreference='Stop'
$project=Split-Path $PSScriptRoot -Parent
$exe=Get-Item (Join-Path $project "target\$Profile\DesktopTiles.exe")
$out=Join-Path $project ("target\multi-"+[guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory $out | Out-Null
Write-Output $out
. (Join-Path $PSScriptRoot 'portal-tools.ps1')
Add-Type -Path (Join-Path $PSScriptRoot 'Picker.cs')
function Get-Cards{
    $item=[IntPtr]::Zero
    do{
        $item=[Probe]::FindWindowExW(0,$item,'DesktopTiles.FolderPortal','DesktopTiles')
        if($item.ToInt64() -and [Probe]::Pid($item) -eq $proc.Id){$item}
    }while($item.ToInt64())
}
function Get-NewCard{
    $old=@(Get-Cards)
    Click-Card 440 378
    Wait-Value 28 ($old.Count+1)
    $new=@(Get-Cards|Where-Object {$_ -notin $old})
    if($new.Count -ne 1){throw "Unexpected add result"}
    $new[0]
}
function Close-Added{
    $h=Get-NewCard
    if((Send-Probe 0x800A 1) -ne 0){throw 'Not an empty card'}
    Click-Card 440 29
}
function Set-CardField([string]$text,[switch]$Folder,[switch]$Cancel){
    if($Folder){$caption='选择要显示的本地文件夹';$x=30;$y=29}
    else{$caption='卡片名称';$x=405;$y=378}
    $xy=([int]($y*$scale) -shl 16) -bor [int]($x*$scale)
    if([Probe]::Pid($h) -ne $proc.Id){throw 'Lost card'}
    [void][Probe]::PostMessageW($h,513,1,$xy)
    [void][Probe]::PostMessageW($h,514,0,$xy)
    for($n=0;$n -lt 100;$n++){
        Start-Sleep -Milliseconds 40
        $dlg=[Probe]::FindWindowExW(0,0,'#32770',$caption)
        if([Probe]::Pid($dlg) -eq $proc.Id -and [Probe]::GetWindow($dlg,4) -eq $h -and [Probe]::IsWindowVisible($dlg)){break}
    }
    if($n -eq 100){throw "No owned $caption"}
    if($Folder){
        Start-Sleep -Milliseconds 550
        Assert-Probe ([Picker]::SetFolder($dlg,$proc.Id,$text)) 'Choose a different local folder for the new card'
    }else{
        Assert-Probe ([Picker]::SetTitle($dlg,$proc.Id,$text)) "Set native title edit ($text)"
    }
    Start-Sleep -Milliseconds 200
    $id=if($Cancel){2}else{1}
    $btn=[Picker]::GetDlgItem($dlg,$id)
    if([Probe]::Pid($btn) -ne $proc.Id){throw 'Missing dialog button'}
    [void][Probe]::PostMessageW($btn,0xF5,0,0)
    for($n=0;$n -lt 100 -and [Probe]::IsWindowVisible($dlg);$n++){
        Start-Sleep -Milliseconds 35
        if($n -eq 40 -and $Folder -and [Probe]::Pid($btn) -eq $proc.Id){[void][Probe]::PostMessageW($btn,0xF5,0,0)}
    }
    if([Probe]::IsWindowVisible($dlg)){throw "Could not complete $caption"}
    Start-Sleep -Milliseconds 200
}
$previous=[Probe]::SetThreadDpiAwarenessContext(-4)
$stats=[ordered]@{}
$case='cards'
try{
    $design=Join-Path $out '设计工作室'
    $notes=Join-Path $out '笔记'
    foreach($folder in $design,$notes){[void][IO.Directory]::CreateDirectory($folder)}
    foreach($name in '项目计划.txt','草图.png','设计规范.pdf','参考资料.docx','预算.xlsx','演示.pptx','任务列表.md','作品集.zip'){
        [IO.File]::WriteAllText((Join-Path $design $name),'phase four')
    }
    [void][IO.Directory]::CreateDirectory((Join-Path $design '交付资料'))
    [IO.File]::WriteAllText((Join-Path $notes '今日.txt'),'keep')
    $arguments='--diagnostics '+((' "'+$design+'"')*5)
    $proc=Start-Process -FilePath $exe.FullName -ArgumentList $arguments -WindowStyle Hidden -PassThru -RedirectStandardOutput (Join-Path $out "$case.bgra")
    for($n=0;$n -lt 120;$n++){
        Start-Sleep -Milliseconds 50
        $cards=@(Get-Cards)
        if($cards.Count -eq 5){break}
        if($proc.HasExited){throw "Bad startup $($proc.ExitCode)"}
    }
    Assert-Probe ($cards.Count -eq 5) 'Five cards in one process'
    $scale=[RenderProbe]::GetDpiForWindow($cards[0])/96.0
    foreach($h in $cards){
        Wait-Value 2 9
        Wait-Value 7 9
        Assert-Probe ((Send-Probe 0x800A 9) -eq 1 -and (Send-Probe 0x800A 17) -eq 1) "Live subscription $h"
        Assert-Probe ([Probe]::Above($h,[Probe]::ViewHost()) -and !([Probe]::GetWindowLongW($h,-20) -band 8)) "Non-topmost above desktop $h"
    }
    Start-Sleep -Milliseconds 600
    $h=$cards[0]
    Save-Frame 'grid'
    $stats.Five=Get-Resources
    $before=@(foreach($h in $cards){Get-Counters})
    $clock=[Diagnostics.Stopwatch]::StartNew()
    Start-Sleep -Seconds $Seconds
    $clock.Stop()
    $stats.AfterIdle=Get-Resources
    $after=@(foreach($h in $cards){Get-Counters})
    $stats.Seconds=$clock.Elapsed.TotalSeconds
    $stats.Before=$before
    $stats.After=$after
    for($i=0;$i -lt 5;$i++){
        Assert-Probe (($before[$i]|ConvertTo-Json -Compress) -eq ($after[$i]|ConvertTo-Json -Compress)) "Stable idle counters on card $i"
    }
    $h=$cards[0]
    Click-Card 65 110
    Click-Card 335 378
    Click-Card 354 29
    Wait-Value 1 3
    Set-CardField '本周项目'
    Wait-Value 29 4
    Set-CardField '取消' -Cancel
    Wait-Value 29 4
    $current=Get-Counters
    Assert-Probe ($current.Selection -eq 1 -and $current.List -eq 1 -and $current.Sort -eq 1) 'List view, selected folder and custom title survive reordering'
    Save-Frame 'list'
    $r=Get-Bounds
    $x=$r[0]+[int](100*$scale)
    $y=$r[1]+[int](27*$scale)
    Assert-Probe ([Probe]::HitTest($h,$x,$y) -eq 2 -and [Probe]::HitTest($h,($r[2]-2),($r[3]-2)) -eq 17) 'Native caption and bottom-right resize hit'
    Click-Card 370 378
    Assert-Probe ([Probe]::HitTest($h,$x,$y) -eq 1 -and [Probe]::HitTest($h,($r[2]-2),($r[3]-2)) -eq 1) 'Lock disables drag and resize'
    Click-Card 298 29
    Wait-Value 27 1
    Start-Sleep -Milliseconds 140
    $short=Get-Bounds
    Assert-Probe ([Math]::Abs(($short[3]-$short[1])-(58*$scale)) -le 1) 'Collapse to caption'
    Save-Frame 'folded'
    $h=$cards[1]
    $other=Get-Counters
    Assert-Probe (!$other.Locked -and !$other.List -and !$other.Collapsed -and !$other.Selection -and !$other.Sort -and !$other.TitleChars) 'Peer retained its independent settings'
    $new=Get-NewCard
    $h=$new
    Set-CardField $notes -Folder
    Wait-Value 2 1
    $stable=Get-Counters
    [IO.File]::WriteAllText((Join-Path $design '方案.txt'),'shared')
    foreach($h in $cards){Wait-Value 2 10}
    $h=$new
    Assert-Probe ((Send-Probe 0x800A 2) -eq 1 -and (Send-Probe 0x800A 18) -eq $stable.Batches) 'Other directory unaffected by five-way change'
    $h=$cards[0]
    Click-Card 298 29
    Wait-Value 27 0
    $expanded=Get-Counters
    Assert-Probe (((Get-Bounds) -join ',') -eq ($r -join ',') -and $expanded.List -and $expanded.Sort -and $expanded.Locked -and $expanded.Items -eq 10) 'Expand restores bounds, settings, updated item count'
    Click-Card 370 378
    Assert-Probe ([Probe]::SetWindowPos($h,0,($r[0]+8),($r[1]+10),([int](560*$scale)),([int](510*$scale)),0x14)) 'Move and resize window without activation'
    $b=Get-Bounds
    Assert-Probe ($b[0] -eq $r[0]+8 -and $b[1] -eq $r[1]+10 -and ($b[2]-$b[0]) -eq [int](560*$scale) -and ($b[3]-$b[1]) -eq [int](510*$scale)) 'Bounds changed'
    foreach($h in $cards){[void](Send-Probe 16)}
    $h=$new
    Wait-Value 28 1
    [IO.File]::WriteAllText((Join-Path $notes '明日.txt'),'next')
    Wait-Value 2 2
    Assert-Probe ([IO.File]::Exists((Join-Path $design '方案.txt')) -and [IO.Directory]::GetFileSystemEntries($design).Length -eq 10) 'Closing five cards retains directory and files, remaining card receives changes'
    Set-CardField '笔记'
    Set-CardField ''
    Wait-Value 29 0
    for($i=0;$i -lt 5;$i++){Close-Added}
    Start-Sleep -Milliseconds 500
    $stats.Warm=Get-Resources
    for($i=0;$i -lt 100;$i++){
        Close-Added
        if(($i+1)%25 -eq 0){
            Start-Sleep -Milliseconds 250
            $stats["Cycle$($i+1)"]=Get-Resources
        }
    }
    Wait-Value 28 1
    Assert-Probe ($stats.Cycle100.Gdi -le $stats.Warm.Gdi+1 -and $stats.Cycle100.User -le $stats.Warm.User+1 -and $stats.Cycle100.Handles -le $stats.Warm.Handles+5) 'GDI, USER and handle counts bounded after 100 create/close cycles'
    Assert-Probe ($stats.Cycle100.Threads -le $stats.Warm.Threads+1) 'No additional workers per create/close cycle'
    Click-Card 440 29
    Assert-Probe ($proc.WaitForExit(4000) -and $proc.ExitCode -eq 0) 'Last card exits cleanly'
    Assert-Probe (([IO.File]::ReadAllText((Join-Path $notes '今日.txt'))) -eq 'keep') 'Bound file intact'
    Export-Frames
    $report=[ordered]@{
        Time=[DateTimeOffset]::Now.ToString("o");Windows=[Environment]::OSVersion.Version.ToString()
        Profile=$Profile;Bytes=$exe.Length;SHA256=(Get-FileHash $exe.FullName).Hash
        Images=$frames;Measures=$stats;Checks=$checks
    }
    $report|ConvertTo-Json -Depth 9|Set-Content -LiteralPath (Join-Path $out 'report.json') -Encoding utf8
    "Passed $($checks.Count) checks"
}finally{
    if($proc -and !$proc.HasExited){
        foreach($caption in '卡片名称','选择要显示的本地文件夹'){
            $dlg=[Probe]::FindWindowExW(0,0,'#32770',$caption)
            if([Probe]::Pid($dlg) -eq $proc.Id){[void][Probe]::PostMessageW($dlg,273,2,0)}
        }
        Start-Sleep -Milliseconds 250
        foreach($h in Get-Cards){[void][Probe]::PostMessageW($h,16,0,0)}
        [void]$proc.WaitForExit(3000)
    }
    if($proc){$proc.Dispose()}
    [void][Probe]::SetThreadDpiAwarenessContext($previous)
}

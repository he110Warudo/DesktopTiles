param([string]$Exe=(Join-Path $PSScriptRoot '..\target\release\DesktopTiles.exe'))
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot 'portal-tools.ps1')
Add-Type -Path (Join-Path $PSScriptRoot 'Picker.cs')
$out=Join-Path (Split-Path $PSScriptRoot) ('target\search-'+[guid]::NewGuid().ToString('N'))
$dir=Join-Path $out '资料'
[void][IO.Directory]::CreateDirectory((Join-Path $dir '计划'))
foreach($name in '计划.pdf','计划草稿.pdf','计划.txt','其他.txt'){
    [IO.File]::WriteAllText((Join-Path $dir $name),'search')
}
Write-Output $out
$bin=Join-Path $out 'DesktopTiles.exe'
Copy-Item -LiteralPath $Exe -Destination $bin
$file=Join-Path $out 'config.json'
@{version=2;widgets=@(@{id='a';title='A';path=$dir;size=@{width=472;height=400};position=@{x=100;y=100}},@{id='b';title='BC';path=$dir;size=@{width=472;height=400};position=@{x=740;y=100}})}|ConvertTo-Json -Depth 6|Set-Content $file
$case='query'
function Start-SearchTest{
    $script:proc=Start-Process -FilePath $bin -ArgumentList '--portable --diagnostics' -WindowStyle Hidden -PassThru -RedirectStandardOutput (Join-Path $out "$case.bgra")
    $script:main=$null
    $script:peer=$null
    for($i=0;$i -lt 100;$i++){
        Start-Sleep -Milliseconds 40
        $h=[IntPtr]::Zero
        do{
            $h=[Probe]::FindWindowExW(0,$h,'DesktopTiles.FolderPortal','DesktopTiles')
            if([Probe]::Pid($h) -eq $proc.Id){
                switch(Send-Probe 0x800A 29){1{$script:main=$h}2{$script:peer=$h}}
            }
        }while($h.ToInt64())
        if($main -and $peer){return}
        if($proc.HasExited){break}
    }
    throw 'Missing test cards'
}
function Test-Options([string]$text,[int[]]$buttons){
    $xy=([int](29*$scale) -shl 16) -bor [int](334*$scale)
    if([Probe]::Pid($h) -ne $proc.Id){throw 'Lost test card'}
    [void][Probe]::PostMessageW($h,513,1,$xy)
    [void][Probe]::PostMessageW($h,514,0,$xy)
    for($i=0;$i -lt 100;$i++){
        Start-Sleep -Milliseconds 35
        $dlg=[Probe]::FindWindowExW(0,0,'#32770','卡片选项')
        if([Probe]::Pid($dlg) -eq $proc.Id -and [Probe]::GetWindow($dlg,4) -eq $h -and [Probe]::IsWindowVisible($dlg)){break}
    }
    if($i -eq 100){throw 'Missing native options dialog'}
    Assert-Probe ([Picker]::SetTitle($dlg,$proc.Id,$text)) 'Edit query in owned dialog'
    foreach($id in $buttons){
        $btn=[Picker]::GetDlgItem($dlg,$id)
        if([Probe]::Pid($btn) -ne $proc.Id -or ![Probe]::PostMessageW($btn,0xF5,0,0)){throw 'Missing control'}
    }
    for($i=0;$i -lt 100 -and [Probe]::IsWindowVisible($dlg);$i++){Start-Sleep -Milliseconds 35}
    Assert-Probe (![Probe]::IsWindowVisible($dlg)) 'Dialog closes'
    Start-Sleep -Milliseconds 200
}
function Stop-SearchTest{
    Click-Card 300 378
    Assert-Probe ($proc.WaitForExit(4000) -and !$proc.ExitCode) 'Saved on exit'
}
$prev=[Probe]::SetThreadDpiAwarenessContext(-4)
try{
    Start-SearchTest
    $h=$main
    $scale=[RenderProbe]::GetDpiForWindow($h)/96.0
    Wait-Value 2 5
    Click-Card 60 109
    Wait-Value 5 1
    $q='计划 ext:PDF,txt -草稿'
    Test-Options $q @(11,20,21,1)
    Wait-Value 2 2
    Assert-Probe ((Send-Probe 0x800A 5) -eq 0 -and (Send-Probe 0x800A 14) -eq 0) 'Filter resets selection and excludes folders'
    Save-Frame 'filtered'
    Click-Card 354 29
    Wait-Value 11 1
    Wait-Value 1 3
    Assert-Probe ((Send-Probe 0x800A 2) -eq 2) 'Reorder respects query'
    [IO.File]::WriteAllText((Join-Path $dir '新计划.PDF'),'added')
    Wait-Value 2 3
    $h=$peer
    Wait-Value 2 6
    Assert-Probe ((Send-Probe 0x800A 9) -eq 1) 'Peer keeps unfiltered view'
    Rename-Item (Join-Path $dir '新计划.PDF') '无关.pdf'
    $h=$main
    Wait-Value 2 2
    Assert-Probe ((Send-Probe 0x800A 9) -eq 1) 'Live rename without rescan'
    Test-Options 'folder:' @(2)
    Assert-Probe ((Send-Probe 0x800A 2) -eq 2) 'Cancel preserves query'
    [void][Probe]::SetWindowPos($h,0,5,103,0,0,0x15)
    [void](Send-Probe 0x232)
    $r=Get-Bounds
    $step=[int](16*$scale)
    Assert-Probe ($r[0] -eq 0 -and $r[1]%$step -eq 0) 'Edge and grid snap on primary work area at origin'
    Click-Card 370 378
    Wait-Value 26 1
    $h=$peer
    $old=Get-Bounds
    $h=[Probe]::FindWindowExW(0,0,'DesktopTiles.Controller','DesktopTiles')
    [void](Send-Probe 0x8027 7)
    $h=$peer
    $new=Get-Bounds
    Assert-Probe ("$new" -ne "$old" -and $new[0] -ge $r[2]) 'Arrange moves peer clear of locked card'
    $h=$main
    Assert-Probe ("$(Get-Bounds)" -eq "$r") 'Arrange preserves locked bounds'
    Stop-SearchTest
    Export-Frames
    $case='restart'
    $a=(Get-Content $file -Raw|ConvertFrom-Json).widgets[0]
    Assert-Probe ($a.filter -eq $q -and $a.palette -eq 1 -and $a.snapGrid -and $a.snapEdges) 'Native options persisted'
    Start-SearchTest
    $h=$main
    Wait-Value 2 2
    Test-Options 'folder:' @(1)
    Wait-Value 2 1
    Assert-Probe ((Send-Probe 0x800A 14) -eq 1) 'Folders only'
    Test-Options 'ext:zzz' @(1)
    Wait-Value 1 2
    Click-Card 236 245
    Wait-Value 2 6
    Assert-Probe ((Send-Probe 0x800A 9) -eq 1) 'Clear empty results without rebinding'
    Start-Sleep -Milliseconds 900
    $before=Get-Counters
    Start-Sleep -Seconds 3
    $after=Get-Counters
    Assert-Probe ($before.Frames -eq $after.Frames -and $before.WatcherWakeups -eq $after.WatcherWakeups) 'No idle repaints or watcher wakes'
    Stop-SearchTest
    [ordered]@{SHA256=(Get-FileHash $bin).Hash;Before=$before;After=$after;Checks=$checks}|ConvertTo-Json -Depth 4|Set-Content (Join-Path $out 'report.json')
    "Passed $($checks.Count) checks"
}finally{
    if($proc -and !$proc.HasExited){$proc.Kill()}
    [void][Probe]::SetThreadDpiAwarenessContext($prev)
}

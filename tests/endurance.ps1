param([string]$Exe=(Join-Path $PSScriptRoot '..\target\release\DesktopTiles.exe'),
      [ValidateRange(5000,100000)][int]$Files=20000,
      [ValidateRange(1,5000)][int]$Windows=500,
      [ValidateRange(1,500)][int]$Rebinds=100)
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot 'portal-tools.ps1')
$out=Join-Path (Split-Path $PSScriptRoot) ('target\endurance-'+[guid]::NewGuid().ToString('N'))
$large=Join-Path $out 'large'
$small=Join-Path $out 'small'
$away=Join-Path $out 'temporarily-away'
foreach($path in $large,$small){[void][IO.Directory]::CreateDirectory($path)}
Write-Output $out
$bin=Join-Path $out 'DesktopTiles.exe'
Copy-Item -LiteralPath $Exe -Destination $bin
$report=[ordered]@{SHA256=(Get-FileHash $bin).Hash;Time=[DateTimeOffset]::Now.ToString('o');WindowsBuild=[Environment]::OSVersion.Version.ToString();Files=$Files;WindowCycles=$Windows;Rebinds=$Rebinds}
function Get-Cards{
    $win=[IntPtr]::Zero
    do{
        $win=[Probe]::FindWindowExW(0,$win,'DesktopTiles.FolderPortal','DesktopTiles')
        if($win.ToInt64() -and [Probe]::Pid($win) -eq $proc.Id){$win}
    }while($win.ToInt64())
}
function Test-WindowCycle{
    $h=$main
    Click-Card 440 378
    Wait-Value 28 2
    $extra=@(Get-Cards|Where-Object {$_ -ne $main})
    if($extra.Count -ne 1){throw 'Unexpected window count'}
    $h=$extra[0]
    if((Send-Probe 0x800A 1) -ne 0){throw 'Expected an unbound window'}
    [void](Send-Probe 16)
    $h=$main
    Wait-Value 28 1
}
function Test-Rebind{
    # Both paths are direct children of this run's unique test root.
    [IO.Directory]::Move($small,$away)
    Wait-Value 30 0
    Wait-Value 1 4
    [IO.Directory]::Move($away,$small)
    Wait-Value 30 1
    Wait-Value 2 1
}
function Save-Stage{
    $report|ConvertTo-Json -Depth 7|Set-Content (Join-Path $out 'progress.json')
}
$previous=[Probe]::SetThreadDpiAwarenessContext(-4)
try{
    [IO.File]::WriteAllText((Join-Path $small 'keep.txt'),'retain')
    for($i=0;$i -lt $Files;$i++){
        $name='item-{0:000000}.test{1:000}' -f $i,($i%256)
        [IO.File]::Open((Join-Path $large $name),'CreateNew','Write','None').Dispose()
    }
    $timer=[Diagnostics.Stopwatch]::StartNew()
    $proc=Start-Process -FilePath $bin -ArgumentList ('--diagnostics "'+$large+'" "'+$small+'"') -WindowStyle Hidden -PassThru
    $main=$null
    $bulk=$null
    while($timer.Elapsed.TotalSeconds -lt 60){
        Start-Sleep -Milliseconds 50
        if($proc.HasExited){throw 'Unexpected exit'}
        foreach($h in Get-Cards){
            $n=Send-Probe 0x800A 2
            if($n -eq $Files){$bulk=$h}
            if($n -eq 1){$main=$h}
        }
        if($main -and $bulk){break}
    }
    Assert-Probe ($null -ne $main -and $null -ne $bulk) 'Both directories loaded'
    $report.StartToListingsMs=$timer.ElapsedMilliseconds
    $h=$bulk
    Wait-Value 30 1
    Wait-Value 17 1
    $start=Get-Counters
    Assert-Probe ($start.Requested -eq $start.End -and $start.End -lt 30) 'Icon requests limited to initial viewport'
    Wait-Value 7 $start.Requested
    $report.LargeLoaded=Get-Resources
    for($page=1;$page -le 16;$page++){
        [void](Send-Probe 522 (-360 -shl 16))
        Wait-Value 7 (Send-Probe 0x800A 6)
    }
    for($step=0;$step -lt 100;$step++){
        [void](Send-Probe 522 (-30000 -shl 16))
    }
    Wait-Value 4 $Files
    Start-Sleep -Milliseconds 500
    $report.Bottom=Get-Counters
    Assert-Probe ($report.Bottom.Cache -eq 128 -and $report.Bottom.Decoded -lt $Files -and $report.Bottom.Scans -eq 1) 'Bounded icon cache at last row, no extra scan'
    [void](Send-Probe 16)
    $h=$main
    Wait-Value 28 1
    Wait-Value 30 1
    $scale=[RenderProbe]::GetDpiForWindow($h)/96.0
    Save-Stage
    1..5|ForEach-Object {Test-Rebind}
    Start-Sleep -Milliseconds 600
    $report.Targets=@(Get-Resources)
    for($i=1;$i -le $Rebinds;$i++){
        Test-Rebind
        if($i%20 -eq 0 -or $i -eq $Rebinds){
            Start-Sleep -Milliseconds 400
            $report.Targets+=Get-Resources
            Save-Stage
        }
    }
    Assert-Probe ((Send-Probe 0x800A 17) -eq 1 -and [IO.File]::ReadAllText((Join-Path $small 'keep.txt')) -eq 'retain') 'OLE re-registration and watch recovery retain sample'
    1..10|ForEach-Object {Test-WindowCycle}
    Start-Sleep -Milliseconds 600
    $report.Windows=@(Get-Resources)
    for($i=1;$i -le $Windows;$i++){
        Test-WindowCycle
        if($i%100 -eq 0 -or $i -eq $Windows){
            Start-Sleep -Milliseconds 400
            $report.Windows+=Get-Resources
            Save-Stage
        }
    }
    Start-Sleep -Seconds 5
    $report.Settled=Get-Resources
    $report.Last=Get-Counters
    Assert-Probe ($report.Last.Cards -eq 1 -and $report.Last.Items -eq 1) 'One original card left'
    [void](Send-Probe 16)
    Assert-Probe ($proc.WaitForExit(8000) -and !$proc.ExitCode) 'Normal process exit'
    $report.Seconds=$timer.Elapsed.TotalSeconds
    $report.Checks=$checks
    $report|ConvertTo-Json -Depth 7|Set-Content (Join-Path $out 'report.json')
    "Passed $($checks.Count) checks"
}finally{
    if($proc -and !$proc.HasExited){$proc.Kill()}
    [void][Probe]::SetThreadDpiAwarenessContext($previous)
}

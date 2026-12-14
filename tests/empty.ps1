# Diagnostic controller and shared pool without a card or layout writer.
param([string]$Exe=(Join-Path $PSScriptRoot '..\target\release\DesktopTiles.exe'),
      [ValidateRange(1,3600)][int]$Seconds=45)
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot 'portal-tools.ps1')
if([Probe]::FindWindowExW(0,0,'DesktopTiles.Controller','DesktopTiles').ToInt64()){throw 'Controller busy'}
$out=Join-Path $PSScriptRoot ('..\target\empty-'+[guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($out)
Write-Output $out
function Test-Empty {
    $h=[Probe]::FindWindowExW(0,0,'DesktopTiles.Controller','DesktopTiles')
    Assert-Probe ([Probe]::Pid($h) -eq $proc.Id) 'Owned controller'
    $card=[IntPtr]::Zero
    do{
        $card=[Probe]::FindWindowExW(0,$card,'DesktopTiles.FolderPortal','DesktopTiles')
        if($card.ToInt64() -and [Probe]::Pid($card) -eq $proc.Id){throw 'Unexpected card'}
    }while($card.ToInt64())
}
$proc=Start-Process -FilePath $Exe -ArgumentList '--diagnostics --empty' -WindowStyle Hidden -PassThru
try{
    Start-Sleep -Seconds 2
    Test-Empty
    $before=Get-Resources
    $clock=[Diagnostics.Stopwatch]::StartNew()
    Start-Sleep -Seconds $Seconds
    $after=Get-Resources
    $clock.Stop()
    Test-Empty
    $private=Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Filter "IDProcess=$($proc.Id)"
    $report=[ordered]@{SHA256=(Get-FileHash $Exe).Hash;Seconds=$clock.Elapsed.TotalSeconds;Before=$before;After=$after;PrivateWorkingSet=$private.WorkingSetPrivate;Commit=[Probe]::Commit($proc.Handle);CpuDeltaMs=$after.CpuMs-$before.CpuMs}
}finally{
    $h=[Probe]::FindWindowExW(0,0,'DesktopTiles.Controller','DesktopTiles')
    if(!$proc.HasExited -and [Probe]::Pid($h) -eq $proc.Id){[void](Send-Probe 16)}
    Assert-Probe ($proc.WaitForExit(5000) -and !$proc.ExitCode) 'Clean exit'
    $proc.Dispose()
}
$report.Checks=$checks
$report|ConvertTo-Json -Depth 5|Set-Content (Join-Path $out 'report.json')

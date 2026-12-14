param([string]$Exe=(Join-Path $PSScriptRoot '..\target\release\DesktopTiles.exe'),
      [switch]$Show,[switch]$Exclusive)
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot 'portal-tools.ps1')
$helper=Join-Path $PSScriptRoot '..\target\present.exe'
if(!(Test-Path -LiteralPath $helper)){throw 'Build tests/fixtures/present.cpp first'}
if($Exclusive -and !$Show){throw 'Exclusive requires -Show'}
$out=Join-Path (Split-Path $PSScriptRoot) ('target\presentation-'+[guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($out)
Write-Output $out
$bin=Join-Path $out 'DesktopTiles.exe'
Copy-Item -LiteralPath $Exe -Destination $bin
if([Probe]::FindWindowExW(0,0,'DesktopTiles.Controller','DesktopTiles').ToInt64()){throw 'Another portal active'}
$previous=[Probe]::SetThreadDpiAwarenessContext(-4)
try{
    $proc=Start-Process -FilePath $bin -ArgumentList '--diagnostics --portable' -WindowStyle Hidden -PassThru
    Start-Sleep -Milliseconds 1300
    do{
        $h=[Probe]::FindWindowExW(0,$h,'DesktopTiles.FolderPortal','DesktopTiles')
    }while($h.ToInt64() -and [Probe]::Pid($h) -ne $proc.Id)
    Assert-Probe ([Probe]::Pid($h) -eq $proc.Id) 'Isolated portal'
    $front=[Probe]::GetForegroundWindow()
    $bounds=Get-Bounds
    $before=Get-Counters
    $mode=if($Exclusive){2}elseif($Show){1}else{0}
    if($Show -and ![Probe]::Neutral()){throw 'Input in use'}
    $helperProcess=Start-Process -FilePath $helper -ArgumentList @($h.ToInt64(),$proc.Id,$mode) -WindowStyle Hidden -PassThru -RedirectStandardOutput (Join-Path $out 'd3d.json') -RedirectStandardError (Join-Path $out 'error.txt')
    if(!$helperProcess.WaitForExit(8000)){
        $helperProcess.Kill()
        throw 'D3D test timeout'
    }
    if($helperProcess.ExitCode){throw (Get-Content (Join-Path $out 'error.txt') -Raw)}
    $details=Get-Content (Join-Path $out 'd3d.json') -Raw|ConvertFrom-Json
    Start-Sleep -Milliseconds 900
    $after=Get-Counters
    Assert-Probe ($details.focusOrOrderLoss -eq 0 -and $details.sameBounds -eq 1) 'Output bounds unchanged and no Z-order violation'
    if($Show){Assert-Probe ($details.presented -ge 2) 'Rendered consecutive frames while above card'}
    Assert-Probe ([Probe]::IsWindowVisible($h) -and ![Probe]::IsIconic($h) -and [Probe]::Cloaked($h) -eq 0) 'Card visible on return'
    Assert-Probe ("$(Get-Bounds)" -eq "$bounds" -and [Probe]::Above($h,[Probe]::ViewHost())) 'Layout and desktop order preserved'
    Assert-Probe ($before.Dpi -eq $after.Dpi -and !([Probe]::GetWindowLongW($h,-20) -band 8)) 'DPI unchanged, not topmost'
    $restored=[Probe]::GetForegroundWindow() -eq $front
    [void](Send-Probe 16)
    Assert-Probe ($proc.WaitForExit(4000) -and !$proc.ExitCode) 'Normal exit'
    $report=[ordered]@{SHA256=(Get-FileHash $bin).Hash;OS=[Environment]::OSVersion.Version.ToString();Mode=$mode;D3D=$details;PriorForegroundRestored=$restored;BeforeFrames=$before.Frames;AfterFrames=$after.Frames;Checks=$checks}
    $report|ConvertTo-Json -Depth 5|Set-Content (Join-Path $out 'report.json')
    $report|ConvertTo-Json -Depth 5
    if($Exclusive -and (!$details.fullscreenStart -or !$details.fullscreenEnd)){throw 'Only windowed presentation was available'}
}finally{
    if($proc -and !$proc.HasExited -and [Probe]::Pid($h) -eq $proc.Id){[void][Probe]::PostMessageW($h,16,0,0)}
    [void][Probe]::SetThreadDpiAwarenessContext($previous)
}

param([string]$Exe=(Join-Path $PSScriptRoot '..\target\release\DesktopTiles.exe'),
      [switch]$CreateTemporaryDesktop)
$ErrorActionPreference='Stop'
if(!$CreateTemporaryDesktop){throw 'Opt in explicitly with -CreateTemporaryDesktop. Requires an idle, unlocked session.'}
. (Join-Path $PSScriptRoot 'portal-tools.ps1')
Add-Type -Path (Join-Path $PSScriptRoot 'Displays.cs')
$out=Join-Path (Split-Path $PSScriptRoot) ('target\virtual-'+[guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($out)
Write-Output $out
$bin=Join-Path $out 'DesktopTiles.exe'
Copy-Item -LiteralPath $Exe -Destination $bin
if([Probe]::FindWindowExW(0,0,'DesktopTiles.Controller','DesktopTiles').ToInt64()){throw 'Another portal active'}
function Test-EmptyDesktop([guid]$id){
    if(!$id -or $id -eq [guid]::Empty -or $id -in $known -or [Displays]::Current($originalMarker) -ne 0){return $false}
    if([Displays]::DesktopId($marker) -ne $id -or [Displays]::Current($marker) -ne 1){return $false}
    $shell=[Probe]::Pid([Probe]::GetShellWindow())
    foreach($win in [Displays]::Windows()){
        if($win -eq $marker -or ![Probe]::IsWindowVisible($win) -or [Probe]::Cloaked($win) -gt 0){continue}
        if([Probe]::Pid($win) -eq $shell -and [Probe]::ClassOf($win) -in 'Progman','WorkerW','Shell_TrayWnd','Shell_SecondaryTrayWnd','NotifyIconOverflowWindow','TopLevelWindowForOverflowXamlIsland'){continue}
        if([Displays]::DesktopId($win) -eq $id){return $false}
    }
    $fg=[Probe]::GetForegroundWindow()
    return ([Probe]::Neutral() -and ($fg -eq [IntPtr]::Zero -or [Probe]::IsDesktop($fg) -or $fg -eq $marker))
}
$originalMarker=$marker=[IntPtr]::Zero
$previous=[Probe]::SetThreadDpiAwarenessContext(-4)
try{
    $front=[Probe]::GetForegroundWindow()
    $proc=Start-Process -FilePath $bin -ArgumentList '--diagnostics --portable' -WindowStyle Hidden -PassThru
    Start-Sleep -Milliseconds 1200
    do{
        $h=[Probe]::FindWindowExW(0,$h,'DesktopTiles.FolderPortal','DesktopTiles')
    }while($h.ToInt64() -and [Probe]::Pid($h) -ne $proc.Id)
    Assert-Probe ([Probe]::Pid($h) -eq $proc.Id -and [Displays]::Current($h) -eq 1) 'Owned card on current desktop'
    $bounds=Get-Bounds
    $originalMarker=[Displays]::Marker()
    Start-Sleep -Milliseconds 300
    $original=[Displays]::DesktopId($originalMarker)
    $known=@([Displays]::Windows()|ForEach-Object {[Displays]::DesktopId($_)}|Where-Object {$_ -ne [guid]::Empty}|Sort-Object -Unique)
    Assert-Probe ($original -ne [guid]::Empty -and $original -in $known -and [Displays]::Current($originalMarker) -eq 1) 'Original desktop identified'
    if($front -ne [Probe]::GetForegroundWindow() -or ![Probe]::Neutral()){throw 'Foreground changed before test'}
    $temporary=[guid]::Empty
    $closed=$false
    try{
        [Probe]::DesktopChord(0x44)
        Start-Sleep -Milliseconds 1400
        $marker=[Displays]::Marker()
        Start-Sleep -Milliseconds 400
        $temporary=[Displays]::DesktopId($marker)
        $away=[Displays]::Current($h)
        $cloak=[Probe]::Cloaked($h)
        Assert-Probe ($temporary -ne [guid]::Empty -and $temporary -notin $known -and [Displays]::Current($marker) -eq 1 -and [Displays]::Current($originalMarker) -eq 0) 'Temporary desktop differs from original'
        $hit=[Probe]::PhysicalCard($h,($bounds[0]+80),($bounds[1]+60))
        $inLayer=[Probe]::Above($h,[Probe]::ViewHost())
        $awayActive=[Probe]::GetForegroundWindow() -eq $h
        $isLocal=($away -eq 0 -and $cloak -gt 0 -and !$hit)
        $isShared=($away -eq 1 -and $cloak -eq 0 -and $hit -and $inLayer)
        Write-Output "Current=$away Cloaked=$cloak Hit=$hit Layer=$inLayer Foreground=$awayActive"
        Assert-Probe (!$awayActive -and !([Probe]::GetWindowLongW($h,-20) -band 8)) 'No focus or topmost promotion during switch'
        Assert-Probe ($isLocal -or $isShared) 'Cloaking, desktop membership and physical hit test agree'
    }finally{
        if($marker.ToInt64() -and (Test-EmptyDesktop $temporary)){
            [void][Displays]::DestroyWindow($marker)
            $marker=[IntPtr]::Zero
            if([Displays]::Current($originalMarker) -eq 0 -and [Probe]::Neutral()){
                [Probe]::DesktopChord(0x73)
                $closed=$true
            }
        }
        Start-Sleep -Milliseconds 1300
        if(!$closed -and $marker.ToInt64() -and [Displays]::Current($marker) -eq 1 -and [Displays]::Current($originalMarker) -eq 0 -and [Probe]::Neutral()){
            [Probe]::DesktopChord(0x25)
            Start-Sleep -Milliseconds 1200
        }
        Write-Output "CloseRequested=$closed OriginalCurrent=$([Displays]::Current($originalMarker))"
    }
    Assert-Probe ($closed -and [Displays]::Current($originalMarker) -eq 1 -and [Displays]::DesktopId($originalMarker) -eq $original) 'Guarded close and original desktop restored'
    Assert-Probe ([Displays]::Current($h) -eq 1 -and [Probe]::Cloaked($h) -eq 0 -and [Probe]::IsWindowVisible($h)) 'Card visible after switching back'
    Assert-Probe ("$(Get-Bounds)" -eq "$bounds" -and [Probe]::Above($h,[Probe]::ViewHost())) 'Bounds and desktop layer restored'
    $scale=[RenderProbe]::GetDpiForWindow($h)/96.0
    Click-Card 370 378
    Wait-Value 26 1
    Assert-Probe ([Probe]::GetForegroundWindow() -ne $h) 'Card responds without becoming foreground'
    $prior=[Probe]::GetForegroundWindow() -eq $front
    [void](Send-Probe 16)
    Assert-Probe ($proc.WaitForExit(4000) -and !$proc.ExitCode) 'Normal exit'
    $report=[ordered]@{SHA256=(Get-FileHash $bin).Hash;OS=[Environment]::OSVersion.Version.ToString();AwayCurrent=$away;AwayCloaked=$cloak;AwayPhysicalHit=$hit;AwayAboveDesktop=$inLayer;LocalOnly=$isLocal;Shared=$isShared;PriorForegroundRestored=$prior;Checks=$checks}
    $report|ConvertTo-Json -Depth 4|Set-Content (Join-Path $out 'report.json')
    $report|ConvertTo-Json -Depth 4
}finally{
    foreach($win in $originalMarker,$marker){if($win.ToInt64()){[void][Displays]::DestroyWindow($win)}}
    if($proc -and !$proc.HasExited -and [Probe]::Pid($h) -eq $proc.Id){[void][Probe]::PostMessageW($h,16,0,0)}
    [void][Probe]::SetThreadDpiAwarenessContext($previous)
}

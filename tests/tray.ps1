param([string]$Exe=(Join-Path $PSScriptRoot '..\target\release\DesktopTiles.exe'),
      [switch]$ControllerOnly)
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot 'portal-tools.ps1')
Add-Type -Path (Join-Path $PSScriptRoot 'Picker.cs')
$out=Join-Path (Split-Path $PSScriptRoot) ('target\tray-'+[guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($out)
Write-Output $out
$bin=Join-Path $out 'DesktopTiles.exe'
Copy-Item -LiteralPath $Exe -Destination $bin
$managerClass='DesktopTiles.Controller'
if([Probe]::FindWindowExW(0,0,$managerClass,'DesktopTiles').ToInt64()){throw 'Another portal instance is active'}
$control=[IntPtr]::Zero
$dialog=[IntPtr]::Zero
function Invoke-Tray([int]$id){
    $h=$control
    Send-Probe 0x8027 $id
}
function Wait-TrayIcon([int]$expected,[int]$visible,[string]$label){
    # Explorer can update the notification area after NIM_ADD or NIM_DELETE returns.
    # The registration retry schedule itself spans eight seconds.
    for($step=0;$step -lt 200;$step++){
        $count=Invoke-Tray 10
        $rect=Invoke-Tray 12
        if($count -eq $expected -and $rect -eq $visible){Assert-Probe $true $label;return}
        Start-Sleep -Milliseconds 50
    }
    throw "$label (registrations=$count, rectangle=$rect)"
}
function Send-Owned([IntPtr]$handle,[uint32]$msg,[int]$wp=0,[int]$lp=0){
    if([Probe]::Pid($handle) -ne $proc.Id -or ![Probe]::PostMessageW($handle,$msg,$wp,$lp)){throw 'Lost test target'}
}
function Get-Cards{
    $win=[IntPtr]::Zero
    do{
        $win=[Probe]::FindWindowExW(0,$win,'DesktopTiles.FolderPortal','DesktopTiles')
        if($win.ToInt64() -and [Probe]::Pid($win) -eq $proc.Id){$win}
    }while($win.ToInt64())
}
function Wait-OwnWindow([string]$class,[string]$caption){
    for($i=0;$i -lt 120;$i++){
        Start-Sleep -Milliseconds 35
        $win=[Probe]::FindWindowExW(0,0,$class,$caption)
        if($win.ToInt64() -and [Probe]::Pid($win) -eq $proc.Id -and [Probe]::IsWindowVisible($win)){return $win}
    }
    throw "No test $class $caption"
}
function Test-Settings([int]$theme,[int]$button){
    Send-Owned $control 0x8027 5
    $script:dialog=Wait-OwnWindow '#32770' 'DesktopTiles 设置'
    Assert-Probe ([Probe]::GetWindow($dialog,4) -eq $control) 'Settings parent is the controller'
    Send-Owned ([Picker]::GetDlgItem($dialog,$theme)) 0xf5
    Start-Sleep -Milliseconds 120
    Send-Owned ([Picker]::GetDlgItem($dialog,$button)) 0xf5
    for($i=0;$i -lt 100 -and [Probe]::IsWindowVisible($dialog);$i++){Start-Sleep -Milliseconds 40}
    Assert-Probe (![Probe]::IsWindowVisible($dialog)) "Settings completed, button $button"
    $script:dialog=[IntPtr]::Zero
}
function Test-TitleMenu([IntPtr]$card,[bool]$locked){
    if($locked){
        $h=$card
        $dpi=Send-Probe 0x800A 12
        Send-Owned $card 0x205 0 (([int](29*$dpi/96) -shl 16) -bor [int](100*$dpi/96))
    }else{
        Send-Owned $card 0xA5 2 ((200 -shl 16) -bor 200)
    }
    $menu=Wait-OwnWindow '#32768' $null
    Send-Owned $control 31
    Start-Sleep -Milliseconds 250
    Assert-Probe (![Probe]::IsWindowVisible($menu)) "Card management menu opened and cancelled, locked=$locked"
}
try{
    $proc=Start-Process -FilePath $bin -ArgumentList '--diagnostics --portable' -WindowStyle Hidden -PassThru
    for($i=0;$i -lt 120;$i++){
        Start-Sleep -Milliseconds 40
        $control=[Probe]::FindWindowExW(0,0,$managerClass,'DesktopTiles')
        if([Probe]::Pid($control) -eq $proc.Id){break}
    }
    Assert-Probe ([Probe]::Pid($control) -eq $proc.Id -and ![Probe]::IsWindowVisible($control)) 'Dedicated hidden controller'
    $h=$control
    if(!$ControllerOnly){
        Wait-TrayIcon 1 1 'Shell accepted notification icon and returns icon rectangle'
        Send-Owned $control 0x8026 ((200 -shl 16) -bor 200) (65536+123)
        $menu=Wait-OwnWindow '#32768' $null
        Send-Owned $control 31
        Start-Sleep -Milliseconds 250
        Assert-Probe (![Probe]::IsWindowVisible($menu)) 'Native tray context menu opened and cancelled'
    }
    [void](Invoke-Tray 1)
    $cards=@(Get-Cards)
    Assert-Probe ($cards.Count -eq 2) 'New card via controller'
    Test-TitleMenu $cards[0] $false
    [void](Invoke-Tray 4)
    foreach($h in $cards){Wait-Value 26 1}
    Test-TitleMenu $cards[0] $true
    [void](Invoke-Tray 4)
    foreach($h in $cards){Wait-Value 26 0}
    Assert-Probe ($cards.Count -eq 2) 'All cards locked and unlocked'
    [void](Invoke-Tray 3)
    foreach($h in $cards){Assert-Probe (![Probe]::IsWindowVisible($h)) 'Card hidden'}
    $h=$control
    if(!$ControllerOnly){
        Assert-Probe ((Invoke-Tray 11) -eq 1) 'Removed only test icon'
        Wait-TrayIcon 1 0 'Test icon rectangle disappeared'
    }
    $created=[Probe]::RegisterWindowMessageW('TaskbarCreated')
    [void](Send-Probe $created)
    if(!$ControllerOnly){Wait-TrayIcon 2 1 'TaskbarCreated restores the icon'}
    foreach($h in $cards){Assert-Probe (![Probe]::IsWindowVisible($h)) 'Hidden state survives recovery'}
    $second=Start-Process -FilePath $bin -ArgumentList '--diagnostics --portable' -WindowStyle Hidden -PassThru
    Assert-Probe ($second.WaitForExit(4000) -and $second.ExitCode -eq 0) 'Duplicate launch exits'
    Start-Sleep -Milliseconds 400
    foreach($h in $cards){Assert-Probe ([Probe]::IsWindowVisible($h)) 'Existing card restored by duplicate launch'}
    [void](Invoke-Tray 3)
    [void](Invoke-Tray 2)
    foreach($h in $cards){Assert-Probe ([Probe]::IsWindowVisible($h)) 'Show all'}
    Test-Settings 12 1
    foreach($h in $cards){Wait-Value 31 1}
    Test-Settings 11 2
    foreach($h in $cards){Wait-Value 31 1}
    Test-Settings 11 1
    foreach($h in $cards){Wait-Value 31 0}
    $h=$cards[0]
    [void](Send-Probe 16)
    Assert-Probe (@(Get-Cards).Count -eq 1) 'Controller survives card removal'
    if(!$ControllerOnly){Assert-Probe ((Invoke-Tray 12) -eq 1) 'Tray survives card removal'}
    [void](Invoke-Tray 6)
    Assert-Probe ($proc.WaitForExit(4000) -and $proc.ExitCode -eq 0) 'Normal tray exit'
    $saved=Get-Content (Join-Path $out 'config.json') -Raw|ConvertFrom-Json
    Assert-Probe ($saved.settings.theme -eq 'light' -and $saved.widgets.Count -eq 1) 'Settings and layout persisted'
    @{ControllerOnly=$ControllerOnly.IsPresent;Checks=$checks;SHA256=(Get-FileHash $bin).Hash;Windows=[Environment]::OSVersion.Version.ToString()}|ConvertTo-Json|Set-Content (Join-Path $out 'report.json')
    "Passed $($checks.Count) checks, controller only = $ControllerOnly"
}finally{
    if($proc -and !$proc.HasExited){
        if([Probe]::Pid($dialog) -eq $proc.Id){Send-Owned $dialog 273 2}
        if([Probe]::Pid($control) -eq $proc.Id){
            Send-Owned $control 31
            Start-Sleep -Milliseconds 200
            if([Probe]::Pid($control) -eq $proc.Id){Send-Owned $control 16}
        }
        [void]$proc.WaitForExit(3500)
    }
}

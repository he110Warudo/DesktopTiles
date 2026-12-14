param([string]$Exe=(Join-Path $PSScriptRoot '..\target\release\DesktopTiles.exe'),[switch]$WinD)
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot 'portal-tools.ps1')
Add-Type -Path (Join-Path $PSScriptRoot 'Displays.cs')
$out=Join-Path (Split-Path $PSScriptRoot) ('target\displays-'+[guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($out)
Write-Output $out
$bin=Join-Path $out 'DesktopTiles.exe'
Copy-Item -LiteralPath $Exe -Destination $bin
$file=Join-Path $out 'config.json'
@{version=1;widgets=@(@{id='a';size=@{width=472;height=400}})}|ConvertTo-Json -Depth 6|Set-Content $file
function Start-Card{
    $script:proc=Start-Process -FilePath $bin -ArgumentList '--portable --diagnostics' -WindowStyle Hidden -PassThru
    for($i=0;$i -lt 80;$i++){
        Start-Sleep -Milliseconds 50
        $script:h=[IntPtr]::Zero
        do{
            $script:h=[Probe]::FindWindowExW(0,$h,'DesktopTiles.FolderPortal','DesktopTiles')
        }while($h.ToInt64() -and [Probe]::Pid($h) -ne $proc.Id)
        $script:controller=[Probe]::FindWindowExW(0,0,'DesktopTiles.Controller','DesktopTiles')
        if([Probe]::Pid($h) -eq $proc.Id -and [Probe]::Pid($controller) -eq $proc.Id){return}
        if($proc.HasExited){break}
    }
    throw "Test instance not available $($proc.Id) $([Probe]::Pid($h)) $([Probe]::Pid($controller))"
}
function Send-Control([uint32]$msg,[int]$wp=0){
    $h=$controller
    [void](Send-Probe $msg $wp)
}
function Stop-Card{
    [void](Send-Probe 16)
    Assert-Probe ($proc.WaitForExit(4000) -and !$proc.ExitCode) 'Clean exit'
}
$prev=[Probe]::SetThreadDpiAwarenessContext(-4)
try{
    $screens=@([Displays]::Get()|Sort-Object Primary -Descending)
    $measure=@()
    Start-Card
    Assert-Probe ([Displays]::V2($h)) 'Per-monitor V2'
    Assert-Probe ((Send-Probe 0x800A 34) -eq 1) 'WTS registered'
    foreach($s in $screens){
        $w=$s.Work
        Assert-Probe ([Probe]::SetWindowPos($h,0,($w.X+120),($w.Y+90),0,0,0x15)) "Move to $($s.Device)"
        Wait-Value 12 $s.Dpi
        [void](Send-Probe 0x232)
        Start-Sleep -Milliseconds 850
        $r=Get-Bounds
        $dpi=[RenderProbe]::GetDpiForWindow($h)
        $measure+=@{Dpi=$dpi;Bounds=$r;Work=$w}
        Assert-Probe ($dpi -eq $s.Dpi -and [math]::Abs($r[2]-$r[0]-472*$dpi/96) -le 2 -and [math]::Abs($r[3]-$r[1]-400*$dpi/96) -le 2) "Physical size at $dpi DPI"
        Assert-Probe ($r[0] -ge $w.X -and $r[1] -ge $w.Y -and $r[2] -le $w.R -and $r[3] -le $w.B) 'Inside work area'
        $m=(Get-Content $file -Raw|ConvertFrom-Json).widgets[0].monitor
        Assert-Probe ($m.id -eq $s.Device -and $m.dpi -eq $dpi -and $m.origin.x -eq $w.X -and $m.origin.y -eq $w.Y) 'Saved device and work origin'
    }
    Stop-Card
    Start-Card
    Start-Sleep -Milliseconds 700
    Assert-Probe ("$(Get-Bounds)" -eq "$r") 'Restore on last screen'
    $n=Send-Probe 0x800A 32
    Assert-Probe ([Probe]::SetWindowPos($h,0,-30000,-30000,0,0,0x15)) 'Displace test window'
    1..10|ForEach-Object {Send-Control 0x7E 32}
    Send-Control 0x1A 47
    Send-Control 0x219 7
    Wait-Value 32 ($n+1)
    Assert-Probe ("$(Get-Bounds)" -eq "$r") 'Recover after synthetic topology change'
    Send-Control 0x2B1 7
    Send-Control 0x218 4
    Send-Control 0x7E
    Send-Control 0x2B1 8
    Start-Sleep -Milliseconds 650
    Assert-Probe ((Send-Probe 0x800A 33) -eq 1 -and (Send-Probe 0x800A 32) -eq ($n+1)) 'Synthetic unlock still suspended'
    Send-Control 0x218 18
    Wait-Value 32 ($n+2)
    Assert-Probe ((Send-Probe 0x800A 33) -eq 0) 'Synthetic resume'
    Send-Control 0x8027 3
    Send-Control ([Probe]::RegisterWindowMessageW('TaskbarCreated'))
    Wait-Value 32 ($n+3)
    Assert-Probe (![Probe]::IsWindowVisible($h)) 'Hidden after simulated TaskbarCreated'
    Send-Control 0x8027 2
    $current=[Displays]::Current($h)
    $cover=[Displays]::Fullscreen($s.Bounds)
    try{
        Assert-Probe ($cover.ToInt64() -ne 0) 'Borderless fullscreen test window'
        Send-Control 0x7E
        Wait-Value 32 ($n+4)
        Assert-Probe ([Probe]::Above($cover,$h)) 'Fullscreen window remains above card'
    }finally{if($cover.ToInt64()){[void][Displays]::DestroyWindow($cover)}}
    if($WinD -and [Probe]::Neutral() -and ![Probe]::IsDesktop([Probe]::GetForegroundWindow())){
        [Probe]::WinD()
        try{
            Start-Sleep -Milliseconds 1100
            Assert-Probe ([Probe]::IsDesktop([Probe]::GetForegroundWindow()) -and [Probe]::IsWindowVisible($h) -and "$(Get-Bounds)" -eq "$r") 'Win+D desktop and visible card'
        }finally{
            if([Probe]::IsDesktop([Probe]::GetForegroundWindow()) -and [Probe]::Neutral()){[Probe]::WinD()}
        }
    }
    Start-Sleep -Milliseconds 950
    Assert-Probe ((Send-Probe 0x800A 32) -eq ($n+4)) 'No repeated recovery'
    Stop-Card
    [ordered]@{SHA256=(Get-FileHash $bin).Hash;Screens=$measure;OnCurrentVirtualDesktop=$current;Checks=$checks}|ConvertTo-Json -Depth 6|Set-Content (Join-Path $out 'report.json')
    "Passed $($checks.Count) checks"
}finally{
    if($proc -and !$proc.HasExited){$proc.Kill()}
    [void][Probe]::SetThreadDpiAwarenessContext($prev)
}

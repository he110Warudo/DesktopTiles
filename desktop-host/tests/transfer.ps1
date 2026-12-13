param([string]$Exe=(Join-Path $PSScriptRoot '..\target\release\DesktopTiles.exe'))
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot 'portal-tools.ps1')
$out=Join-Path (Split-Path $PSScriptRoot) ('target\transfer-'+[guid]::NewGuid().ToString('N'))
Write-Output $out
$source=Join-Path $out 'source'
$dest=Join-Path $out 'dest'
foreach($d in $source,$dest){[void][IO.Directory]::CreateDirectory($d)}
[IO.File]::WriteAllText((Join-Path $source '测试.txt'),'phase6 sample')
$previous=[Probe]::SetThreadDpiAwarenessContext(-4)
$front=[Probe]::GetForegroundWindow()
$cards=@()
$toggled=$false
try{
    $proc=Start-Process -FilePath $Exe -ArgumentList ('--diagnostics "'+$source+'" "'+$dest+'"') -PassThru -WindowStyle Hidden
    Start-Sleep -Milliseconds 1800
    do{
        $h=[Probe]::FindWindowExW(0,$h,'DesktopTiles.FolderPortal','DesktopTiles')
        if($h.ToInt64() -and [Probe]::Pid($h) -eq $proc.Id){$cards+=$h}
    }while($h.ToInt64())
    Assert-Probe ($cards.Count -eq 2) 'Two test windows'
    foreach($h in $cards){
        Wait-Value 30 1
        if((Send-Probe 0x800A 2) -eq 1){$from=$h}else{$to=$h}
    }
    Assert-Probe ($from -and $to) 'Source and destination registered for OLE'
    Assert-Probe ($front -eq [Probe]::GetForegroundWindow() -and [Probe]::Neutral()) 'Stable foreground'
    if(![Probe]::IsDesktop($front)){
        [Probe]::WinD()
        $toggled=$true
        Start-Sleep -Milliseconds 1200
    }
    try{
        $h=$from
        $r=Get-Bounds
        $scale=[RenderProbe]::GetDpiForWindow($h)/96.0
        $x=$r[0]+[int](65*$scale)
        $y=$r[1]+[int](110*$scale)
        $h=$to
        $d=Get-Bounds
        $tx=$d[0]+[int](160*$scale)
        $ty=$d[1]+[int](135*$scale)
        Assert-Probe ($r[2] -le $d[0] -or $r[0] -ge $d[2] -or $r[1] -ge $d[3] -or $r[3] -le $d[1]) 'No card overlap'
        Assert-Probe ([Probe]::Pid($from) -eq $proc.Id -and [Probe]::Pid($to) -eq $proc.Id -and [Probe]::DragTo($from,$x,$y,$to,$tx,$ty)) 'Drag between physical hits in same test process'
        Wait-Value 2 1
        $h=$from
        Wait-Value 2 0
        Assert-Probe (![IO.File]::Exists((Join-Path $source '测试.txt')) -and [IO.File]::ReadAllText((Join-Path $dest '测试.txt')) -eq 'phase6 sample') 'Same-volume move and both lists updated'
    }finally{
        if($toggled -and [Probe]::IsDesktop([Probe]::GetForegroundWindow())){[Probe]::WinD()}
    }
    Start-Sleep -Milliseconds 700
    $h=$to
    $xy=([int](110*$scale) -shl 16) -bor [int](65*$scale)
    if([Probe]::Pid($h) -ne $proc.Id){throw 'Lost test window'}
    [void][Probe]::PostMessageW($h,517,0,$xy)
    for($i=0;$i -lt 120;$i++){
        Start-Sleep -Milliseconds 40
        $menu=[Probe]::FindWindowExW(0,0,'#32768',$null)
        if([Probe]::Pid($menu) -eq $proc.Id -and [Probe]::IsWindowVisible($menu)){break}
    }
    [void][Probe]::PostMessageW($h,31,0,0)
    Assert-Probe ($i -lt 120) 'Visible native file menu'
    Start-Sleep -Milliseconds 350
    Wait-Value 5 1
    Assert-Probe (![Probe]::IsWindowVisible($menu) -and [IO.File]::Exists((Join-Path $dest '测试.txt'))) 'Dismissal preserves item'
    [IO.Directory]::Move($source,"$source-away")
    $h=$from
    Wait-Value 30 0
    [IO.Directory]::Move("$source-away",$source)
    Wait-Value 30 1
    Assert-Probe ((Send-Probe 0x800A 1) -eq 2) 'Drop registration removed and restored with directory'
    foreach($h in $cards){[void](Send-Probe 16)}
    Assert-Probe ($proc.WaitForExit(4000) -and $proc.ExitCode -eq 0) 'Clean OLE shutdown'
    @{SHA256=(Get-FileHash $Exe).Hash;Checks=$checks;Windows=[Environment]::OSVersion.Version.ToString()}|ConvertTo-Json|Set-Content (Join-Path $out 'report.json')
    "Passed $($checks.Count) checks"
}finally{
    foreach($h in $cards){
        if([Probe]::Pid($h) -eq $proc.Id){
            [void][Probe]::PostMessageW($h,31,0,0)
            [void][Probe]::PostMessageW($h,16,0,0)
        }
    }
    [void][Probe]::SetThreadDpiAwarenessContext($previous)
}

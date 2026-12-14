# Interactive test. Requires an idle keyboard and mouse. Only drag a confirmed
# physical hit on this process's card. Restore the desktop toggle in finally.
param([string]$Exe=(Join-Path $PSScriptRoot '..\target\release\DesktopTiles.exe'))
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot 'portal-tools.ps1')
$previous=[Probe]::SetThreadDpiAwarenessContext(-4)
$toggle=$false
$front=[Probe]::GetForegroundWindow()
$cards=@()
try{
    $path=(Resolve-Path (Join-Path $PSScriptRoot '..\src\portal')).Path
    $proc=Start-Process -FilePath $Exe -ArgumentList (('"'+$path+'" ')*2) -PassThru -WindowStyle Hidden
    Start-Sleep -Milliseconds 1200
    do{
        $h=[Probe]::FindWindowExW(0,$h,'DesktopTiles.FolderPortal','DesktopTiles')
        if($h.ToInt64() -and [Probe]::Pid($h) -eq $proc.Id){$cards+=$h}
    }while($h.ToInt64())
    Assert-Probe ($cards.Count -eq 2 -and $front -eq [Probe]::GetForegroundWindow() -and [Probe]::Neutral()) 'Two cards and stable foreground'
    if(![Probe]::IsDesktop($front)){
        [Probe]::WinD()
        $toggle=$true
        Start-Sleep -Milliseconds 1200
    }
    try{
        foreach($h in $cards){
            Assert-Probe ([Probe]::Above($h,[Probe]::ViewHost()) -and [Probe]::IsWindowVisible($h)) "Card above desktop $h"
        }
        $h=$cards[1]
        $scale=[RenderProbe]::GetDpiForWindow($h)/96.0
        $a=Get-Bounds
        $x=$a[0]+[int](100*$scale)
        $y=$a[1]+[int](27*$scale)
        [Console]::Error.WriteLine("Desktop $([Probe]::IsDesktop([Probe]::GetForegroundWindow())) neutral $([Probe]::Neutral()) physical $([Probe]::PhysicalCard($h,$x,$y)) hit $([Probe]::HitTest($h,$x,$y)) bounds $a")
        Assert-Probe ([Probe]::Pid($h) -eq $proc.Id -and [Probe]::HitTest($h,$x,$y) -eq 2 -and [Probe]::DragCard($h,$x,$y)) 'Native title drag'
        Start-Sleep -Milliseconds 400
        $b=Get-Bounds
        Assert-Probe (($b[0]-$a[0]) -eq 62 -and ($b[1]-$a[1]) -eq 26) 'Drag displacement'
        $x=$b[2]-4
        $y=$b[1]+[int](170*$scale)
        Assert-Probe ([Probe]::Pid($h) -eq $proc.Id -and [Probe]::HitTest($h,$x,$y) -eq 11 -and [Probe]::DragCard($h,$x,$y)) 'Native right edge drag'
        Start-Sleep -Milliseconds 400
        $c=Get-Bounds
        Assert-Probe (($c[2]-$b[2]) -eq 62 -and $c[0] -eq $b[0] -and $c[3] -eq $b[3]) "Width changed $b to $c"
        $x=$c[0]+[int](180*$scale)
        $y=$c[3]-4
        Assert-Probe ([Probe]::Pid($h) -eq $proc.Id -and [Probe]::HitTest($h,$x,$y) -eq 15 -and [Probe]::DragCard($h,$x,$y)) 'Native bottom edge drag'
        Start-Sleep -Milliseconds 400
        $d=Get-Bounds
        Assert-Probe (($d[3]-$c[3]) -eq 26 -and $d[1] -eq $c[1] -and $d[2] -eq $c[2]) "Height changed $c to $d"
        Assert-Probe ([Probe]::IsDesktop([Probe]::GetForegroundWindow())) 'No focus theft'
    }finally{
        if($toggle -and [Probe]::IsDesktop([Probe]::GetForegroundWindow())){[Probe]::WinD()}
    }
    Start-Sleep -Milliseconds 1100
    Assert-Probe ($front -eq [Probe]::GetForegroundWindow()) 'Original foreground restored'
    [ordered]@{Time=[DateTimeOffset]::Now.ToString('o');SHA256=(Get-FileHash $Exe).Hash;WinD=$toggle;Start=$a;Moved=$b;Wider=$c;Taller=$d;Checks=$checks}|ConvertTo-Json -Depth 4
}finally{
    foreach($h in $cards){
        if([Probe]::Pid($h) -eq $proc.Id){[void][Probe]::PostMessageW($h,16,0,0)}
    }
    if($proc){[void]$proc.WaitForExit(3000);$proc.Dispose()}
    [void][Probe]::SetThreadDpiAwarenessContext($previous)
}

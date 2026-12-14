param([string]$Exe=(Join-Path $PSScriptRoot '..\target\release\DesktopTiles.exe'))
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot 'portal-tools.ps1')
$out=Join-Path (Split-Path $PSScriptRoot) ('target\persist-'+[guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($out)
Write-Output $out
$bin=Join-Path $out 'DesktopTiles.exe'
Copy-Item -LiteralPath $Exe -Destination $bin
$file=Join-Path $out 'config.json'
$dir=Join-Path $out '资料'
[void][IO.Directory]::CreateDirectory($dir)
[IO.File]::WriteAllText((Join-Path $dir 'sample.txt'),'sample')
$seed=@{version=1;widgets=@(@{id='a';path=$dir;title='设计';position=@{x=-99999;y=-99999};size=@{width=472;height=400};appearance=@{opacity=0.78;cornerRadius=10;iconSize=32}},@{id='b';collapsed=$true;position=@{x=55;y=55}})}
$seed|ConvertTo-Json -Depth 8|Set-Content $file -Encoding utf8
$old=[Probe]::SetThreadDpiAwarenessContext(-4)
function Start-Layout{
    $script:proc=Start-Process -FilePath $bin -ArgumentList '--portable --diagnostics' -WindowStyle Hidden -RedirectStandardError (Join-Path $out "diagnostic.txt") -PassThru
    for($n=0;$n -lt 100;$n++){
        Start-Sleep -Milliseconds 60
        if($proc.HasExited){throw 'Startup failed'}
        $script:cards=@()
        $win=[IntPtr]::Zero
        do{
            $win=[Probe]::FindWindowExW(0,$win,'DesktopTiles.FolderPortal','DesktopTiles')
            if([Probe]::Pid($win) -eq $proc.Id){$script:cards+=$win}
        }while($win.ToInt64())
        if($cards.Count -eq 2){break}
    }
    Assert-Probe ($cards.Count -eq 2) 'Two restored windows'
    foreach($h in $cards){
        if((Send-Probe 0x800A 29) -eq 2){$main=$h}else{$other=$h}
    }
    $h=$other
    Wait-Value 27 1
    $script:h=$main
    $h=$main
    Wait-Value 2 1
    $script:scale=[RenderProbe]::GetDpiForWindow($main)/96.0
}
function Stop-Layout{
    Click-Card 300 378
    Assert-Probe ($proc.WaitForExit(4000) -and $proc.ExitCode -eq 0) 'Exit with entire layout'
}
try{
    Start-Layout
    $a=Get-Bounds
    Assert-Probe ($a[0] -gt -99999 -and $a[1] -gt -99999) 'Offscreen clamped'
    Start-Sleep -Milliseconds 800
    $cfg=Get-Content $file -Raw|ConvertFrom-Json
    Assert-Probe ($cfg.version -eq 2 -and $cfg.widgets[0].appearance.iconSize -eq 32 -and $cfg.widgets[0].appearance.opacity -eq 0.78) 'Migration and appearance'
    $initial=(Get-FileHash $file).Hash
    [void][Probe]::SetWindowPos($h,0,155,135,0,0,0x15)
    [void](Send-Probe 0x232)
    $scale=[RenderProbe]::GetDpiForWindow($h)/96.0
    $a=Get-Bounds
    Click-Card 335 378
    Start-Sleep -Milliseconds 70
    Click-Card 354 29
    Wait-Value 11 1
    Click-Card 370 378
    Assert-Probe ((Get-FileHash $file).Hash -eq $initial) 'Debounce'
    Stop-Layout
    $saved=Get-Content $file -Raw|ConvertFrom-Json
    Assert-Probe ($saved.widgets[0].locked -and $saved.widgets[0].view -eq 'list' -and $saved.widgets[0].position.x -eq 155 -and $saved.widgets[0].sort.field -eq 'modified') 'Immediate exit flush'
    Start-Layout
    $b=Get-Bounds
    Assert-Probe ($b[0] -eq 155 -and $b[1] -eq 135 -and ($b[2]-$b[0]) -eq ($a[2]-$a[0]) -and (Send-Probe 0x800A 26) -eq 1 -and (Send-Probe 0x800A 25) -eq 1 -and (Send-Probe 0x800A 11) -eq 1) 'Position, size, lock, view and sort after restart'
    # Simulate session broadcasts only on this test instance's controller.
    $card=$h
    Click-Card 335 378
    try{
        $h=[Probe]::FindWindowExW(0,0,'DesktopTiles.Controller','DesktopTiles')
        Assert-Probe ((Send-Probe 0x11) -eq 1) 'Session query accepted'
        [void](Send-Probe 0x16 0)
        Assert-Probe ((Get-Content $file -Raw|ConvertFrom-Json).widgets[0].view -eq 'list') 'Cancelled session retains debounce'
        [void](Send-Probe 0x16 1)
        Assert-Probe ((Get-Content $file -Raw|ConvertFrom-Json).widgets[0].view -eq 'grid') 'Confirmed session flush'
    }finally{$h=$card}
    Stop-Layout
    Copy-Item $file "$file.bak" -Force
    [IO.File]::WriteAllText($file,'{')
    Start-Layout
    Stop-Layout
    Assert-Probe ((Get-ChildItem "$file.corrupt-*").Count -eq 1 -and (Get-Content $file -Raw|ConvertFrom-Json).widgets.Count -eq 2) 'Quarantine and recover'
    [IO.File]::WriteAllText($file,'{"version":99}')
    $future=Start-Process -FilePath $bin -ArgumentList '--portable --diagnostics' -PassThru -WindowStyle Hidden
    Assert-Probe ($future.WaitForExit(3000) -and $future.ExitCode -ne 0 -and [IO.File]::ReadAllText($file) -eq '{"version":99}') 'Future config untouched'
    @{SHA256=(Get-FileHash $bin).Hash;Checks=$checks;Windows=[Environment]::OSVersion.Version.ToString()}|ConvertTo-Json|Set-Content (Join-Path $out 'report.json')
    "Passed $($checks.Count) checks"
}finally{
    foreach($win in $cards){if([Probe]::Pid($win) -eq $proc.Id){[void][Probe]::PostMessageW($win,16,0,0)}}
    [void][Probe]::SetThreadDpiAwarenessContext($old)
}

param(
    [ValidateRange(1,3600)][int]$Seconds=5,
    [ValidateSet('release','speed')][string]$Profile='release',
    [switch]$AnchorOnly,
    [switch]$Taskbar,
    [switch]$WinD,
    [switch]$Drag,
    [switch]$ShellLists
)
$ErrorActionPreference='Stop'
$project=Split-Path $PSScriptRoot -Parent
$exe=Get-Item (Join-Path $project "target\$Profile\DesktopHostProbe.exe")
$out=Join-Path $project ("target\probe-"+[guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory $out | Out-Null
Add-Type -Path (Join-Path $PSScriptRoot 'Probe.cs')
Add-Type -AssemblyName System.Drawing
$previousDpi=[Probe]::SetThreadDpiAwarenessContext(-4)
$checks=[Collections.Generic.List[object]]::new()
$processes=[ordered]@{}
$handles=@{}
$stats=[ordered]@{}
$failures=[Collections.Generic.List[string]]::new()
$lists=[ordered]@{}
function Test-Condition([bool]$test,[string]$reason) {
    if(!$test){$failures.Add($reason)}
}
function Save-CardImage([IntPtr]$h,[string]$name) {
    $r=[int[]]::new(4)
    if(![Probe]::GetWindowRect($h,$r)){throw 'Window missing'}
    $bmp=[Drawing.Bitmap]::new(($r[2]-$r[0]),($r[3]-$r[1]))
    $graphics=[Drawing.Graphics]::FromImage($bmp)
    $dc=$graphics.GetHdc()
    try{if(![Probe]::PrintWindow($h,$dc,2)){throw 'PrintWindow failed'}}
    finally{$graphics.ReleaseHdc($dc);$graphics.Dispose()}
    try{$bmp.Save((Join-Path $out "$name.png"),[Drawing.Imaging.ImageFormat]::Png)}
    finally{$bmp.Dispose()}
}
function Measure-Placement([string]$step) {
    $front=[Probe]::GetForegroundWindow()
    $shell=[Probe]::ViewHost()
    foreach($mode in $processes.Keys){
        $h=$handles[$mode]
        if([Probe]::Pid($h) -ne $processes[$mode].Id){throw "Missing $mode card"}
        $r=[int[]]::new(4)
        if(![Probe]::GetWindowRect($h,$r)){throw 'No bounds'}
        $x=[int](($r[0]+$r[2])/2)
        $y=[int](($r[1]+$r[3])/2)
        $center=[Probe]::RootAt($x,$y)
        $outside=[Probe]::RootAt(($r[0]-14),$y)
        $ex=[Probe]::GetWindowLongW($h,-20)
        $style=[Probe]::GetWindowLongW($h,-16)
        $predecessor=[Probe]::GetWindow($shell,3)
        $sample=[ordered]@{
            Step=$step;Mode=$mode;Bounds=$r
            Visible=[Probe]::IsWindowVisible($h);Iconic=[Probe]::IsIconic($h);Cloaked=[Probe]::Cloaked($h)
            NoCaption=($style -band 0x00c00000) -eq 0
            Tool=($ex -band 128) -ne 0;NoActivate=($ex -band 0x08000000) -ne 0;Topmost=($ex -band 8) -ne 0
            Shell=[Probe]::ClassOf($shell);AboveShell=[Probe]::Above($h,$shell)
            ShellTopmost=([Probe]::GetWindowLongW($shell,-20) -band 8) -ne 0
            ShellPrecededByCard=($predecessor -eq $h)
            ShellPrecededByTopmost=([Probe]::GetWindowLongW($predecessor,-20) -band 8) -ne 0
            ForegroundIsDesktop=[Probe]::IsDesktop($front);ForegroundIsProbe=([Probe]::ClassOf($front) -eq [Probe]::ClassName)
            BelowForeground=[Probe]::Above($front,$h)
            Draggable=([Probe]::HitTest($h,$x,$y) -eq 2)
            CenterIsCard=($center -eq $h);OutsideIsDesktop=[Probe]::IsDesktop($outside)
            PhysicalCard=[Probe]::PhysicalCard($h,$x,$y)
            DesktopAtCenter=[Probe]::IsDesktop($center)
            CardColorAtCenter=[Probe]::IsCardBackground($x,$y)
            HitInShowDesktop=if($step -eq 'show-desktop'){[Probe]::ClassOf($center)}else{$null}
            ActualPoint=@($x,$y)
            OutsideIsCard=($outside -eq $h)
        }
        $checks.Add($sample)
        Test-Condition ($sample.Tool -and $sample.NoActivate -and !$sample.Topmost -and $sample.NoCaption) "$step $mode styles"
        Test-Condition (!$sample.ForegroundIsProbe -and !$sample.OutsideIsCard -and $sample.Draggable) "$step $mode focus or input"
        if($mode -eq 'anchor'){
            Test-Condition ($sample.Visible -and !$sample.Iconic -and !$sample.Cloaked -and $sample.AboveShell) "$step anchor visibility"
            if($step -eq 'show-desktop'){
                Test-Condition ($sample.CenterIsCard -and $sample.PhysicalCard -and $sample.CardColorAtCenter -and $sample.OutsideIsDesktop) 'Anchor did not receive desktop hit or adjacent desktop was obstructed'
            }
            if($step -eq 'restored'){
                Test-Condition $sample.BelowForeground 'Restored app should be in front of card'
            }
        }
    }
}
"Evidence $out"
try {
    $initial=[Probe]::GetForegroundWindow()
    if($Taskbar -or $ShellLists) {
        Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
        function Get-TaskbarButtonCount {
            $bar=[Probe]::FindWindowExW(0,0,'Shell_TrayWnd',$null)
            if(!$bar){throw "Taskbar unavailable"}
            $tree=[Windows.Automation.AutomationElement]::FromHandle($bar)
            $nodes=$tree.FindAll([Windows.Automation.TreeScope]::Descendants,[Windows.Automation.Condition]::TrueCondition)
            @($nodes | Where-Object {$_.Current.ClassName -like '*TaskListButton*'}).Count
        }
        $lists['BeforeLaunch']=Get-TaskbarButtonCount
    }
    $modes=if($AnchorOnly){@('anchor')}else{@('anchor','bottom')}
    foreach($mode in $modes){
        $process=Start-Process -FilePath $exe.FullName -ArgumentList "--$mode" -WindowStyle Hidden -PassThru
        $processes[$mode]=$process
        $deadline=[DateTime]::UtcNow.AddSeconds(5)
        do {
            Start-Sleep -Milliseconds 100
            $h=[Probe]::Card($process.Id)
        }until($h -ne 0 -or $process.HasExited -or [DateTime]::UtcNow -gt $deadline)
        if(!$h){throw "No HWND for $mode"}
        $handles[$mode]=$h
        if($mode -eq 'bottom'){
            $r=[int[]]::new(4)
            if(![Probe]::GetWindowRect($h,$r)){throw 'No comparison bounds'}
            if(![Probe]::SetWindowPos($h,0,$r[0],($r[3]+40),0,0,0x15)){throw 'Could not separate the probes'}
        }
        Save-CardImage $h $mode
    }
    Start-Sleep -Milliseconds 400
    Measure-Placement 'startup'
    $broadcast=[Probe]::RegisterWindowMessageW("TaskbarCreated")
    if(!$broadcast){throw 'Missing TaskbarCreated ID'}
    foreach($h in $handles.Values){
        if(![Probe]::PostMessageW($h,$broadcast,0,0)){throw 'Probe restart notification failed'}
    }
    Start-Sleep -Milliseconds 350
    Measure-Placement 'simulated-broadcast'
    if($Taskbar -or $ShellLists){
        . (Join-Path $PSScriptRoot 'shell-lists.ps1')
    }
    if($Drag -and !$WinD){throw 'Drag needs -WinD'}
    if($WinD){
        $before=[Probe]::GetForegroundWindow()
        if(!$before -or [Probe]::IsDesktop($before) -or $before -ne $initial){throw 'Need a stable ordinary foreground before the paired Win+D test'}
        $toggled=$false
        try {
            [Probe]::WinD()
            $toggled=$true
            Start-Sleep -Milliseconds 1000
            Measure-Placement 'show-desktop'
            if($Drag){
                $start=$checks[$checks.Count-$processes.Count]
                if(![Probe]::DragCard($handles.anchor,$start.ActualPoint[0],$start.ActualPoint[1])){throw 'No safe probe hit for drag'}
                Start-Sleep -Milliseconds 500
                Measure-Placement 'dragged'
                $end=$checks[$checks.Count-$processes.Count]
                Test-Condition ($end.Bounds[0]-$start.Bounds[0] -eq 62 -and $end.Bounds[1]-$start.Bounds[1] -eq 26) 'Unexpected native drag displacement'
                Test-Condition ($end.CenterIsCard -and $end.ForegroundIsDesktop) 'Drag stole focus or misplaced the card'
            }
        }finally{
            if($toggled){
                $current=[Probe]::GetForegroundWindow()
                if([Probe]::IsDesktop($current)){[Probe]::WinD()}
                else{$failures.Add('Desktop not foreground, skipped second toggle to avoid disrupting another app')}
            }
        }
        Start-Sleep -Milliseconds 1100
        Measure-Placement 'restored'
        Test-Condition ([Probe]::GetForegroundWindow() -eq $before) 'Original foreground changed'
    }
    $cpu=@{}
    foreach($mode in $processes.Keys){
        $processes[$mode].Refresh()
        $cpu[$mode]=$processes[$mode].TotalProcessorTime.TotalMilliseconds
    }
    $clock=[Diagnostics.Stopwatch]::StartNew()
    Start-Sleep -Seconds $Seconds
    $elapsed=$clock.Elapsed.TotalMilliseconds
    foreach($mode in $processes.Keys){
        $p=$processes[$mode]
        $p.Refresh()
        $delta=$p.TotalProcessorTime.TotalMilliseconds-$cpu[$mode]
        $private=Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Filter "IDProcess=$($p.Id)" -ErrorAction SilentlyContinue
        $gpu=Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine -Filter "Name LIKE 'pid_$($p.Id)[_]%' " -ErrorAction SilentlyContinue
        $stats[$mode]=[ordered]@{
            Milliseconds=[Math]::Round($elapsed,1);CpuMs=$delta;PercentOfCore=(100*$delta/$elapsed)
            WorkingSet=$p.WorkingSet64;PrivateWorkingSet=$private.WorkingSetPrivate;PrivateBytes=$p.PrivateMemorySize64
            Commit=[Probe]::Commit($p.Handle);Threads=$p.Threads.Count;Handles=$p.HandleCount
            Gdi=[Probe]::GetGuiResources($p.Handle,0);User=[Probe]::GetGuiResources($p.Handle,1)
            GpuSample=if($gpu){($gpu | Measure-Object UtilizationPercentage -Sum).Sum}else{$null}
        }
    }
    Measure-Placement 'idle-end'
} catch {
    $failures.Add($_.Exception.Message)
} finally {
    foreach($mode in $processes.Keys){
        $p=$processes[$mode]
        $h=[Probe]::Card($p.Id)
        if($h -ne 0){[void][Probe]::PostMessageW($h,0xA5,2,0)}
        if(!$p.WaitForExit(3000)){$failures.Add("Timeout exiting $mode test instance");$p.Kill()}
        elseif($p.ExitCode -ne 0){$failures.Add("Error on $mode exit")}
        $p.Dispose()
    }
    [void][Probe]::SetThreadDpiAwarenessContext($previousDpi)
    $report=[ordered]@{System=[Environment]::OSVersion.Version.ToString();Profile=$Profile;ExeBytes=$exe.Length;
        Sha256=(Get-FileHash $exe.FullName).Hash;WinD=[bool]$WinD;Drag=[bool]$Drag;Lists=$lists;Samples=$checks;Resources=$stats;Failures=$failures}
    $report | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $out 'result.json') -Encoding utf8NoBOM
    $checks | ForEach-Object {[pscustomobject]$_} | Format-Table Step,Mode,Visible,Iconic,Cloaked,AboveShell,BelowForeground,CenterIsCard,OutsideIsDesktop -AutoSize | Out-String -Width 180
    $stats | ConvertTo-Json -Compress
    if($failures.Count){throw ($failures -join ', ')}
}

param(
    [string]$Exe=(Join-Path $PSScriptRoot '..\target\release\DesktopRenderProbe.exe'),
    [switch]$Portal,
    [ValidateRange(0,3600)][int]$Seconds=0
)
$ErrorActionPreference='Stop'
$exeFile=Get-Item -LiteralPath $Exe
Add-Type -Path (Join-Path $PSScriptRoot 'Probe.cs')
Add-Type -Path (Join-Path $PSScriptRoot 'Render.cs')
$previous=[Probe]::SetThreadDpiAwarenessContext(-4)
$h=[IntPtr]::Zero
$proc=$null
function Send-CardMessage([uint32]$msg,[int]$wp,[int]$lp){
    if($proc.HasExited -or [Probe]::Pid($h) -ne $proc.Id){throw 'Lost the test window'}
    $r=[IntPtr]::Zero
    if(![Probe]::SendMessageTimeoutW($h,$msg,$wp,$lp,2,2000,[ref]$r).ToInt64()){throw "Timeout $msg"}
    $r.ToInt64()
}
try{
    $front=[Probe]::GetForegroundWindow()
    $options=@{FilePath=$exeFile.FullName; PassThru=$true; WindowStyle='Hidden'}
    $class='DesktopTiles.Phase1'
    $title='DesktopTiles · 原生渲染验证'
    if($Portal){
        $class='DesktopTiles.FolderPortal'
        $title='DesktopTiles'
        $path=(Resolve-Path (Join-Path $PSScriptRoot '..\src\portal')).Path
        $options.ArgumentList='"'+$path+'"'
    }
    $proc=Start-Process @options
    for($i=0;$i -lt 100;$i++){
        Start-Sleep -Milliseconds 50
        if($proc.HasExited){throw 'Unexpected early exit'}
        do{
            $h=[Probe]::FindWindowExW(0,$h,$class,$title)
        }until($h -eq [IntPtr]::Zero -or [Probe]::Pid($h) -eq $proc.Id)
        if($h -ne [IntPtr]::Zero){break}
    }
    if($h -eq [IntPtr]::Zero){throw 'Window not found'}
    # Sample only the target PID. Never record other applications or captions.
    $ownForeground=$false
    for($j=0;$j -lt 16;$j++){
        Start-Sleep -Milliseconds 50
        if([Probe]::Pid([Probe]::GetForegroundWindow()) -eq $proc.Id){$ownForeground=$true}
    }
    $shell=[Probe]::ViewHost()
    $ex=[Probe]::GetWindowLongW($h,-20)
    $dpi=[RenderProbe]::GetDpiForWindow($h)
    $r=[int[]]::new(4)
    if(![Probe]::GetWindowRect($h,$r)){throw 'Cannot inspect bounds'}
    $x=$r[2]-[int](29*$dpi/96)
    $y=$r[1]+[int](27*$dpi/96)
    $checks=[ordered]@{
        NoOwnedForegroundObserved=(!$ownForeground)
        ForegroundUnchanged=($front -eq [Probe]::GetForegroundWindow() -and $front -ne $h)
        BelowForeground=([Probe]::IsDesktop($front) -or [Probe]::Above($front,$h))
        AboveDesktop=([Probe]::Above($h,$shell))
        Visible=([Probe]::IsWindowVisible($h) -and ![Probe]::IsIconic($h) -and [Probe]::Cloaked($h) -eq 0)
        Styles=(($ex -band 0x8080088) -eq 0x8080080)
        DiagnosticsDisabled=((Send-CardMessage 0x800A 7 0) -eq 0 -and (Send-CardMessage 0x800B 0 0) -eq 0)
        CloseButtonHit=([Probe]::HitTest($h,$x,$y) -eq 1)
    }
    $sample=$null
    if($Seconds){
        $proc.Refresh()
        $cpu=$proc.TotalProcessorTime.TotalMilliseconds
        $clock=[Diagnostics.Stopwatch]::StartNew()
        Start-Sleep -Seconds $Seconds
        $clock.Stop()
        $proc.Refresh()
        $delta=$proc.TotalProcessorTime.TotalMilliseconds-$cpu
        $private=Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Filter "IDProcess=$($proc.Id)" -ErrorAction SilentlyContinue
        $gpu=Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine -Filter "Name LIKE 'pid_$($proc.Id)[_]%' " -ErrorAction SilentlyContinue
        $sample=[ordered]@{
            Milliseconds=[Math]::Round($clock.Elapsed.TotalMilliseconds,1);CpuMs=$delta
            WorkingSet=$proc.WorkingSet64;PrivateWorkingSet=$private.WorkingSetPrivate;PrivateBytes=$proc.PrivateMemorySize64
            Commit=[Probe]::Commit($proc.Handle);Threads=$proc.Threads.Count;Handles=$proc.HandleCount
            Gdi=[Probe]::GetGuiResources($proc.Handle,0);User=[Probe]::GetGuiResources($proc.Handle,1)
            GpuSample=if($gpu){($gpu | Measure-Object UtilizationPercentage -Sum).Sum}else{$null}
        }
    }
    $xy=(($y-$r[1]) -shl 16) -bor ($x-$r[0])
    [void](Send-CardMessage 513 1 $xy)
    [void](Send-CardMessage 514 0 $xy)
    $checks.CleanClose=($proc.WaitForExit(2500) -and $proc.ExitCode -eq 0)
    $report=[ordered]@{
        Time=[DateTimeOffset]::Now.ToString('o')
        Windows=[Environment]::OSVersion.Version.ToString()
        SHA256=(Get-FileHash $exeFile.FullName).Hash
        Portal=[bool]$Portal
        Sample=$sample
        Dpi=$dpi
        Shell=[Probe]::ClassOf($shell)
        ForegroundIsDesktop=[Probe]::IsDesktop($front)
        Checks=$checks
    }
    $report|ConvertTo-Json -Depth 3
    if($checks.Values -contains $false){throw "Smoke check failures: $(($checks.Keys | Where-Object {!$checks[$_]}) -join ', ')"}
}finally{
    if($null -ne $proc){
        if(!$proc.HasExited -and $h -ne [IntPtr]::Zero -and [Probe]::Pid($h) -eq $proc.Id){
            [void][Probe]::PostMessageW($h,16,0,0)
            [void]$proc.WaitForExit(2000)
        }
        $proc.Dispose()
    }
    [void][Probe]::SetThreadDpiAwarenessContext($previous)
}

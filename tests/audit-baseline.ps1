param([string]$Exe=(Join-Path $PSScriptRoot '..\target\release\DesktopTiles.exe'),
      [ValidateRange(10,600)][int]$Seconds=60,
      [ValidateRange(400,20000)][int]$Big=10000)
$ErrorActionPreference='Stop'
Add-Type -Path (Join-Path $PSScriptRoot 'Probe.cs')
if([Probe]::FindWindowExW(0,0,'DesktopTiles.Controller','DesktopTiles').ToInt64()){
    throw 'DesktopTiles is already running. Use an isolated session.'
}
$exe=(Resolve-Path -LiteralPath $Exe).Path
$root=Join-Path (Split-Path $PSScriptRoot) ('target\baseline-'+[guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($root)
Write-Output $root
$results=[ordered]@{}
$cores=[Environment]::ProcessorCount

function New-Dir([string]$name){
    $p=Join-Path $root $name
    [void][IO.Directory]::CreateDirectory($p)
    $p
}
function New-Files([string]$dir,[int]$count){
    $stamp=[Text.Encoding]::UTF8.GetBytes('sample file used to measure scan cost' * 4)
    for($i=0;$i -lt $count;$i++){
        [IO.File]::WriteAllBytes((Join-Path $dir ('文件 {0:D5}.txt' -f $i)),$stamp)
    }
}
function Get-CardWindow([int]$processId){
    [Probe]::Card([uint32]$processId)
}
function Get-Probe([IntPtr]$h,[uint32]$key){
    $value=[IntPtr]::Zero
    if(![Probe]::SendMessageTimeoutW($h,0x800A,[IntPtr]$key,[IntPtr]::Zero,2,2500,[ref]$value)){return -1}
    $value.ToInt64()
}
function Get-Gpu([int]$processId){
    try{
        $samples=Get-Counter -Counter '\GPU Engine(*)\Utilization Percentage' -SampleInterval 1 -MaxSamples 5 -ErrorAction Stop
        $peak=$null
        foreach($sample in $samples){
            foreach($item in $sample.CounterSamples){
                if($item.InstanceName -like "*pid_${processId}_*" -and ($null -eq $peak -or $item.CookedValue -gt $peak)){$peak=$item.CookedValue}
            }
        }
        if($null -ne $peak){[math]::Round($peak,2)}
    }catch{$null}
}
function Measure-Case([string]$name,[string[]]$dirs,[switch]$empty,[int]$expect){
    $arguments=@('--diagnostics')
    if($empty){$arguments+='--empty'}
    foreach($directory in $dirs){$arguments+='"'+$directory+'"'}
    $p=Start-Process -FilePath $exe -ArgumentList $arguments -PassThru -WindowStyle Hidden
    try{
        Start-Sleep -Milliseconds 800
        $h=[IntPtr]::Zero
        if(!$empty){
            if($expect -gt 1000){Start-Sleep -Seconds 12}else{Start-Sleep -Seconds 4}
            $h=Get-CardWindow $p.Id
            if($h -eq [IntPtr]::Zero){throw "No card window for $name"}
        }else{Start-Sleep -Seconds 3}
        $controller=[Probe]::FindWindowExW(0,0,'DesktopTiles.Controller','DesktopTiles')
        if($p.HasExited -or [Probe]::Pid($controller) -ne $p.Id){throw 'Test process did not acquire its controller'}
        $p.Refresh()
        $cpu0=$p.TotalProcessorTime.TotalMilliseconds
        $wall=[Diagnostics.Stopwatch]::StartNew()
        Start-Sleep -Seconds $Seconds
        $wall.Stop()
        $p.Refresh()
        $cpu1=$p.TotalProcessorTime.TotalMilliseconds
        $entry=[ordered]@{
            Cores=$cores
            Seconds=[math]::Round($wall.Elapsed.TotalSeconds,2)
            CpuMs=[math]::Round($cpu1-$cpu0,1)
            IdleCpuPercent=[math]::Round((($cpu1-$cpu0)/1000/$wall.Elapsed.TotalSeconds/$cores)*100,3)
            OneCorePercent=[math]::Round((($cpu1-$cpu0)/1000/$wall.Elapsed.TotalSeconds)*100,3)
            WorkingSetMB=[math]::Round($p.WorkingSet64/1MB,1)
            PrivateMB=[math]::Round($p.PrivateMemorySize64/1MB,1)
            Handles=$p.HandleCount
            Gdi=[Probe]::GetGuiResources($p.Handle,0)
            User=[Probe]::GetGuiResources($p.Handle,1)
            Threads=$p.Threads.Count
        }
        if($h -ne [IntPtr]::Zero){
            $entry.Items=Get-Probe $h 2
            $entry.Scans=Get-Probe $h 9
            $entry.Live=Get-Probe $h 17
            $entry.Wakeups=Get-Probe $h 24
            $entry.Draws=Get-Probe $h 16
            $entry.Cards=Get-Probe $h 28
            if($entry.Cards -ne $dirs.Count){throw "Unexpected card count for $name"}
        }
        if($empty){$entry.Items=0}
        $entry.GpuPercent=Get-Gpu $p.Id
        if(!$empty -and ($entry.Items -ne $expect -or $entry.Live -ne 1)){throw "Invalid sample $name items=$($entry.Items) expected=$expect"}
    }finally{
        try{
            if(!$p.HasExited){
                $controller=[Probe]::FindWindowExW(0,0,'DesktopTiles.Controller','DesktopTiles')
                if([Probe]::Pid($controller) -eq $p.Id){
                    [void][Probe]::PostMessageW($controller,16,0,0)
                }
                if(!$p.WaitForExit(5000)){
                    # Only the process object created by this invocation.
                    $p.Kill()
                    [void]$p.WaitForExit(5000)
                    throw "Test process failed to exit for $name"
                }
            }
            if($p.ExitCode -ne 0){throw "Test process exited with code $($p.ExitCode)"}
        }finally{$p.Dispose()}
    }
    $script:results[$name]=$entry
    Write-Output ("{0}: {1}" -f $name,($entry|ConvertTo-Json -Compress))
}
try{
    Measure-Case 'empty' @() -empty
    $one=New-Dir 'one'
    Measure-Case 'one-empty-dir' @($one) -expect 0
    $five=@(); foreach($n in 1..5){$five+=New-Dir "five-$n"}
    Measure-Case 'five-empty-dirs' $five
    $twenty=@(); foreach($n in 1..20){$twenty+=New-Dir "twenty-$n"}
    Measure-Case 'twenty-empty-dirs' $twenty
    $small=New-Dir 'files-1000'; New-Files $small 1000
    Measure-Case 'one-dir-1000-files' @($small) -expect 1000
    if($Big -ne 1000){
        $large=New-Dir "files-$Big"; New-Files $large $Big
        Measure-Case "one-dir-$Big-files" @($large) -expect $Big
    }
}finally{
    $results | ConvertTo-Json -Depth 4 | Set-Content (Join-Path $root 'baseline.json')
    Write-Output ("RESULT {0}\baseline.json" -f $root)
}

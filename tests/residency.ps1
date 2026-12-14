param([string]$Exe=(Join-Path $PSScriptRoot '..\target\release\DesktopTiles.exe'),
      [ValidateRange(1,86400)][int]$Seconds=3600,
      [ValidateRange(1,600)][int]$Interval=60,
      [ValidateRange(1,20)][int]$Count=5,
      [ValidateRange(0,1000)][int]$Cycles=10,
      [switch]$LockLayout)
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot 'portal-tools.ps1')
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class Metrics {
    [StructLayout(LayoutKind.Sequential)]
    public struct IO { public ulong Reads,Writes,Other,ReadBytes,WriteBytes,OtherBytes; }
    [DllImport("kernel32.dll",SetLastError=true)]
    static extern bool GetProcessIoCounters(IntPtr h, out IO io);
    public static IO Read(IntPtr h){
        IO io;
        if(!GetProcessIoCounters(h,out io)) throw new System.ComponentModel.Win32Exception();
        return io;
    }
}
'@
$out=Join-Path (Split-Path $PSScriptRoot) ('target\residency-'+[guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($out)
Write-Output $out
$bin=Join-Path $out 'DesktopTiles.exe'
Copy-Item -LiteralPath $Exe -Destination $bin
$file=Join-Path $out 'config.json'
$widgets=foreach($i in 1..$Count){
    $dir=Join-Path $out "samples$i"
    [void][IO.Directory]::CreateDirectory((Join-Path $dir '归档'))
    foreach($name in '计划.txt','预算.xlsx','notes.md','示例.pdf','项目.docx','说明.txt'){
        [IO.File]::WriteAllText((Join-Path $dir $name),'sample')
    }
    @{id="w$i";locked=$LockLayout.IsPresent;path=$dir;size=@{width=472;height=400};position=@{x=24+(($i-1)%3)*630;y=32+[int][math]::Floor(($i-1)/3)*540}}
}
@{version=2;widgets=@($widgets)}|ConvertTo-Json -Depth 5|Set-Content $file
function Invoke-Controller([int]$id){
    $h=$control
    [void](Send-Probe 0x8027 $id)
}
function Get-Sample{
    $cim=Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Filter "IDProcess=$($proc.Id)"
    $gpu=@(Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine -Filter "Name LIKE 'pid_$($proc.Id)[_]%' " -ErrorAction SilentlyContinue)
    $io=[Metrics]::Read($proc.Handle)
    $sample=Get-Resources
    $sample.At=[DateTimeOffset]::Now.ToString('o')
    $sample.PrivateWorkingSet=$cim.WorkingSetPrivate
    $sample.PrivateCommit=[Probe]::Commit($proc.Handle)
    $sample.GpuEngines=$gpu.Count
    $sample.GpuPercentSum=if($gpu.Count){($gpu|Measure-Object UtilizationPercentage -Sum).Sum}else{$null}
    $sample.Writes=$io.Writes
    $sample.WriteBytes=$io.WriteBytes
    $sample.ConfigUtc=(Get-Item $file).LastWriteTimeUtc.ToString('o')
    $sample.Cards=@(foreach($h in $cards){
        [ordered]@{Frames=Send-Probe 0x800A 0;Scans=Send-Probe 0x800A 9;Wakeups=Send-Probe 0x800A 24;Cache=Send-Probe 0x800A 8;Live=Send-Probe 0x800A 17;Items=Send-Probe 0x800A 2;Visible=[Probe]::IsWindowVisible($h)}
    })
    return $sample
}
$previous=[Probe]::SetThreadDpiAwarenessContext(-4)
try{
    $proc=Start-Process -FilePath $bin -ArgumentList '--diagnostics --portable' -WindowStyle Hidden -PassThru
    Start-Sleep -Seconds 3
    $control=[Probe]::FindWindowExW(0,0,'DesktopTiles.Controller','DesktopTiles')
    Assert-Probe ([Probe]::Pid($control) -eq $proc.Id) 'Owned controller'
    $cards=@()
    $h=[IntPtr]::Zero
    do{
        $h=[Probe]::FindWindowExW(0,$h,'DesktopTiles.FolderPortal','DesktopTiles')
        if($h.ToInt64() -and [Probe]::Pid($h) -eq $proc.Id){$cards+=$h}
    }while($h.ToInt64())
    Assert-Probe ($cards.Count -eq $Count) 'Window count'
    foreach($h in $cards){Wait-Value 2 7;Wait-Value 17 1}
    $report=[ordered]@{SHA256=(Get-FileHash $bin).Hash;OS=[Environment]::OSVersion.Version.ToString();LogicalCpus=[Environment]::ProcessorCount;Count=$Count;Cycles=$Cycles;Locked=$LockLayout.IsPresent;RequestedSeconds=$Seconds;Visible=Get-Sample}
    if($Cycles){
        for($n=1;$n -le $Cycles;$n++){
            Invoke-Controller 3
            if($n -eq 1){
                Start-Sleep -Milliseconds 400
                $report.Hidden=Get-Sample
                Assert-Probe (!($report.Hidden.Cards.Visible -contains $true)) 'All hidden'
            }
            Invoke-Controller 2
            Start-Sleep -Milliseconds 120
        }
        Start-Sleep -Seconds 2
        $report.Restored=Get-Sample
        foreach($i in 0..($Count-1)){
            $card=$report.Restored.Cards[$i]
            Assert-Probe ($card.Visible -and $card.Frames -gt $report.Visible.Cards[$i].Frames -and $card.Items -eq 7) 'Card repainted after restore'
        }
    }
    $report.Samples=@(Get-Sample)
    $watch=[Diagnostics.Stopwatch]::StartNew()
    while($watch.Elapsed.TotalSeconds -lt $Seconds){
        Start-Sleep -Milliseconds ([math]::Max(1,[int](1000*[math]::Min($Interval,($Seconds-$watch.Elapsed.TotalSeconds)))))
        $report.Samples+=Get-Sample
        $report.Elapsed=$watch.Elapsed.TotalSeconds
        $report|ConvertTo-Json -Depth 7|Set-Content (Join-Path $out 'progress.json')
    }
    $a=$report.Samples[0]
    $b=$report.Samples[-1]
    $report.CpuMs=$b.CpuMs-$a.CpuMs
    $report.MachineCpuPercent=$report.CpuMs/($report.Elapsed*10*$report.LogicalCpus)
    $report.IntervalWriteBytes=$b.WriteBytes-$a.WriteBytes
    $report.StaticCounters=(($a.Cards|ConvertTo-Json -Compress) -eq ($b.Cards|ConvertTo-Json -Compress))
    $report.ConfigUnchanged=$a.ConfigUtc -eq $b.ConfigUtc
    Assert-Probe (!($b.Cards.Live -contains 0) -and !($b.Cards.Visible -contains $false)) 'All subscriptions live and cards visible'
    Invoke-Controller 6
    Assert-Probe ($proc.WaitForExit(8000) -and !$proc.ExitCode) 'Clean exit'
    $report.Checks=$checks
    $report|ConvertTo-Json -Depth 7|Set-Content (Join-Path $out 'report.json')
    [pscustomobject]$report|Select-Object Elapsed,CpuMs,IntervalWriteBytes,StaticCounters,ConfigUnchanged
    if(!$report.ConfigUnchanged){throw 'Config modified, exclude affected intervals from idle measurements'}
}finally{
    if($proc -and !$proc.HasExited){$proc.Kill()}
    [void][Probe]::SetThreadDpiAwarenessContext($previous)
}

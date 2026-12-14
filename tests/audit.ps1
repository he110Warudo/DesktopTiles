param([string]$Exe=(Join-Path $PSScriptRoot '..\target\release\DesktopTiles.exe'),
      [ValidateRange(1,300)][int]$Seconds=30,
      [switch]$DailyOnly)
$ErrorActionPreference='Stop'
$exeFile=Get-Item -LiteralPath $Exe
$out=Join-Path $PSScriptRoot ('..\target\scale-'+[guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $out|Out-Null
$out=(Resolve-Path -LiteralPath $out).Path
Write-Output $out
. (Join-Path $PSScriptRoot 'portal-tools.ps1')
$paths=foreach($n in 1..20){
    $dir=Join-Path $out "样例 $n"
    [void][IO.Directory]::CreateDirectory($dir)
    foreach($name in '任务.txt','计划.txt','说明.txt','补充.txt','资料.txt','模板.txt'){
        [IO.File]::WriteAllText((Join-Path $dir $name),"Test $n")
    }
    [void][IO.Directory]::CreateDirectory((Join-Path $dir '归档'))
    '"'+$dir+'"'
}
$samples=[ordered]@{}
$cases=if($DailyOnly){5}else{1,5,20,1000,10000}
foreach($count in $cases){
    'case '+$count; $nCards=[Math]::Min($count,20); $items=7
    if($count -eq 1 -or $count -ge 1000){
        $nCards=1;$items=if($count -eq 1){0}else{$count}
        $d=Join-Path $out "files$count";[void][IO.Directory]::CreateDirectory($d)
        for($i=0;$i -lt $items;$i++){[IO.File]::WriteAllText("$d\$i.txt","")}
        $argsList='"'+$d+'"'
    }else{$argsList=$paths[0..($count-1)] -join ' '}
    $proc=Start-Process -FilePath $exeFile.FullName -ArgumentList ('--diagnostics '+$argsList) -PassThru -WindowStyle Hidden
    try{
        Start-Sleep -Seconds 2
        $cards=@()
        $h=[IntPtr]::Zero
        do{
            $h=[Probe]::FindWindowExW(0,$h,'DesktopTiles.FolderPortal','DesktopTiles')
            if($h.ToInt64() -and [Probe]::Pid($h) -eq $proc.Id){$cards+=$h}
        }while($h.ToInt64())
        Assert-Probe ($cards.Count -eq $nCards) "$count live windows"
        foreach($h in $cards){
            Wait-Value 2 $items
            Wait-Value 17 1
            Assert-Probe ([Probe]::IsWindowVisible($h) -and [Probe]::Above($h,[Probe]::ViewHost()) -and (Send-Probe 0x800A 17) -eq 1) "Visible, expected entries and active watch $h"
        }
        $initial=Get-Counters;$before=Get-Resources
        $timer=[Diagnostics.Stopwatch]::StartNew()
        Start-Sleep -Seconds $Seconds
        $timer.Stop()
        $after=Get-Resources
        $private=Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Filter "IDProcess=$($proc.Id)" -ErrorAction SilentlyContinue
        $gpu=Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine -Filter "Name LIKE 'pid_$($proc.Id)[_]%' " -ErrorAction SilentlyContinue
        $samples["Cards$count"]=[ordered]@{
            Initial=$initial;Final=Get-Counters;Before=$before;After=$after;Seconds=$timer.Elapsed.TotalSeconds;CpuDeltaMs=$after.CpuMs-$before.CpuMs
            PrivateWorkingSet=$private.WorkingSetPrivate;Commit=[Probe]::Commit($proc.Handle)
            GpuSample=if($gpu){($gpu|Measure-Object UtilizationPercentage -Sum).Sum}else{$null}
        }
        $samples["Cards$count"]|ConvertTo-Json -Depth 5|Set-Content "$out\$count.json"
        foreach($h in $cards){[void](Send-Probe 16)}
        Assert-Probe ($proc.WaitForExit(3000) -and $proc.ExitCode -eq 0) "Clean exit $count"
    }finally{
        if(!$proc.HasExited){
            foreach($h in $cards){
                if([Probe]::Pid($h) -eq $proc.Id){[void][Probe]::PostMessageW($h,16,0,0)}
            }
        }
        $proc.Dispose()
    }
}
[ordered]@{
    Time=[DateTimeOffset]::Now.ToString("o");Windows=[Environment]::OSVersion.Version.ToString()
    Bytes=$exeFile.Length;SHA256=(Get-FileHash $exeFile.FullName).Hash;Samples=$samples;Checks=$checks
}|ConvertTo-Json -Depth 7|Set-Content -LiteralPath (Join-Path $out 'report.json') -Encoding utf8
"Passed $($checks.Count) checks"

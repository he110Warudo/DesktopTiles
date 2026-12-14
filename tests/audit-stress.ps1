param([ValidateRange(1,3600)][int]$Seconds=30,
      [ValidateSet('release','speed')][string]$Profile='release')
$ErrorActionPreference='Stop'
$project=Split-Path $PSScriptRoot -Parent
$exe=Get-Item (Join-Path $project "target\$Profile\DesktopTiles.exe")
$out=Join-Path $project ("target\multi-"+[guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory $out | Out-Null
Write-Output $out
. (Join-Path $PSScriptRoot 'portal-tools.ps1')
Add-Type -Path (Join-Path $PSScriptRoot 'Picker.cs')
function Get-Cards{
    $item=[IntPtr]::Zero
    do{
        $item=[Probe]::FindWindowExW(0,$item,'DesktopTiles.FolderPortal','DesktopTiles')
        if($item.ToInt64() -and [Probe]::Pid($item) -eq $proc.Id){$item}
    }while($item.ToInt64())
}
function Get-NewCard{
    $old=@(Get-Cards)
    Click-Card 440 378
    Wait-Value 28 ($old.Count+1)
    $new=@(Get-Cards|Where-Object {$_ -notin $old})
    if($new.Count -ne 1){throw "Unexpected add result"}
    $new[0]
}
function Close-Added{
    $h=Get-NewCard
    if((Send-Probe 0x800A 1) -ne 0){throw 'Not an empty card'}
    Click-Card 440 29
}
$previous=[Probe]::SetThreadDpiAwarenessContext(-4)
$dir=Join-Path $out 'events'
[void][IO.Directory]::CreateDirectory($dir)
$proc=Start-Process -FilePath $exe.FullName -ArgumentList ('--diagnostics "'+$dir+'"') -WindowStyle Hidden -PassThru
try{
 Start-Sleep -Seconds 2
 $h=@(Get-Cards)[0]
 Wait-Value 17 1
 $scale=(Send-Probe 0x800A 12)/96.0
 $data=[ordered]@{start=Get-Resources}
 $timer=[Diagnostics.Stopwatch]::StartNew()
 for($i=0;$i -lt 500;$i++){
    $file=Join-Path $dir "临时$i.txt"
    [IO.File]::WriteAllText($file,'x')
    [IO.File]::Delete($file)
 }
 [IO.File]::WriteAllText((Join-Path $dir 'end.txt'),'ok')
 Wait-Value 2 1
 $data.ms=$timer.ElapsedMilliseconds
 if(![IO.File]::Exists((Join-Path $dir 'end.txt')) -or [IO.Directory]::GetFiles($dir).Count -ne 1){throw 'Unexpected directory state'}
 $data.burst=Get-Counters
 $data.afterBurst=Get-Resources
 for($i=0;$i -lt 200;$i++){
    if([Probe]::Pid($h) -ne $proc.Id -or ![Probe]::SetWindowPos($h,0,(50+$i),100,0,0,21)){throw 'move'}
    Start-Sleep -Milliseconds 10
 }
 $data.move=Get-Counters
 $data.afterMove=Get-Resources
 for($i=0;$i -lt 5;$i++){Close-Added}
 Start-Sleep -Milliseconds 500
 $data.warm=Get-Resources
 for($i=1;$i -le 100;$i++){
    Close-Added
    if($i%25 -eq 0){Start-Sleep -Milliseconds 250;$data["cycle$i"]=Get-Resources}
 }
 Wait-Value 28 1
 $data.idle=Get-Counters
 $timer.Restart()
 Start-Sleep -Seconds $Seconds
 $data.elapsed=$timer.Elapsed.TotalSeconds
 $data.end=Get-Resources
 $data.last=Get-Counters
 $data|ConvertTo-Json -Depth 5|Set-Content "$out/stress.json"
}finally{
 foreach($h in @(Get-Cards)){[void](Send-Probe 16)}
 if(!$proc.WaitForExit(5000) -or $proc.ExitCode -ne 0){throw 'exit'}
 $proc.Dispose()
 [void][Probe]::SetThreadDpiAwarenessContext($previous)
}

#requires -Version 7.4
param([string]$Exe=(Join-Path $PSScriptRoot '..\target\release\DesktopTiles.exe'))
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot 'portal-tools.ps1')
$out=Join-Path (Split-Path $PSScriptRoot) ('target\portable-'+[guid]::NewGuid().ToString('N'))
Write-Output $out
$local=Join-Path $out 'isolated'
[void][IO.Directory]::CreateDirectory($local)
$default=Join-Path $local 'DesktopTiles\config.json'
$samples=@()
if([Probe]::FindWindowExW(0,0,'DesktopTiles.Controller','DesktopTiles').ToInt64()){throw 'Another controller is active'}
foreach($mode in 'portable','default'){
    $folder=Join-Path $out $mode
    [void][IO.Directory]::CreateDirectory($folder)
    $bin=Join-Path $folder 'DesktopTiles.exe'
    Copy-Item -LiteralPath $Exe -Destination $bin
    $adjacent=Join-Path $folder 'config.json'
    $file=if($mode -eq 'portable'){$adjacent}else{$default}
    Assert-Probe (@(Get-ChildItem -Force $folder).Count -eq 1) "$mode starts with only EXE"
    $options=@{FilePath=$bin;WorkingDirectory=$folder;PassThru=$true;WindowStyle='Hidden';Environment=@{LOCALAPPDATA=$local}}
    if($mode -eq 'portable'){$options.ArgumentList='--portable'}
    foreach($launch in 1,2){
        $proc=Start-Process @options
        try{
            for($i=0;$i -lt 150;$i++){
                Start-Sleep -Milliseconds 50
                $h=[Probe]::FindWindowExW(0,0,'DesktopTiles.Controller','DesktopTiles')
                if([Probe]::Pid($h) -eq $proc.Id -and (Test-Path -LiteralPath $file)){break}
                if($proc.HasExited){throw "Early exit $($proc.ExitCode)"}
            }
            Assert-Probe ($i -lt 150) "$mode controller and isolated config"
            $win=[IntPtr]::Zero
            do{
                $win=[Probe]::FindWindowExW(0,$win,'DesktopTiles.FolderPortal','DesktopTiles')
            }while($win.ToInt64() -and [Probe]::Pid($win) -ne $proc.Id)
            Assert-Probe ([Probe]::Pid($win) -eq $proc.Id -and [Probe]::IsWindowVisible($win)) "$mode visible native window"
            $layout=Get-Content -LiteralPath $file -Raw|ConvertFrom-Json
            Assert-Probe ($layout.version -eq 2 -and $layout.widgets.Count -eq 1 -and !$layout.settings.startWithWindows) "$mode default settings"
            if($launch -eq 1){$id=$layout.widgets[0].id}
            else{Assert-Probe ($id -and $layout.widgets[0].id -eq $id) "$mode same card after relaunch"}
            if($mode -eq 'portable'){
                Assert-Probe (!(Test-Path -LiteralPath $default)) 'Portable launch leaves isolated LocalAppData untouched by configuration'
            }else{
                Assert-Probe (!(Test-Path -LiteralPath $adjacent)) 'Default launch keeps configuration out of EXE folder'
            }
            $filter="OwningProcess=$($proc.Id)"
            $tcp=@(Get-CimInstance -Namespace root/StandardCimv2 -ClassName MSFT_NetTCPConnection -Filter $filter)
            $udp=@(Get-CimInstance -Namespace root/StandardCimv2 -ClassName MSFT_NetUDPEndpoint -Filter $filter)
            $samples+=@{Mode=$mode;Launch=$launch;Tcp=$tcp.Count;Udp=$udp.Count}
            Assert-Probe (!$tcp.Count -and !$udp.Count) "$mode no TCP or UDP endpoints at sample"
            [void](Send-Probe 16)
            Assert-Probe ($proc.WaitForExit(8000) -and !$proc.ExitCode) "$mode normal controller exit"
        }finally{
            if(!$proc.HasExited){$proc.Kill()}
            $proc.Dispose()
        }
    }
}
[ordered]@{SHA256=(Get-FileHash $bin).Hash;OS=[Environment]::OSVersion.Version.ToString();Samples=$samples;Checks=$checks}|ConvertTo-Json -Depth 5|Set-Content (Join-Path $out 'report.json')
"Passed $($checks.Count) checks"

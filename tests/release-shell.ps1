# Taskbar, maximized ordinary window and optional pinned switcher on an idle session.
param([string]$Exe=(Join-Path $PSScriptRoot '..\target\release\DesktopTiles.exe'),[switch]$ShellLists)
$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot 'portal-tools.ps1')
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
Add-Type -TypeDefinition @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class TestCaption {
    [DllImport("user32.dll",CharSet=CharSet.Unicode)]
    static extern IntPtr SendMessageTimeoutW(IntPtr h,uint m,IntPtr w,string text,uint flags,uint timeout,out IntPtr result);
    [DllImport("user32.dll",CharSet=CharSet.Unicode)]
    static extern int GetWindowTextW(IntPtr h,StringBuilder buffer,int count);
    public static bool Set(IntPtr h,string caption){
        IntPtr result;
        if(SendMessageTimeoutW(h,12,IntPtr.Zero,caption,2,2000,out result)==IntPtr.Zero)return false;
        var buf=new StringBuilder(128);
        return GetWindowTextW(h,buf,buf.Capacity)>0 && buf.ToString()==caption;
    }
}
'@
function Get-TaskbarButtonCount{
    $bar=[Probe]::FindWindowExW(0,0,'Shell_TrayWnd',$null)
    if(!$bar){throw 'Taskbar unavailable'}
    $tree=[Windows.Automation.AutomationElement]::FromHandle($bar)
    $nodes=$tree.FindAll([Windows.Automation.TreeScope]::Descendants,[Windows.Automation.Condition]::TrueCondition)
    @($nodes|Where-Object {$_.Current.ClassName -like '*TaskListButton*'}).Count
}
$failures=[Collections.Generic.List[string]]::new()
function Test-Condition([bool]$test,[string]$reason){
    if(!$test){$failures.Add($reason)}
}
if([Probe]::FindWindowExW(0,0,'DesktopTiles.Controller','DesktopTiles').ToInt64()){throw 'Another controller is active'}
$out=Join-Path (Split-Path $PSScriptRoot) ('target\release-shell-'+[guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($out)
Write-Output $out
$bin=Join-Path $out 'DesktopTiles.exe'
Copy-Item -LiteralPath $Exe -Destination $bin
$handles=@{}
$lists=[ordered]@{}
$initial=[Probe]::GetForegroundWindow()
$lists.BeforeLaunch=Get-TaskbarButtonCount
$probeCaption='PortalProbe'+[guid]::NewGuid().ToString('N')
try{
    $proc=Start-Process -FilePath $bin -ArgumentList '--portable' -WindowStyle Hidden -PassThru
    Start-Sleep -Milliseconds 1500
    do{
        $h=[Probe]::FindWindowExW(0,$h,'DesktopTiles.FolderPortal','DesktopTiles')
    }while($h.ToInt64() -and [Probe]::Pid($h) -ne $proc.Id)
    Assert-Probe ([Probe]::Pid($h) -eq $proc.Id -and [Probe]::IsWindowVisible($h)) 'Owned visible card'
    $handles['card']=$h
    Assert-Probe ([TestCaption]::Set($h,$probeCaption)) 'Test caption confirmed'
    $style=[Probe]::GetWindowLongW($h,-20)
    $lists.ToolWindow=[bool]($style -band 0x80)
    $lists.AppWindow=[bool]($style -band 0x40000)
    $lists.Topmost=[bool]($style -band 8)
    Test-Condition ($lists.ToolWindow -and !$lists.AppWindow -and !$lists.Topmost) 'Unexpected styles'
    . (Join-Path $PSScriptRoot 'shell-lists.ps1')
    $lists.CardVisibleAfter=[Probe]::IsWindowVisible($h) -and [Probe]::Cloaked($h) -eq 0
    $lists.OriginalForegroundAfter=([Probe]::GetForegroundWindow() -eq $initial)
    Test-Condition ($lists.CardVisibleAfter -and [Probe]::Above($h,[Probe]::ViewHost())) 'Card layer lost'
    [void](Send-Probe 16)
    Assert-Probe ($proc.WaitForExit(4000) -and !$proc.ExitCode) 'Clean exit'
}finally{
    if($proc -and !$proc.HasExited -and [Probe]::Pid($h) -eq $proc.Id){[void][Probe]::PostMessageW($h,16,0,0)}
    $report=[ordered]@{SHA256=(Get-FileHash $bin).Hash;OS=[Environment]::OSVersion.Version.ToString();Lists=$lists;Checks=$checks;Failures=$failures}
    $report|ConvertTo-Json -Depth 6|Set-Content (Join-Path $out 'report.json')
}
if($failures.Count){throw ($failures -join ', ')}

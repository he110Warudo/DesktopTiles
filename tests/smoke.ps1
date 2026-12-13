param([int]$Seconds=8,[string]$Profile="release",[switch]$CheckRename)
$ErrorActionPreference="Stop"
$project = Split-Path $PSScriptRoot -Parent
$exe = Get-Item (Join-Path $project "target\$Profile\DesktopTiles.exe")
if (Get-Process DesktopTiles -ErrorAction SilentlyContinue) { throw "Exit the running instance before testing" }
$root = Join-Path $project ("target\smoke-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory $root | Out-Null
Copy-Item -LiteralPath $exe.FullName -Destination $root
$testExe = Join-Path $root "DesktopTiles.exe"
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public class TilesTest {
    [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowW(string cls,string title);
    [DllImport("user32.dll")] public static extern int GetWindowThreadProcessId(IntPtr h,out int pid);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] public static extern int GetWindowLongW(IntPtr h,int n);
    [DllImport("user32.dll")] public static extern int GetGuiResources(IntPtr p,int n);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h,[Out]int[] r);
    [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr h,int id);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h,IntPtr dc,uint flags);
    [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h,uint m,IntPtr w,IntPtr l);
    [DllImport("user32.dll")] public static extern IntPtr GetWindow(IntPtr h,uint cmd);
    [DllImport("user32.dll")] public static extern IntPtr GetShellWindow();
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern uint RegisterWindowMessageW(string text);
    [StructLayout(LayoutKind.Sequential)]
    public struct Memory {
        public uint Size, PageFaults;
        public UIntPtr PeakWS, CurrentWS, PeakPaged, CurrentPaged, PeakNonpaged, CurrentNonpaged, PagefileUsage, PeakPagefileUsage, PrivateUsage;
    }
    [DllImport("kernel32.dll")] public static extern bool K32GetProcessMemoryInfo(IntPtr process,ref Memory memory,uint size);
    public static ulong Commit(IntPtr process) {
        var m=new Memory();
        m.Size=(uint)Marshal.SizeOf(m);
        if(!K32GetProcessMemoryInfo(process,ref m,m.Size)) throw new Exception("Memory counter unavailable");
        return m.PrivateUsage.ToUInt64();
    }
    [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr ctx);
}
'@
function Get-TestWindow([string]$Title) {
    $handle=[TilesTest]::FindWindowW("DesktopTiles.FolderPortal",$Title)
    $owner=0
    [void][TilesTest]::GetWindowThreadProcessId($handle,[ref]$owner)
    if ($owner -ne $process.Id) {throw "Missing test window $Title"}
    $handle
}
function Save-TestImage([IntPtr]$handle,[string]$name){
    $r=[int[]]::new(4)
    if (![TilesTest]::GetWindowRect($handle,$r)) {throw "No rectangle"}
    $bitmap=[Drawing.Bitmap]::new(($r[2]-$r[0]),($r[3]-$r[1]))
    $g=[Drawing.Graphics]::FromImage($bitmap)
    $dc=$g.GetHdc()
    try { [void][TilesTest]::PrintWindow($handle,$dc,2) }
    finally { $g.ReleaseHdc($dc); $g.Dispose() }
    $bitmap.Save((Join-Path $root $name),[Drawing.Imaging.ImageFormat]::Png)
    $bitmap.Dispose()
    "$name $r"
}
$cards = foreach($i in 0..2){
    $folder=Join-Path $root "folder$i"
    New-Item -ItemType Directory $folder | Out-Null
    New-Item -ItemType Directory (Join-Path $folder "设计稿") | Out-Null
    foreach($file in @("Project plan.txt","清单.csv","prototype.html","notes.md","Team feedback.docx","财务报表.xlsx","readme.pdf","archive.zip","Long document name for testing.txt")){
        Set-Content -LiteralPath (Join-Path $folder $file) -Value "Test"
    }
    @{id="card$i";title=@("工作区","Project files","归档")[ $i ];path=$folder;position=@{x=(40+$i*460);y=80};view=@("grid","list","grid")[$i];appearance=@{color=@(0xf4f7fc,0x19202b,0x19202b)[$i]}}
}
$config=Join-Path $root "config.json"
@{version=1;widgets=$cards} | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $config -Encoding utf8NoBOM
$previousLog=$env:DESKTOPTILES_LOG
$env:DESKTOPTILES_LOG=Join-Path $root "app.log"
$previousDpi=[TilesTest]::SetThreadDpiAwarenessContext(-4)
"Root $root"
$controller=[IntPtr]::Zero
try {
    $foreground=[TilesTest]::GetForegroundWindow()
    $process=Start-Process -FilePath $testExe -ArgumentList "--portable" -PassThru -WindowStyle Hidden
    Start-Sleep -Milliseconds 2200
    if($process.HasExited){throw "Early exit"}
    $controller=Get-TestWindow "DesktopTiles"
    $after=[TilesTest]::GetForegroundWindow()
    $foregroundOwner=0
    [void][TilesTest]::GetWindowThreadProcessId($after,[ref]$foregroundOwner)
    "Foreground unchanged $($foreground -eq $after), owned by test app $($foregroundOwner -eq $process.Id)"
    if($foregroundOwner -eq $process.Id){throw "Unexpected startup activation"}
    $index=0
    foreach($card in $cards){
        $hwnd=Get-TestWindow $card.title
        $ex=[TilesTest]::GetWindowLongW($hwnd,-20)
        $visible=[TilesTest]::IsWindowVisible($hwnd)
        $shell=[TilesTest]::GetShellWindow()
        $current=$hwnd
        $above=$false
        for ($j=0;$j -lt 500 -and $current -ne 0;$j++) {
            $current=[TilesTest]::GetWindow($current,2)
            if ($current -eq $shell) {$above=$true;break}
        }
        "Card $index visible=$visible ex=$ex aboveShell=$above"
        if (!$visible -or !$above -or ($ex -band 8) -or !($ex -band 128)) {throw "Topmost or missing tool window"}
        Save-TestImage $hwnd "view$index.png"
        $index++
    }
    $first=Get-TestWindow $cards[0].title
    # Deliver only to our isolated controller. This does not restart the user's Explorer.
    [void][TilesTest]::PostMessageW($controller,[TilesTest]::RegisterWindowMessageW("TaskbarCreated"),0,0)
    [void][TilesTest]::PostMessageW($controller,0x7e,0,0)
    [void][TilesTest]::PostMessageW($controller,0x31a,0,0)
    Start-Sleep -Milliseconds 300
    if ($CheckRename) {
        [void][TilesTest]::PostMessageW($first,0x100,0x24,0)
        [void][TilesTest]::PostMessageW($first,0x100,0x71,0)
        Start-Sleep -Milliseconds 600
        $dialog=[TilesTest]::FindWindowW("#32770","重命名（包括扩展名）")
        $owner=0
        [void][TilesTest]::GetWindowThreadProcessId($dialog,[ref]$owner)
        if ($owner -ne $process.Id) { throw "Test rename dialog not found" }
        Start-Sleep -Milliseconds 900
        Save-TestImage $dialog "view4.png"
        $edit=[TilesTest]::GetDlgItem($dialog,100)
        [void][TilesTest]::GetWindowThreadProcessId($edit,[ref]$owner)
        if ($owner -ne $process.Id){ throw "No test edit" }
        foreach($character in "设计终稿".ToCharArray()){[void][TilesTest]::PostMessageW($edit,0x102,[int]$character,1)}
        Start-Sleep -Milliseconds 200
        Save-TestImage $dialog "view5.png"
        [void][TilesTest]::PostMessageW($dialog,0x111,1,0)
        Start-Sleep -Milliseconds 2500
        if (!(Test-Path -LiteralPath (Join-Path $cards[0].path "设计终稿") -PathType Container)){ throw "IFileOperation rename failed" }
        "Shell rename succeeded"
    }
    $p=Join-Path $cards[0].path "新增.txt"
    Set-Content -LiteralPath $p -Value "new"
    Start-Sleep -Milliseconds 400
    Rename-Item -LiteralPath $p -NewName "Renamed.txt"
    Start-Sleep -Milliseconds 400
    Remove-Item -LiteralPath (Join-Path $cards[0].path "Renamed.txt")
    Start-Sleep -Milliseconds 400
    [void][TilesTest]::PostMessageW($first,0xA3,2,0)
    Start-Sleep -Milliseconds 800
    if (!(Get-Content -LiteralPath $config -Raw | ConvertFrom-Json).widgets[0].collapsed) {throw "Collapse was not saved"}
    [void][TilesTest]::PostMessageW($first,0xA3,2,0)
    Start-Sleep -Milliseconds 1200
    $process.Refresh()
    $start=$process.TotalProcessorTime.TotalMilliseconds
    $logSize=(Get-Item $env:DESKTOPTILES_LOG).Length
    $timer=[Diagnostics.Stopwatch]::StartNew()
    Start-Sleep -Seconds $Seconds
    $process.Refresh()
    $elapsed=$timer.Elapsed.TotalMilliseconds
    $cpu=$process.TotalProcessorTime.TotalMilliseconds-$start
    $noUpdate=$logSize -eq (Get-Item $env:DESKTOPTILES_LOG).Length
    $private=(Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Filter "IDProcess=$($process.Id)" -ErrorAction SilentlyContinue).WorkingSetPrivate
    $gpu=Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine -Filter "Name LIKE 'pid_$($process.Id)[_]%' " -ErrorAction SilentlyContinue
    $gpuValue=if ($gpu) { ($gpu | Measure-Object UtilizationPercentage -Sum).Sum } else {"unavailable"}
    [pscustomobject]@{
        ExeBytes=$exe.Length;Ms=$elapsed;CpuMs=$cpu;OneCorePercent=100*$cpu/$elapsed
        WorkingSet=$process.WorkingSet64;PrivateWorkingSet=$private;PrivateBytes=$process.PrivateMemorySize64
        Commit=[TilesTest]::Commit($process.Handle);UnchangedLog=$noUpdate;Threads=$process.Threads.Count;Handles=$process.HandleCount
        Gdi=[TilesTest]::GetGuiResources($process.Handle,0);User=[TilesTest]::GetGuiResources($process.Handle,1)
        GPUPercentSample=$gpuValue
    } | Format-List
    $messages=Get-Content -LiteralPath $env:DESKTOPTILES_LOG
    if (!($messages[-1] -match 'count=10 live=true') -or !($messages -match 'count=11 live=true') -or ($messages -match 'Direct2D|RegisterDragDrop')){throw "Unexpected app diagnostics"}
} finally {
    if ($controller -ne 0){ [void][TilesTest]::PostMessageW($controller,0x10,0,0) }
    if ($process -and !$process.WaitForExit(5000)){ $process.Kill();Write-Warning "Forced test process shutdown" }
    if(Test-Path -LiteralPath $env:DESKTOPTILES_LOG){ Get-Content -LiteralPath $env:DESKTOPTILES_LOG }
    $env:DESKTOPTILES_LOG=$previousLog
    [void][TilesTest]::SetThreadDpiAwarenessContext($previousDpi)
}

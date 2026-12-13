Add-Type -Path (Join-Path $PSScriptRoot 'Probe.cs')
Add-Type -Path (Join-Path $PSScriptRoot 'Render.cs')
Add-Type -AssemblyName System.Drawing
$frames=[ordered]@{}
$checks=[Collections.Generic.List[string]]::new()
$h=[IntPtr]::Zero
$proc=$null
function Assert-Probe([bool]$ok,[string]$test){
    if(!$ok){throw $test}
    $checks.Add($test)
}
function Send-Probe([uint32]$msg,[int]$wp=0,[int]$lp=0){
    if($proc.HasExited -or [Probe]::Pid($h) -ne $proc.Id){throw "Own HWND lost, exit $($proc.ExitCode)"}
    $r=[IntPtr]::Zero
    if(![Probe]::SendMessageTimeoutW($h,$msg,$wp,$lp,2,2500,[ref]$r).ToInt64()){throw "Timeout $msg"}
    $r.ToInt64()
}

function Get-Counters{
    $keys='Frames','Status','Items','First','End','Selection','Requested','Decoded','Cache','Scans','Opened','Sort','Dpi','MaxRow','VisibleFolders','Requests','Draws','Live','Batches','Overflows','Records','Patches','FirstSize','FirstModified','WatcherWakeups','List','Locked','Collapsed','Cards','TitleChars'
    $result=[ordered]@{}
    for($n=0;$n -lt $keys.Count;$n++){$result[$keys[$n]]=Send-Probe 0x800A $n}
    return $result
}
function Wait-Value([int]$key,[long]$expected){
    for($i=0;$i -lt 200;$i++){
        if((Send-Probe 0x800A $key) -eq $expected){return}
        Start-Sleep -Milliseconds 25
    }
    throw "Wait for $key = $expected failed $((Get-Counters)|ConvertTo-Json -Compress)"
}
function Send-Mouse([uint32]$msg,[double]$x,[double]$y,[int]$buttons=0){
    $xy=([int]($y*$scale) -shl 16) -bor [int]($x*$scale)
    [void](Send-Probe $msg $buttons $xy)
}
function Click-Card([double]$x,[double]$y){
    Send-Mouse 513 $x $y 1
    Send-Mouse 514 $x $y
}
function Get-Resources{
    $proc.Refresh()
    [ordered]@{Gdi=[Probe]::GetGuiResources($proc.Handle,0);User=[Probe]::GetGuiResources($proc.Handle,1)
        Handles=$proc.HandleCount;Threads=$proc.Threads.Count;WorkingSet=$proc.WorkingSet64
        PrivateBytes=$proc.PrivateMemorySize64;CpuMs=$proc.TotalProcessorTime.TotalMilliseconds}
}
function Get-Bounds {
    $r=[int[]]::new(4)
    if(![Probe]::GetWindowRect($h,$r)){throw 'No window bounds'}
    return $r
}
function Save-Frame([string]$name){
    $r=Get-Bounds
    $width=$r[2]-$r[0]
    $height=$r[3]-$r[1]
    if((Send-Probe 0x800D) -ne $width*$height*4){throw "Frame size mismatch for $name"}
    $frames[$name]=[ordered]@{Width=$width;Height=$height}
}
function Export-Frames {
    $stream=[IO.File]::OpenRead((Join-Path $out "$case.bgra"))
    try{
        foreach($name in $frames.Keys){
            $f=$frames[$name]
            $width=$f.Width
            $height=$f.Height
            $bytes=[byte[]]::new(($width*$height*4))
            if($stream.Read($bytes,0,$bytes.Length) -ne $bytes.Length){throw 'Incomplete frame'}
            $pin=[Runtime.InteropServices.GCHandle]::Alloc($bytes,[Runtime.InteropServices.GCHandleType]::Pinned)
            try{
                $bmp=[Drawing.Bitmap]::new($width,$height,($width*4),[Drawing.Imaging.PixelFormat]::Format32bppPArgb,$pin.AddrOfPinnedObject())
                try{$bmp.Save((Join-Path $out "$name.png"),[Drawing.Imaging.ImageFormat]::Png)}
                finally{$bmp.Dispose()}
            }finally{$pin.Free()}
            $f.CornerAlpha=[int]$bytes[3]
            $f.InsideAlpha=[int]$bytes[(($width*10+40)*4+3)]
            if($f.CornerAlpha -ne 0 -or $f.InsideAlpha -ne 240){throw "Unexpected alpha on $name"}
        }
        if($stream.Position -ne $stream.Length){throw 'Unexpected bytes after final frame'}
    }finally{$stream.Dispose()}
}

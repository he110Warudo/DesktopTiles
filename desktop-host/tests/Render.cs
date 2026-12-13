// Native test driver. Copy only the probe's client pixels, never the desktop.
using System;
using System.Runtime.InteropServices;

public static class RenderProbe {
    [DllImport("user32.dll")] public static extern bool ShowWindowAsync(IntPtr h, int command);
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
}

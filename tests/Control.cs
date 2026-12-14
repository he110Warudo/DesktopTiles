// Control window for the taskbar and switcher test only. There is no taskbar
// assertion unless the lists also expose this independent ordinary window.
using System;
using System.Runtime.InteropServices;
using System.Threading;
public class ControlWindow : IDisposable {
    [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern IntPtr CreateWindowExW(uint ex,string cls,string caption,uint style,int x,int y,int w,int h,IntPtr parent,IntPtr menu,IntPtr instance,IntPtr param);
    [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h,IntPtr after,int x,int y,int w,int height,uint flags);
    [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr h,uint msg,IntPtr wp,IntPtr lp);
    [DllImport("user32.dll")] static extern int GetMessageW(IntPtr buffer,IntPtr h,uint min,uint max);
    [DllImport("user32.dll")] static extern IntPtr DispatchMessageW(IntPtr msg);
    [DllImport("user32.dll")] static extern bool DestroyWindow(IntPtr h);
    [DllImport("user32.dll")] static extern bool IsWindow(IntPtr h);
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern bool IsZoomed(IntPtr h);
    [DllImport("user32.dll")] static extern int GetWindowLongW(IntPtr h,int index);
    public const string Title="PhaseZeroNormalWindow";
    readonly Thread pump;
    readonly ManualResetEvent ready=new ManualResetEvent(false);
    public IntPtr Handle {get;private set;}
    public bool Maximized {get {return IsZoomed(Handle);}}
    readonly bool maximize;
    public ControlWindow(bool maximize) {
        this.maximize=maximize;
        pump=new Thread(Run);
        pump.IsBackground=true;
        pump.Start();
        if(!ready.WaitOne(4000) || Handle==IntPtr.Zero)throw new Exception("Control window not ready");
    }
    void Run(){
        IntPtr zero=IntPtr.Zero;
        var h=CreateWindowExW(0x40000,"STATIC",Title,0xcf0000u | (maximize?0x1000000u:0u),60,60,350,120,zero,zero,zero,zero);
        var buffer=Marshal.AllocHGlobal(64);
        try{
            var front=GetForegroundWindow();
            if(front!=zero && (GetWindowLongW(front,-20)&8)==0 &&
                h!=zero && SetWindowPos(h,front,0,0,0,0,0x53))Handle=h;
            ready.Set();
            while(h!=zero && IsWindow(h) && GetMessageW(buffer,zero,0,0)>0)DispatchMessageW(buffer);
        }finally{
            if(h!=zero && IsWindow(h))DestroyWindow(h);
            Marshal.FreeHGlobal(buffer);
        }
    }
    public void Dispose(){
        if(IsWindow(Handle))PostMessageW(Handle,16,IntPtr.Zero,IntPtr.Zero);
        pump.Join(2000);
        ready.Dispose();
    }
}

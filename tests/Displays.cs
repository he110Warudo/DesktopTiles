// Native measurements for the interactive compatibility test only.
using System;
using System.Runtime.InteropServices;
using System.Collections.Generic;
public static class Displays {
    [StructLayout(LayoutKind.Sequential)]
    public struct Rect {public int X,Y,R,B;}
    [StructLayout(LayoutKind.Sequential,CharSet=CharSet.Unicode)]
    struct Info {
        public int Size;
        public Rect Bounds, Work;
        public int Flags;
        [MarshalAs(UnmanagedType.ByValTStr,SizeConst=32)] public string Device;
    }
    public class Screen {public string Device;public Rect Bounds,Work;public uint Dpi;public bool Primary;}
    delegate bool Callback(IntPtr monitor,IntPtr dc,IntPtr rect,IntPtr data);
    [DllImport("user32.dll")] static extern bool EnumDisplayMonitors(IntPtr dc, IntPtr clip, Callback cb,IntPtr data);
    [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern bool GetMonitorInfoW(IntPtr m,ref Info info);
    [DllImport("shcore.dll")] static extern int GetDpiForMonitor(IntPtr m,int type,out uint x,out uint y);
    [DllImport("user32.dll")] static extern IntPtr GetWindowDpiAwarenessContext(IntPtr h);
    [DllImport("user32.dll")] static extern bool AreDpiAwarenessContextsEqual(IntPtr a,IntPtr b);
    public static bool V2(IntPtr h){return AreDpiAwarenessContextsEqual(GetWindowDpiAwarenessContext(h),new IntPtr(-4));}
    public static Screen[] Get(){
        var list=new List<Screen>();
        EnumDisplayMonitors(IntPtr.Zero,IntPtr.Zero,delegate(IntPtr m,IntPtr dc,IntPtr r,IntPtr d){
            var info=new Info{Size=Marshal.SizeOf(typeof(Info))};
            uint x,y;
            if(GetMonitorInfoW(m,ref info)&&GetDpiForMonitor(m,0,out x,out y)==0)
                list.Add(new Screen{Device=info.Device,Bounds=info.Bounds,Work=info.Work,Dpi=x,Primary=(info.Flags&1)!=0});
            return true;
        },IntPtr.Zero);
        return list.ToArray();
    }
    [DllImport("user32.dll",CharSet=CharSet.Unicode)]
    static extern IntPtr CreateWindowExW(uint ext,string cls,string title,uint flags,int x,int y,int w,int h,IntPtr parent,IntPtr menu,IntPtr instance,IntPtr param);
    [DllImport("user32.dll")] public static extern bool DestroyWindow(IntPtr h);
    public static IntPtr Fullscreen(Rect b){
        return CreateWindowExW(0x08000080,"STATIC","DesktopTiles Test",0x90000004,b.X,b.Y,b.R-b.X,b.B-b.Y,IntPtr.Zero,IntPtr.Zero,IntPtr.Zero,IntPtr.Zero);
    }
    [ComImport,Guid("aa509086-5ca9-4c25-8f95-589d3c07b48a")] class DesktopManager{}
    [ComImport,Guid("a5cd92ff-29be-454c-8d04-d82879fb3f1b"),InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IVirtualDesktopManager {
        [PreserveSig] int IsWindowOnCurrentVirtualDesktop(IntPtr h,out int here);
        [PreserveSig] int GetWindowDesktopId(IntPtr h,out Guid id);
        [PreserveSig] int MoveWindowToDesktop(IntPtr h,ref Guid id);
    }
    public static Guid DesktopId(IntPtr h){
        var manager=(IVirtualDesktopManager)new DesktopManager();
        try{
            Guid id;
            return manager.GetWindowDesktopId(h,out id)<0 ? Guid.Empty : id;
        }finally{Marshal.ReleaseComObject(manager);}
    }
    public static IntPtr Marker(){
        return CreateWindowExW(0x08040000,"STATIC","DesktopTiles test marker",0x90000004,0,0,2,2,IntPtr.Zero,IntPtr.Zero,IntPtr.Zero,IntPtr.Zero);
    }
    delegate bool Visit(IntPtr h, IntPtr arg);
    [DllImport("user32.dll")] static extern bool EnumWindows(Visit action, IntPtr arg);
    public static IntPtr[] Windows(){
        var list=new List<IntPtr>();
        if(!EnumWindows(delegate(IntPtr h, IntPtr arg){list.Add(h); return true;},IntPtr.Zero))
            throw new Exception("Cannot enumerate windows");
        return list.ToArray();
    }
    public static int Current(IntPtr h){
        var manager=(IVirtualDesktopManager)new DesktopManager();
        try{
            int here;
            int hr=manager.IsWindowOnCurrentVirtualDesktop(h,out here);
            return hr<0?hr:here;
        }finally{Marshal.ReleaseComObject(manager);}
    }
}

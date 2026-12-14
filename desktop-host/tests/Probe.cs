// Windows x64 measurements used only by verify.ps1. Do not ship with the EXE.
using System;
using System.Runtime.InteropServices;
using System.Text;

public static class Probe {
    public const string ClassName="DesktopTiles.Phase0";
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowExW(IntPtr parent,IntPtr after,string cls,string title);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h,out uint pid);
    [DllImport("user32.dll")] public static extern IntPtr GetShellWindow();
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
    [DllImport("user32.dll")] public static extern IntPtr GetWindow(IntPtr h,uint command);
    [DllImport("user32.dll")] public static extern IntPtr GetAncestor(IntPtr h,uint command);
    [DllImport("user32.dll")] public static extern int GetWindowLongW(IntPtr h,int index);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h,[Out]int[] r);
    [DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(long xy);
    [DllImport("user32.dll")] public static extern IntPtr WindowFromPhysicalPoint(long xy);
    [DllImport("user32.dll")] static extern IntPtr GetDC(IntPtr h);
    [DllImport("user32.dll")] static extern int ReleaseDC(IntPtr h, IntPtr dc);
    [DllImport("gdi32.dll")] static extern uint GetPixel(IntPtr dc,int x,int y);
    public static bool IsCardBackground(int x,int y) {
        var dc=GetDC(IntPtr.Zero);
        try { return GetPixel(dc,x,y)==0xfcf9f5; }
        finally { ReleaseDC(IntPtr.Zero,dc); }
    }
    public static bool PhysicalCard(IntPtr h,int x,int y) {
        return WindowFromPhysicalPoint((long)(uint)x | ((long)y<<32))==h;
    }
    [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr ctx);
    [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetClassNameW(IntPtr h,StringBuilder text,int length);
    [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern uint RegisterWindowMessageW(string name);
    [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h,uint m,IntPtr wp,IntPtr lp);
    [DllImport("user32.dll")] public static extern IntPtr SendMessageTimeoutW(IntPtr h,uint m,IntPtr wp,IntPtr lp,uint flags,uint ms,out IntPtr result);
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after,int x,int y,int width,int height,uint flags);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h,IntPtr dc,uint flags);
    [DllImport("user32.dll")] public static extern int GetGuiResources(IntPtr process,int kind);
    [DllImport("user32.dll")] static extern short GetAsyncKeyState(int key);
    [DllImport("user32.dll")] static extern uint SendInput(uint count,KeyInput[] inputs,int cb);
    [DllImport("user32.dll")] static extern uint SendInput(uint count,MouseInput[] inputs,int cb);
    [DllImport("user32.dll")] static extern bool GetCursorPos(out long xy);
    [DllImport("user32.dll")] static extern bool SetCursorPos(int x,int y);
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr h,int attr,out int value,int size);
    [DllImport("kernel32.dll")] static extern bool K32GetProcessMemoryInfo(IntPtr process,ref Memory memory,uint size);
    [StructLayout(LayoutKind.Sequential)]
    public struct Memory {
        public uint Size, Faults;
        public UIntPtr PeakWS, CurrentWS, PeakPaged, CurrentPaged, PeakNonpaged, CurrentNonpaged, PagefileUsage, PeakPagefileUsage, PrivateUsage;
    }
    public static ulong Commit(IntPtr process) {
        var m=new Memory();
        m.Size=(uint)Marshal.SizeOf(m);
        if(!K32GetProcessMemoryInfo(process,ref m,m.Size)) throw new Exception("Memory counter unavailable");
        return m.PrivateUsage.ToUInt64();
    }
    public static uint Pid(IntPtr h) {
        uint id;
        GetWindowThreadProcessId(h,out id);
        return id;
    }
    public static string ClassOf(IntPtr h) {
        var name = new StringBuilder(128);
        GetClassNameW(h,name,128);
        return name.ToString();
    }
    public static IntPtr Card(uint pid) {
        IntPtr h=IntPtr.Zero;
        for(int i=0;i<128;i++){
            h=FindWindowExW(IntPtr.Zero,h,ClassName,null);
            if(h==IntPtr.Zero || Pid(h)==pid) return h;
        }
        return IntPtr.Zero;
    }
    public static bool Above(IntPtr a,IntPtr b) {
        for(int i=0;i<4096 && a!=IntPtr.Zero;i++){
            a=GetWindow(a,2);
            if(a==b) return true;
        }
        return false;
    }
    public static IntPtr ViewHost() {
        var shell=GetShellWindow();
        foreach(var cls in new[]{"Progman","WorkerW"}){
            var h=IntPtr.Zero;
            for(int i=0;i<128;i++){
                h=FindWindowExW(IntPtr.Zero,h,cls,null);
                if(h==IntPtr.Zero)break;
                if(Pid(shell)==Pid(h) && IsWindowVisible(h) &&
                    FindWindowExW(h,IntPtr.Zero,"SHELLDLL_DefView",null)!=IntPtr.Zero)return h;
            }
        }
        return shell;
    }
    public static int Cloaked(IntPtr h){
        int value;
        return DwmGetWindowAttribute(h,14,out value,4)==0 ? value:-1;
    }
    public static IntPtr RootAt(int x,int y){
        return GetAncestor(WindowFromPoint((long)(uint)x | ((long)y<<32)),2);
    }
    public static bool IsDesktop(IntPtr h){
        var c=ClassOf(h);
        return (c=="Progman" || c=="WorkerW") && Pid(h)==Pid(GetShellWindow());
    }
    public static int HitTest(IntPtr h,int x,int y){
        IntPtr result;
        if(SendMessageTimeoutW(h,0x84,IntPtr.Zero,(IntPtr)((x&65535)|(y<<16)),2,2000,out result)==IntPtr.Zero)
            throw new Exception("WM_NCHITTEST timed out");
        return (int)result;
    }
    [StructLayout(LayoutKind.Explicit,Size=40)]
    struct KeyInput {
        [FieldOffset(0)] public uint kind;
        [FieldOffset(8)] public ushort vk;
        [FieldOffset(12)] public uint flags;
        public KeyInput(ushort key,bool up){kind=1;vk=key;flags=up?2u:0u;}
    }
    public static bool Neutral(){
        foreach(int k in new[]{1,2,16,17,18,0x5b,0x5c,0x44})
            if(GetAsyncKeyState(k)<0)return false;
        return true;
    }
    // Only the explicit, guarded virtual-desktop harness calls this.
    public static void DesktopChord(ushort key){
        if(key!=0x44 && key!=0x73 && key!=0x25) throw new ArgumentOutOfRangeException("key");
        if(!Neutral() || GetAsyncKeyState(key)<0 || IntPtr.Size!=8) throw new Exception("Input in use or not x64");
        var keys=new[]{new KeyInput(0x5b,false),new KeyInput(17,false),new KeyInput(key,false),
            new KeyInput(key,true),new KeyInput(17,true),new KeyInput(0x5b,true)};
        var n=SendInput(6,keys,40);
        if(n!=6){
            if(n>0) SendInput(3,new[]{keys[3],keys[4],keys[5]},40);
            throw new Exception("Desktop chord was not delivered completely");
        }
    }
    public static void WinD(){
        if(!Neutral() || IntPtr.Size!=8)throw new Exception("Input in use or not x64");
        var keys=new[]{new KeyInput(0x5b,false),new KeyInput(0x44,false),new KeyInput(0x44,true),new KeyInput(0x5b,true)};
        var n=SendInput(4,keys,40);
        if(n!=4){
            if(n>0)SendInput(2,new[]{keys[2],keys[3]},40);
            throw new Exception("Win+D was not completely delivered");
        }
    }
    [StructLayout(LayoutKind.Explicit,Size=40)]
    struct MouseInput {
        [FieldOffset(0)] public uint kind;
        [FieldOffset(20)] public uint flags;
        public MouseInput(uint f){kind=0;flags=f;}
    }
    public static bool DragCard(IntPtr card,int x,int y){return DragTo(card,x,y,IntPtr.Zero,x+62,y+26);}
    public static bool DragTo(IntPtr card,int x,int y,IntPtr target,int tx,int ty){
        long original;
        if(!Neutral() || !IsDesktop(GetForegroundWindow()) || !PhysicalCard(card,x,y) ||
            !GetCursorPos(out original))return false;
        if(!SetCursorPos(x,y))return false;
        bool down=false;
        try{
            System.Threading.Thread.Sleep(80);
            long pt;
            if(!Neutral() || !GetCursorPos(out pt) || (int)pt!=x || (int)(pt>>32)!=y ||
                !PhysicalCard(card,x,y) || !IsDesktop(GetForegroundWindow()))return false;
            down=SendInput(1,new[]{new MouseInput(2)},40)==1;
            if(!down)return false;
            System.Threading.Thread.Sleep(100);
            if(target!=IntPtr.Zero){
                if(Pid(card)!=Pid(target)||!PhysicalCard(target,tx,ty))return false;
                if(!SetCursorPos(x+14,y+8))return false;
                System.Threading.Thread.Sleep(250);
                if(!PhysicalCard(target,tx,ty))return false;
            }
            if(!SetCursorPos(tx,ty))return false;
            System.Threading.Thread.Sleep(150);
            return true;
        }finally{
            if(down)SendInput(1,new[]{new MouseInput(4)},40);
            System.Threading.Thread.Sleep(50);
            long last;
            if(GetCursorPos(out last) && (((int)last==x && (int)(last>>32)==y)||
                ((int)last==tx && (int)(last>>32)==ty)))
                SetCursorPos((int)original,(int)(original>>32));
        }
    }
    public static void ShowSwitcher(){
        if(!Neutral() || GetAsyncKeyState(9)<0 || IntPtr.Size!=8)throw new Exception("Input in use or not x64");
        var keys=new[]{new KeyInput(17,false),new KeyInput(18,false),new KeyInput(9,false),
            new KeyInput(9,true),new KeyInput(18,true),new KeyInput(17,true)};
        uint n=SendInput(6,keys,40);
        if(n!=6){
            if(n>0)SendInput(3,new[]{keys[3],keys[4],keys[5]},40);
            throw new Exception("Task switcher chord was not fully delivered");
        }
    }
    public static void CloseSwitcher(IntPtr shell){
        if(GetForegroundWindow()!=shell || !Neutral())return;
        if(SendInput(2,new[]{new KeyInput(27,false),new KeyInput(27,true)},40)!=2)
            throw new Exception("Could not dismiss task switcher");
    }
}

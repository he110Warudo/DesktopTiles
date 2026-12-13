// Isolated test of IFileOpenDialog. Address only the new process's owned modal
// window. No global key events, mouse movement or desktop-wide UI Automation.
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class Picker {
    [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr h,int ctrl);
    delegate bool Visit(IntPtr child, IntPtr state);
    [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr h,Visit visit,IntPtr state);
    [DllImport("user32.dll")] static extern int GetDlgCtrlID(IntPtr h);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] static extern IntPtr GetParent(IntPtr h);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h,out uint pid);
    [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetClassNameW(IntPtr h,StringBuilder text,int length);
    [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern IntPtr SendMessageTimeoutW(IntPtr h,uint m,IntPtr w,string text,uint flags,uint timeout,out IntPtr result);
    public static bool SetTitle(IntPtr dialog,uint expected,string name){
        uint pid;
        var edit=GetDlgItem(dialog,100);
        GetWindowThreadProcessId(edit,out pid);
        IntPtr result;
        return pid==expected && SendMessageTimeoutW(edit,12,IntPtr.Zero,name,2,2000,out result)!=IntPtr.Zero && result!=IntPtr.Zero;
    }
    public static bool SetFolder(IntPtr dialog,uint expected,string folder){
        IntPtr edit=IntPtr.Zero;
        uint pid;
        GetWindowThreadProcessId(dialog,out pid);
        if(pid!=expected || !IsWindowVisible(dialog))return false;
        EnumChildWindows(dialog,delegate(IntPtr child,IntPtr unused){
            var cls=new StringBuilder(80);
            GetClassNameW(child,cls,cls.Capacity);
            if(cls.ToString()!="Edit"||!IsWindowVisible(child))return true;
            for(var h=child;h!=IntPtr.Zero && h!=dialog;h=GetParent(h)){
                var id=GetDlgCtrlID(h);
                if(id==1148||id==1152){edit=child; return false;}
            }
            return true;
        },IntPtr.Zero);
        if(edit==IntPtr.Zero)return false;
        GetWindowThreadProcessId(edit,out pid);
        IntPtr result;
        return pid==expected && SendMessageTimeoutW(edit,12,IntPtr.Zero,folder,2,2000,out result)!=IntPtr.Zero && result!=IntPtr.Zero;
    }
}

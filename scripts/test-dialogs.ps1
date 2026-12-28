# Run the real modal pickers on a private desktop. Never switch desktops or
# inject keyboard input into another application.
$ErrorActionPreference='Stop'
$root=Split-Path $PSScriptRoot
$exe=(Resolve-Path "$root/target/debug/texeed-gpui.exe").Path
$dir=Join-Path $root ('artifacts/checks/pickers/'+[guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory $dir|Out-Null
if(!('PickerTest' -as [type])){
Add-Type @"
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class PickerTest {
    [StructLayout(LayoutKind.Sequential, CharSet=CharSet.Unicode)] struct Startup {
        public int cb;
        public string reserved, desktop, title;
        public int x,y,w,h,cols,rows,fill,flags;
        public short show,size;
        public IntPtr data,input,output,error;
    }
    [StructLayout(LayoutKind.Sequential)] struct Info {public IntPtr process,thread;public int id,tid;}
    delegate bool Visitor(IntPtr hwnd, IntPtr param);
    [DllImport("user32", CharSet=CharSet.Unicode, SetLastError=true)] public static extern IntPtr CreateDesktop(string name, IntPtr device,IntPtr mode,int flags,uint access,IntPtr security);
    [DllImport("user32")] public static extern bool CloseDesktop(IntPtr d);
    [DllImport("user32")] static extern bool EnumDesktopWindows(IntPtr d, Visitor visitor, IntPtr param);
    [DllImport("user32")] static extern int GetWindowThreadProcessId(IntPtr w,out int pid);
    [DllImport("user32",CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr w,StringBuilder text,int n);
    [DllImport("user32")] public static extern bool IsWindowEnabled(IntPtr w);
    [DllImport("user32")] public static extern uint GetDpiForWindow(IntPtr w);
    [DllImport("user32",CharSet=CharSet.Unicode)] public static extern bool PostMessage(IntPtr w,int msg,int wp,int lp);
    [DllImport("kernel32",CharSet=CharSet.Unicode,SetLastError=true)] static extern bool CreateProcess(string path,StringBuilder cmd,IntPtr ps, IntPtr ts,bool inherit,int flags,IntPtr env,string dir,ref Startup s,out Info info);
    [DllImport("kernel32")] static extern bool CloseHandle(IntPtr h);
    public static int Start(string desktop,string path,string dir){
        Startup s=new Startup();s.cb=Marshal.SizeOf(s);s.desktop=desktop;
        Info i;
        if(!CreateProcess(path,new StringBuilder("\""+path+"\""),IntPtr.Zero,IntPtr.Zero,false,0x08000000,IntPtr.Zero,dir,ref s,out i))throw new System.ComponentModel.Win32Exception();
        CloseHandle(i.process);CloseHandle(i.thread);return i.id;
    }
    public static IntPtr Find(IntPtr d,int app,string title){
        IntPtr found=IntPtr.Zero;
        EnumDesktopWindows(d,(w,unused)=>{
            int pid;GetWindowThreadProcessId(w,out pid);
            if(pid==app){
                var text=new StringBuilder(256);GetWindowText(w,text,256);
                if(text.ToString()==title){found=w;return false;}
            }
            return true;
        },IntPtr.Zero);
        return found;
    }
}
"@
}
$name='TeXeedTest'+[guid]::NewGuid().ToString('N')
$desk=[PickerTest]::CreateDesktop($name,0,0,0,0x10000000,0)
if(!$desk){throw "Cannot create private desktop"}
$old=$env:TEXEED_GPUI_HOME
$proc=$null
function Wait-PickerWindow([string]$Title){
    for($i=0;$i -lt 100;$i++){
        if($proc.HasExited){throw "Unexpected exit $($proc.ExitCode)"}
        $window=[PickerTest]::Find($desk,$proc.Id,$Title)
        if($window -ne 0){return $window}
        Start-Sleep -Milliseconds 100
    }
    throw "Missing window $Title"
}
try{
    $env:TEXEED_GPUI_HOME=$dir
    $proc=[Diagnostics.Process]::GetProcessById([PickerTest]::Start($name,$exe,$dir))
    [void]$proc.Handle
    $main=Wait-PickerWindow 'TeXeed'
    Start-Sleep -Seconds 2
    $scale=[PickerTest]::GetDpiForWindow($main)/96
    foreach($test in @(@('打开文档',93),@('新建文档',193))){
        $xy=[int]($test[1]*$scale)+([int](99*$scale) -shl 16)
        foreach($msg in 512,513,514){
            [void][PickerTest]::PostMessage($main,$msg,[int]($msg -eq 513),$xy)
        }
        $dialog=Wait-PickerWindow $test[0]
        Start-Sleep -Milliseconds 700
        if([PickerTest]::IsWindowEnabled($main)){throw 'Parent not modal'}
        [void][PickerTest]::PostMessage($dialog,16,0,0)
        for($n=0;$n -lt 60 -and ![PickerTest]::IsWindowEnabled($main);$n++){Start-Sleep -Milliseconds 100}
        if(![PickerTest]::IsWindowEnabled($main)){throw 'Parent stayed disabled after cancellation'}
        "Cancelled $($test[0]) and restored owner"
    }
    Start-Sleep -Milliseconds 500
    if(!$proc.HasExited){[void][PickerTest]::PostMessage($main,16,0,0)}
    if(!$proc.WaitForExit(5000) -or $proc.ExitCode -ne 0){throw "Owner failed to close, exited=$($proc.HasExited), code=$($proc.ExitCode)"}
}finally{
    $env:TEXEED_GPUI_HOME=$old
    if($proc -and !$proc.HasExited){$proc.Kill();$proc.WaitForExit()}
    [void][PickerTest]::CloseDesktop($desk)
}

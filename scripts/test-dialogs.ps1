# Run the real modal pickers on a private desktop. Never switch desktops or
# inject keyboard input into another application.
param([switch]$PlacementOnly,[switch]$ExportOnly,[switch]$CaretOnly)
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
    [DllImport("user32",CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr w,StringBuilder text,int n);
    [DllImport("user32")] static extern bool IsWindowVisible(IntPtr w);
    [StructLayout(LayoutKind.Sequential)] public struct Rect {public int left,top,right,bottom;}
    [StructLayout(LayoutKind.Sequential)] struct GUI {public uint size,flags;public IntPtr active,focus,capture,owner,move,caret;public Rect bounds;}
    [DllImport("user32")] static extern bool GetGUIThreadInfo(int thread,ref GUI info);
    [DllImport("user32")] static extern bool GetClientRect(IntPtr w,out Rect bounds);
    public static int CaretWidth(byte[] rgba,int width){
        int count=0,max=0;
        for(int i=0;i<rgba.Length;i+=4){
            if(i%(width*4)==0)count=0;
            if(rgba[i]==98 && rgba[i+1]==229 && rgba[i+2]==255)max=Math.Max(max,++count);
            else count=0;
        }
        return max;
    }
    public static int Width(IntPtr w){Rect bounds;GetClientRect(w,out bounds);return bounds.right;}
    [StructLayout(LayoutKind.Sequential)] struct XY {public int x,y;}
    [DllImport("user32")] static extern bool ClientToScreen(IntPtr w,ref XY pt);
    public static int ScreenPoint(IntPtr w,int point){
        var pt=new XY{x=point&65535,y=point>>16};
        if(!ClientToScreen(w,ref pt))throw new InvalidOperationException();
        return (pt.y<<16)|(pt.x&65535);
    }
    public static bool InSystemMenu(IntPtr w){
        var info=new GUI();info.size=(uint)Marshal.SizeOf(info);
        int p; int t=GetWindowThreadProcessId(w,out p);
        return GetGUIThreadInfo(t,ref info)&&info.owner==w&&(info.flags&8)!=0;
    }
    [DllImport("user32")] static extern bool GetWindowRect(IntPtr w,out Rect bounds);
    [DllImport("user32")] public static extern bool IsZoomed(IntPtr w);
    [DllImport("user32")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    public static int[] Geometry(IntPtr w){
        Rect b; if(!GetWindowRect(w,out b))throw new InvalidOperationException();
        return new[]{b.left,b.top,b.right-b.left,b.bottom-b.top};
    }
    public static int Start(string desktop,string path,string dir,string file=""){
        Startup s=new Startup();s.cb=Marshal.SizeOf(s);s.desktop=desktop;
        Info i;
        if(!CreateProcess(path,new StringBuilder("\""+path+"\""+(file.Length>0?" \""+file+"\"":"")),IntPtr.Zero,IntPtr.Zero,false,0x08000000,IntPtr.Zero,dir,ref s,out i))throw new System.ComponentModel.Win32Exception();
        CloseHandle(i.process);CloseHandle(i.thread);return i.id;
    }
    public static IntPtr Find(IntPtr d,int app,string title){
        IntPtr found=IntPtr.Zero;
        EnumDesktopWindows(d,(w,unused)=>{
            int pid;GetWindowThreadProcessId(w,out pid);
            if(pid==app){
                var text=new StringBuilder(256);
                if(title=="#32768"){
                    if(!IsWindowVisible(w))return true;
                    GetClassName(w,text,256);
                }else GetWindowText(w,text,256);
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
    if($CaretOnly){
        $private=$env:TEXEED_GPUI_PRIVATE_DESKTOP
        $capture=$env:TEXEED_GPUI_CAPTURE
        $env:TEXEED_GPUI_PRIVATE_DESKTOP='1'
        $env:TEXEED_GPUI_CAPTURE='d3d'
        $id=$env:TEXEED_GPUI_CAPTURE_ID
        $env:TEXEED_GPUI_CAPTURE_ID=[guid]::NewGuid().ToString()
        $event=[Threading.EventWaitHandle]::new($false,'AutoReset',"Local\TeXeed-GPUI-$env:TEXEED_GPUI_CAPTURE_ID")
        try{
            $project=Join-Path $dir 'cursor'
            New-Item -ItemType Directory $project|Out-Null
            $file=Join-Path $project 'entry.tex'
            [IO.File]::WriteAllText($file,'')
            '{"LivePreview":false}'|Set-Content "$dir/settings.json"
            $proc=[Diagnostics.Process]::GetProcessById([PickerTest]::Start($name,$exe,$dir,$file))
            [void]$proc.Handle
            $main=Wait-PickerWindow 'cursor — TeXeed'
            Start-Sleep -Milliseconds 2100
            $file="$dir/capture.rgba"
            $samples=foreach($i in 1..16){
                [void]$event.Set()
                for($t=0;$t -lt 200 -and !(Test-Path $file);$t++){Start-Sleep -Milliseconds 10}
                $width=[PickerTest]::CaretWidth([IO.File]::ReadAllBytes($file),[PickerTest]::Width($main))
                Remove-Item -LiteralPath $file
                $width
                Start-Sleep -Milliseconds 96
            }
            $expected=[Math]::Round(3*[PickerTest]::GetDpiForWindow($main)/96)
            "Caret widths $samples. Expected 0 and $expected."
            if(0 -notin $samples -or $expected -notin $samples -or ($samples|Where-Object {$_ -ne 0 -and $_ -ne $expected})){throw 'Unexpected cursor width or blink'}
            [void][PickerTest]::PostMessage($main,16,0,0)
            if(!$proc.WaitForExit(5000) -or $proc.ExitCode -ne 0){throw 'Cursor test failed to close'}
            return
        }finally{
            $env:TEXEED_GPUI_CAPTURE_ID=$id
            $env:TEXEED_GPUI_PRIVATE_DESKTOP=$private
            $env:TEXEED_GPUI_CAPTURE=$capture
            $event.Dispose()
        }
    }
    if($ExportOnly){
        $project=Join-Path $dir 'export'
        New-Item -ItemType Directory $project | Out-Null
        $file=Join-Path $project 'paper.tex'
        $dest=Join-Path $project 'paper.pdf'
        $source='\documentclass{article}\begin{document}Version one\end{document}'
        Set-Content $file $source -Encoding utf8NoBOM
        $proc=[Diagnostics.Process]::GetProcessById([PickerTest]::Start($name,$exe,$dir,$file))
        [void]$proc.Handle
        $main=Wait-PickerWindow 'export — TeXeed'
        $scale=[PickerTest]::GetDpiForWindow($main)/96
        function Send-PickerKey([int]$vk){
            [void][PickerTest]::PostMessage($main,256,$vk,1)
            [void][PickerTest]::PostMessage($main,257,$vk,-1073741823)
            Start-Sleep -Milliseconds 310
        }
        function Wait-Build([string]$previous){
            for($n=0;$n -lt 140;$n++){
                Start-Sleep -Milliseconds 200
                $item=Get-ChildItem $project -Recurse -Force -Filter 'preview.pdf'|Select-Object -First 1
                if(!$item){continue}
                $value=(Get-FileHash -LiteralPath $item.FullName -Algorithm SHA256).Hash
                if($value -ne $previous){Start-Sleep -Milliseconds 900;return $value}
            }
            throw "No completed build in $project"
        }
        $hash=Wait-Build ''
        foreach($action in 'cancel','change','save'){
            $point=[int](64*$scale)+([int](20*$scale) -shl 16)
            foreach($msg in 512,513,514){
                [void][PickerTest]::PostMessage($main,$msg,[int]($msg -eq 513),$point)
            }
            Start-Sleep -Milliseconds 550
            # End is Exit, then Print and Export. Enter the only enabled PDF.
            foreach($vk in 35,38,38,39,36,13){Send-PickerKey $vk}
            $dialog=Wait-PickerWindow '导出 PDF · paper.tex'
            if([PickerTest]::IsWindowEnabled($main)){throw 'Export dialog is not modal'}
            if($action -eq 'change'){
                Set-Content $file $source.Replace('Version one','Version two') -Encoding utf8NoBOM
                $hash=Wait-Build $hash
            }
            if($action -eq 'cancel'){[void][PickerTest]::PostMessage($dialog,16,0,0)}
            else{[void][PickerTest]::PostMessage($dialog,273,1,0)}
            for($n=0;$n -lt 80 -and ![PickerTest]::IsWindowEnabled($main);$n++){Start-Sleep -Milliseconds 100}
            if(![PickerTest]::IsWindowEnabled($main)){throw "Export picker did not close on $action"}
            Start-Sleep -Milliseconds 900
            if($action -eq 'save'){
                if((Get-FileHash -LiteralPath $dest -Algorithm SHA256).Hash -ne $hash){throw 'Wrong PDF output'}
            }elseif(Test-Path $dest){throw "Unexpected export on $action"}
            "Verified export $action"
        }
        [void][PickerTest]::PostMessage($main,16,0,0)
        if(!$proc.WaitForExit(6000) -or $proc.ExitCode -ne 0){throw 'Failed to close export fixture'}
        return
    }
    if($PlacementOnly){
        $dpictx=[PickerTest]::SetThreadDpiAwarenessContext(-4)
        try{
            New-Item -ItemType Directory "$dir/placement" |Out-Null
            $file=Join-Path $dir 'placement/test.md'
            Set-Content $file '# 窗口位置'
            foreach($mode in 'seed','normal','maximized','fullscreen','return','restore','both','returnMax','restoreMax'){
                $wantMax=$mode -in 'maximized','both','returnMax','restoreMax'
                $wantFull=$mode -in 'fullscreen','both'
                if($mode -in 'normal','maximized','fullscreen','both'){
                    $layout=Get-ChildItem "$dir/layouts/*.json"|Select-Object -First 1
                    $data=Get-Content $layout.FullName -Raw |ConvertFrom-Json -AsHashtable
                    $data.window=@{normal=@(45,58,920,596);maximized=$wantMax;fullscreen=$wantFull}
                    $data|ConvertTo-Json -Depth 30|Set-Content $layout.FullName -Encoding utf8NoBOM
                }
                $proc=[Diagnostics.Process]::GetProcessById([PickerTest]::Start($name,$exe,$dir,$file))
                [void]$proc.Handle
                $main=Wait-PickerWindow 'placement — TeXeed'
                Start-Sleep -Milliseconds 1400
                $scale=[PickerTest]::GetDpiForWindow($main)/96
                $actual=@([PickerTest]::Geometry($main)|ForEach-Object {$_/$scale})
                $max=[PickerTest]::IsZoomed($main)
                "Placement $mode, zoomed=$max, DIP $actual"
                if($wantFull -or $mode -in 'return','returnMax'){
                    if($actual[2] -le 920 -or $actual[3] -le 596){throw 'Fullscreen not restored'}
                }
                if($mode -in 'return','returnMax'){
                    [void][PickerTest]::PostMessage($main,256,122,1)
                    [void][PickerTest]::PostMessage($main,257,122,-1073741823)
                    Start-Sleep -Milliseconds 1100
                    $actual=@([PickerTest]::Geometry($main)|ForEach-Object {$_/$scale})
                }
                if($mode -in 'normal','return','restore'){
                    foreach($j in 0..3){if([Math]::Abs($actual[$j]-@(45,58,920,596)[$j]) -gt 1){throw "Wrong $mode bounds $actual"}}
                }
                if($wantMax -and !$wantFull -and ![PickerTest]::IsZoomed($main)){throw 'Did not restore maximized state'}
                [void][PickerTest]::PostMessage($main,16,0,0)
                if(!$proc.WaitForExit(5000) -or $proc.ExitCode -ne 0){throw 'Placement fixture failed to exit'}
                if($mode -ne 'seed'){
                    $saved=(Get-Content $layout.FullName -Raw|ConvertFrom-Json).window
                    if(($saved.normal -join ',') -ne '45,58,920,596'){throw "Lost normal rectangle in $mode $($saved.normal)"}
                    if($saved.fullscreen -ne $wantFull -or $saved.maximized -ne $wantMax){throw "Wrong saved $mode placement $saved"}
                }
            }
        }finally{[void][PickerTest]::SetThreadDpiAwarenessContext($dpictx)}
        return
    }
    $proc=[Diagnostics.Process]::GetProcessById([PickerTest]::Start($name,$exe,$dir))
    [void]$proc.Handle
    $main=Wait-PickerWindow 'TeXeed'
    Start-Sleep -Seconds 2
    $scale=[PickerTest]::GetDpiForWindow($main)/96
    $width=[PickerTest]::Width($main)/$scale
    $center=if($width -lt 684){($width-56)/2}else{($width+324)/2}
    "Window width $width DIP at $scale, caption x $center"
    $point=[int]($center*$scale)+([int](20*$scale) -shl 16)
    foreach($path in 'control','client','caption'){
        if($path -eq 'caption'){
            $absolute=[PickerTest]::ScreenPoint($main,$point)
            foreach($msg in 0xa0,0xa4,0xa5){
                [void][PickerTest]::PostMessage($main,$msg,2,$absolute)
            }
        }else{
            $pos=if($path -eq 'control'){[int](60*$scale)+([int](20*$scale) -shl 16)}else{$point}
            foreach($msg in 512,516,517){
                [void][PickerTest]::PostMessage($main,$msg,[int]($msg -eq 516)*2,$pos)
            }
        }
        if($path -eq 'control'){
            Start-Sleep -Milliseconds 700
            if([PickerTest]::InSystemMenu($main) -or [PickerTest]::Find($desk,$proc.Id,'#32768') -ne 0){throw 'Menu button opened the system menu'}
            continue
        }
        for($n=0;$n -lt 40;$n++){
            if([PickerTest]::InSystemMenu($main) -or [PickerTest]::Find($desk,$proc.Id,'#32768') -ne 0){break}
            Start-Sleep -Milliseconds 100
        }
        if($n -eq 40){throw "No native menu at $center DIP"}
        [void][PickerTest]::PostMessage($main,31,0,0)
        Start-Sleep -Milliseconds 550
        if([PickerTest]::Find($desk,$proc.Id,'#32768') -ne 0){throw 'Native system menu remained visible'}
        "Opened and dismissed the Windows system menu via $path"
    }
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

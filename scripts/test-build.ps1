# Exercise the packaged GUI without changing the user's project list or sample edits.
param([switch]$LiveEdit)
$ErrorActionPreference='Stop'
$binary=& "$PSScriptRoot/build-windows.ps1" | Select-Object -Last 1
$before=$env:TEXEED_PACKAGED_EXE
$oldExample=$env:TEXEED_LIVE_EXAMPLE
try{
    $env:TEXEED_LIVE_EXAMPLE=if($LiveEdit){'1'}else{'0'}
    $env:TEXEED_PACKAGED_EXE=$binary
    & "$PSScriptRoot/test-desktop.ps1" {
        Add-Type -AssemblyName UIAutomationClient
        Add-Type -AssemblyName System.Drawing.Common
        Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class BuildWindow {
    public delegate bool Callback(IntPtr handle, IntPtr param);
    [DllImport("user32.dll")] static extern bool EnumWindows(Callback cb,IntPtr p);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h,out uint pid);
    [StructLayout(LayoutKind.Sequential)] public struct Rect {public int Left,Top,Right,Bottom;}
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h,out Rect r);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h,IntPtr dc,uint flags);
    [DllImport("user32.dll", EntryPoint="PostMessageW")] public static extern bool PostMessage(IntPtr h,uint msg,int w,int l);
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
    public static IntPtr Find(uint pid) {
        IntPtr hwnd=IntPtr.Zero;
        EnumWindows((h,l)=>{
            uint p; Rect r;
            GetWindowThreadProcessId(h,out p);
            if(p==pid && GetWindowRect(h,out r) && r.Right-r.Left>550 && r.Bottom-r.Top>300){
                hwnd=h; return false;
            }
            return true;
        },IntPtr.Zero);
        return hwnd;
    }
}
"@
        $env:TEXEED_GPUI_HOME="$pwd/artifacts/checks/package-"+[guid]::NewGuid().ToString('N')
        $env:TEXEED_GPUI_TEST_BACKGROUND=$null
        $dir=New-Item -ItemType Directory $env:TEXEED_GPUI_HOME
        "Startup results at $dir"
        Copy-Item -LiteralPath examples/sample -Destination "$dir/project" -Recurse
        foreach($file in 'welcome','notes.md','main.tex'){
            $start=[Diagnostics.ProcessStartInfo]::new($env:TEXEED_PACKAGED_EXE)
            $start.WorkingDirectory=Split-Path $env:TEXEED_PACKAGED_EXE
            $start.UseShellExecute=$false
            if($file -ne 'welcome'){$start.ArgumentList.Add("$dir/project/$file")}
            $proc=[Diagnostics.Process]::Start($start)
            $h=[IntPtr]::Zero
            try{
                $limit=[Diagnostics.Stopwatch]::StartNew()
                $ready=$false
                do{
                    Start-Sleep -Milliseconds 500
                    if($proc.HasExited){throw "Exited during startup $file"}
                    $h=[BuildWindow]::Find($proc.Id)
                    if(!$h){continue}
                    $w=[System.Windows.Automation.AutomationElement]::FromHandle($h)
                    $items=$w.FindAll([System.Windows.Automation.TreeScope]::Descendants,[System.Windows.Automation.Condition]::TrueCondition)
                    $names=@($items|ForEach-Object {$_.Current.Name})
                    $ready=switch($file){
                        'welcome' {$names -contains '关闭'}
                        'notes.md' {$names -contains 'Markdown 即时编辑'}
                        'main.tex' {
                            $proc.Refresh()
                            $names -contains '源码' -and $names -contains '当前页码' -and $proc.Modules.ModuleName -contains 'pdfium.dll'
                        }
                    }
                    if($ready){break}
                }while($limit.Elapsed.TotalSeconds -lt 40)
                if(!$ready){throw "Missing view for $file"}
                Start-Sleep -Seconds 2
                if($env:TEXEED_LIVE_EXAMPLE -eq '1' -and $file -eq 'main.tex'){
                    $pdf=(Get-ChildItem "$dir/project/.texeed/preview" -Recurse -Filter preview.pdf |Select-Object -First 1).FullName
                    if(!$pdf){throw 'Missing PDF before edit'}
                    $first=(Get-FileHash -LiteralPath $pdf).Hash
                    if(Get-Command pdftotext -ErrorAction SilentlyContinue){
                        $initial=(pdftotext -layout $pdf -) -join ' '
                        if($initial -notmatch '=\s*55\.') {throw 'Expected initial sum 55'}
                    }
                    $source=[IO.File]::ReadAllText("$dir/project/$file")
                    $expected=$source.Replace('\N}{10}','\N}{20}')
                    if($source -ceq $expected){throw 'Missing example value'}
                    function Send-ExampleKey([int]$code){
                        [void][BuildWindow]::PostMessage($h,256,$code,1)
                        [void][BuildWindow]::PostMessage($h,257,$code,-1073741823)
                    }
                    $scale=[BuildWindow]::GetDpiForWindow($h)/96
                    $xy=([int](401*$scale))+([int](130*$scale) -shl 16)
                    [void][BuildWindow]::PostMessage($h,512,0,$xy)
                    [void][BuildWindow]::PostMessage($h,513,1,$xy)
                    [void][BuildWindow]::PostMessage($h,514,0,$xy)
                    Start-Sleep -Milliseconds 300
                    foreach($i in 1..42){Send-ExampleKey 40}
                    Start-Sleep -Milliseconds 350
                    Send-ExampleKey 36
                    foreach($i in 1..7){Send-ExampleKey 38}
                    Send-ExampleKey 35
                    Send-ExampleKey 37
                    Send-ExampleKey 37
                    Start-Sleep -Milliseconds 160
                    Send-ExampleKey 8
                    [void][BuildWindow]::PostMessage($h,258,50,1)
                    $limit.Restart()
                    do{
                        Start-Sleep -Milliseconds 350
                        $actual=[IO.File]::ReadAllText("$dir/project/$file")
                        if($actual -ceq $expected -and (Get-FileHash -LiteralPath $pdf).Hash -ne $first){break}
                    }while($limit.Elapsed.TotalSeconds -lt 25)
                    Start-Sleep -Seconds 1
                    if($actual -cne $expected){throw "Unexpected source after edit at $dir"}
                    if((Get-FileHash -LiteralPath $pdf).Hash -eq $first){throw 'Stale PDF'}
                    if(Get-Command pdftotext -ErrorAction SilentlyContinue){
                        $answer=(pdftotext -layout $pdf -) -join ' '
                        if($answer -notmatch '=\s*210\.') {throw 'Updated PDF should contain the sum 210'}
                    }
                    "Verified live save and refresh in $pdf"
                }
                $r=[BuildWindow+Rect]::new()
                if(![BuildWindow]::GetWindowRect($h,[ref]$r)){throw 'Missing window'}
                $image=[Drawing.Bitmap]::new($r.Right-$r.Left,$r.Bottom-$r.Top)
                try {
                    $graphics=[Drawing.Graphics]::FromImage($image)
                    $dc=$graphics.GetHdc()
                    try{if(![BuildWindow]::PrintWindow($h,$dc,2)){throw 'Missing image'}}
                    finally{$graphics.ReleaseHdc($dc);$graphics.Dispose()}
                    $image.Save("$dir/$file.png",[Drawing.Imaging.ImageFormat]::Png)
                }finally{$image.Dispose()}
                "$file $($names -join ' ')"
                [void][BuildWindow]::PostMessage($h,16,0,0)
                if(!$proc.WaitForExit(8000) -or $proc.ExitCode -ne 0){throw "Close failed $file"}
            }finally{
                if(!$proc.HasExited){$proc.Kill();$proc.WaitForExit()}
                $proc.Dispose()
            }
        }
    }
    Write-Output $binary
}finally{
    $env:TEXEED_PACKAGED_EXE=$before
    $env:TEXEED_LIVE_EXAMPLE=$oldExample
}

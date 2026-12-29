param([ValidateSet('emphasis','menumap','spanselect','invert','unlock','replace','sharedinput','popupkeys','caret','tabbar','mixpaste','diagnostics','multi','outlinepdf','outline','exports','flow','gaps','prose','ink','manual','edges','fences','celltools','cells','fullscreen','alt','title','corners','legacy','budget','login','proof','cache','host','welcome','help','profiles','document','light','narrow','keyboard','editing','pages','print','markdown','instant','mdmath','media','links','pan','table','code','dock','draft','project','priority','command','reload','batch','index','history','reading','fold','sections','paste','rewrite','revise','marks','branch','notes','annotate','math','mention','attachments','models','stream','live','grade','queue','recovery','rail','source','native','sync','zoom','options','crop','follow','decision','ai','measure')] [string]$Scene='welcome',[int]$WaitMs=1600,[string]$Restore,[string]$Probe,[switch]$LightTheme,[switch]$CompareTypography)
$ErrorActionPreference='Stop'
$root=Split-Path $PSScriptRoot
$exe=Join-Path $root "target/debug/texeed-gpui.exe"
$fixture=Join-Path $root "artifacts/checks/$Scene"
if($Scene -eq 'unlock' -and $Probe -in 'uploads','upload-return'){
    $fixture+='-uploads'
    $exe=Join-Path $root 'target/debug/texeed-source-test.exe'
}
if($Scene -eq 'flow' -and $Probe -in 'exit','listquote','listblocks','listlayout'){
    $exe=Join-Path $root 'target/debug/texeed-source-test.exe'
    $fixture+="-$Probe"
}
if($Scene -eq 'menumap'){
    if($Probe -notin 'welcome','tex','md'){throw 'Unknown menu scenario'}
    $fixture+="-$Probe"
    $exe=Join-Path $root 'target/debug/texeed-source-test.exe'
}
if($Scene -eq 'marks' -and $Probe -eq 'emoji'){$exe=Join-Path $root 'target/debug/texeed-source-test.exe'}
if($Scene -eq 'caret' -and $Probe -in 'emoji','emoji-md'){
    $exe=Join-Path $root 'target/debug/texeed-source-test.exe'
    $fixture+="-$Probe"
}
if($Scene -eq 'login'){
    if($Probe -ne 'keys'){throw "Use the isolated login probe"}
    $exe=Join-Path $root 'target/debug/texeed-source-test.exe'
    if(!(Test-Path "$root/target/debug/texeed-source-test.login")){throw 'Missing browser suppression probe'}
    if((Get-FileHash $exe -Algorithm SHA256).Hash -ne (Get-Content "$root/target/debug/texeed-source-test.login" -First 1)){throw "Login test requires the matching browser suppression probe"}
}
if($Scene -eq 'host' -and $Probe -in 'undo','stop'){$exe=Join-Path $root 'target/debug/texeed-source-test.exe'}
if($Scene -in 'emphasis','spanselect','invert','replace','sharedinput','popupkeys','tabbar','mixpaste','multi','paste','zoom','crop','follow','table','code','command','reload','batch','links'){$exe=Join-Path $root 'target/debug/texeed-source-test.exe'}
if($Scene -in 'unlock','media','priority','marks','notes','alt','exports','flow','gaps','prose','ink','manual','edges','fences','cells' -and $Probe -eq 'keys'){$exe=Join-Path $root 'target/debug/texeed-source-test.exe'}
if($Scene -eq 'revise' -and $Probe -in 'keys','save-keys','rows','arrows','objects','empty','reopen-empty','open-first'){$exe=Join-Path $root 'target/debug/texeed-source-test.exe'}
if($Scene -eq 'mention' -and $Probe -eq 'keys'){$exe=Join-Path $root 'target/debug/texeed-source-test.exe'}
if($Scene -eq 'reading' -and $Probe -eq 'find'){$exe=Join-Path $root 'target/debug/texeed-source-test.exe'}
if($Scene -eq 'source'){
    if($Probe -notin 'tex','md'){throw 'Run test-source.ps1'}
    $fixture+="-$Probe"
    $exe=Join-Path $root 'target/debug/texeed-source-test.exe'
}
if($Scene -eq 'annotate' -and $Probe){$fixture+="-$Probe"}
$currencyNote=$Scene -eq 'annotate' -and $Probe -eq 'tex-currency'
if($currencyNote){$Probe='tex'}
if($Scene -eq 'follow' -and $Probe -in 'chapter','replaced'){$fixture+="-$Probe"}
if($LightTheme){$fixture+='-light'}
if($Scene -eq 'ai' -and $Probe -eq 'answers'){
    $fixture+='-answers'
    $exe=Join-Path $root 'target/debug/texeed-source-test.exe'
}
if($Scene -eq 'ai' -and $Probe -eq 'current'){
    $fixture+='-measure'
    $exe=Join-Path $root "target/debug/texeed-profile-current.exe"
}
if($Scene -eq 'reading' -and ($Probe -in 'measure','base','current' -or ($Restore -and $Restore.Contains('reading-measure')))){$fixture+='-measure'}
# The timing build also creates and imports the reading fixture. The normal
# debug executable may have been built without the Direct3D capture feature.
if($Scene -eq 'reading' -and $fixture.EndsWith('reading-measure') -and $Probe -in 'measure','import'){
    $exe=Join-Path $root 'target/debug/texeed-profile-current.exe'
}
if($Scene -in 'media','mdmath','ink' -and $Probe -in 'base','current'){$fixture+="-measure"}
if($Scene -in 'reading','mdmath','media','ink' -and $Probe -in 'base','current'){
    $exe=Join-Path $root "target/debug/texeed-profile-$Probe.exe"
}
if($Scene -eq 'unlock' -and $Probe -in 'base','current'){
    $fixture+='-measure'
    $exe=Join-Path $root "target/debug/texeed-profile-$Probe.exe"
}
if($Scene -eq 'measure'){
    if($Probe -notin 'base','current'){throw 'Choose a measurement binary'}
    $exe=Join-Path $root "target/debug/texeed-profile-$Probe.exe"
}
New-Item $fixture -ItemType Directory -Force | Out-Null
Add-Type -AssemblyName System.Drawing.Common
if (-not ('WindowCheck' -as [type])) {
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class WindowCheck{
    // Record only whether this fixture process ever owned a sampled foreground window.
    public sealed class Activation : IDisposable {
        private readonly System.Threading.Timer timer;
        private volatile bool seen;
        public bool Seen => seen;
        public Activation(uint fixture) {
            timer = new System.Threading.Timer(_ => {
                uint pid;
                if(GetWindowThreadProcessId(GetForegroundWindow(),out pid)!=0 && pid==fixture)
                    seen=true;
            },null,0,20);
        }
        public void Dispose() => timer.Dispose();
    }
    [StructLayout(LayoutKind.Sequential)] public struct Rect {public int Left,Top,Right,Bottom;}
    public static void ConvertPixels(byte[] pixels){
        for(int i=0;i<pixels.Length;i+=4){
            byte red=pixels[i];pixels[i]=pixels[i+2];pixels[i+2]=red;
        }
    }
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
    [DllImport("user32.dll")] public static extern bool IsWindowEnabled(IntPtr h);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h,out uint pid);
    [DllImport("user32.dll")] public static extern IntPtr GetWindow(IntPtr h,uint cmd);
    [DllImport("user32.dll")] public static extern bool ShowWindowAsync(IntPtr h,int command);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h,IntPtr dc,uint flags);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h,out Rect r);
    [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h,ref Rect r);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h,out Rect r);
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h,IntPtr after,int x,int y,int w,int height,uint flags);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll",EntryPoint="PostMessageW",ExactSpelling=true)] public static extern bool PostMessage(IntPtr h,int msg,int w,int l);
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
    [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
}
"@
}
# A desktop-wide minimize can leave PrintWindow returning a 314 x 50 title bar.
# Restore only the fixture process, behind other windows and without activation.
function Get-TestBounds {
    $rect=[WindowCheck+Rect]::new()
    for($attempt=0;$attempt -lt 12;$attempt++){
        if(![WindowCheck]::GetWindowRect($hwnd,[ref]$rect)){throw "Window unavailable"}
        if($script:freeBounds){return $rect}
        $expected=[int]($width*$scale)
        if(![WindowCheck]::IsIconic($hwnd) -and ($rect.Right-$rect.Left) -eq $expected -and ($rect.Bottom-$rect.Top) -eq [int](760*$scale)){
            return $rect
        }
        if([WindowCheck]::IsIconic($hwnd)){
            [void][WindowCheck]::ShowWindowAsync($hwnd,4)
            Start-Sleep -Milliseconds 220
        }
        [void][WindowCheck]::SetWindowPos($hwnd,1,0,0,$expected,[int](760*$scale),18)
        Start-Sleep -Milliseconds 320
    }
    throw "The test window did not reach the expected dimensions"
}
function Save-Frame([string]$Name){
    $rect=Get-TestBounds
    $bmp=[Drawing.Bitmap]::new($rect.Right-$rect.Left,$rect.Bottom-$rect.Top)
    if($env:TEXEED_GPUI_CAPTURE -eq 'd3d'){
        # A background desktop can present only every 250 ms. Quick pointer
        # and key sequences must remain quick, but sample after the redraw.
        if($script:lastInput){
            $remaining=310-$script:lastInput.ElapsedMilliseconds
            if($remaining -gt 0){Start-Sleep -Milliseconds $remaining}
        }
        $raw=Join-Path $state capture.rgba
        if(Test-Path $raw){Remove-Item -LiteralPath $raw}
        [void]$frameRequest.Set()
        for($tick=0;$tick -lt 100 -and !(Test-Path $raw);$tick++){Start-Sleep -Milliseconds 20}
        try{
            if(!(Test-Path $raw)){throw "No Direct3D capture for $Name. Build with --features window-capture."}
            $data=[IO.File]::ReadAllBytes($raw)
            $client=[WindowCheck+Rect]::new()
            $origin=[WindowCheck+Rect]::new()
            if(![WindowCheck]::GetClientRect($hwnd,[ref]$client) -or ![WindowCheck]::ClientToScreen($hwnd,[ref]$origin)){throw 'Client bounds unavailable'}
            if($data.Length -ne $client.Right*$client.Bottom*4){throw "Unexpected frame size $($data.Length) for $Name ($hwnd, client $($client.Right) x $($client.Bottom))"}
            [WindowCheck]::ConvertPixels($data)
            $bounds=[Drawing.Rectangle]::new(($origin.Left-$rect.Left),($origin.Top-$rect.Top),$client.Right,$client.Bottom)
            $pixels=$bmp.LockBits($bounds,'WriteOnly','Format32bppArgb')
            try{
                $pitch=$client.Right*4
                for($row=0;$row -lt $client.Bottom;$row++){
                    [Runtime.InteropServices.Marshal]::Copy($data,$row*$pitch,[IntPtr]::Add($pixels.Scan0,$row*$pixels.Stride),$pitch)
                }
            }finally{$bmp.UnlockBits($pixels)}
            $bmp.Save("$fixture/$Name.png",[Drawing.Imaging.ImageFormat]::Png)
            Remove-Item -LiteralPath $raw
        }finally{$bmp.Dispose()}
        return
    }
    $gfx=[Drawing.Graphics]::FromImage($bmp)
    $dc=$gfx.GetHdc()
    try{
        if(![WindowCheck]::PrintWindow($hwnd,$dc,2)){throw "PrintWindow failed"}
    }finally{$gfx.ReleaseHdc($dc);$gfx.Dispose()}
    try{$bmp.Save("$fixture/$Name.png",[Drawing.Imaging.ImageFormat]::Png)}finally{$bmp.Dispose()}
}
function Send-WindowClick([int]$X,[int]$Y){
    [void](Get-TestBounds)
    $xy=([int]($X*$scale))+([int]($Y*$scale) -shl 16)
    [void][WindowCheck]::PostMessage($hwnd,0x200,0,$xy)
    [void][WindowCheck]::PostMessage($hwnd,0x201,1,$xy)
    [void][WindowCheck]::PostMessage($hwnd,0x202,0,$xy)
    Start-Sleep -Milliseconds 320
}
function Send-Pointer([int]$Msg,[int]$Button,[int]$X,[int]$Y){
    $xy=([int]($X*$scale))+([int]($Y*$scale) -shl 16)
    [void][WindowCheck]::PostMessage($hwnd,$Msg,$Button,$xy)
    $script:lastInput=[Diagnostics.Stopwatch]::StartNew()
    if($Msg -eq 0x205 -and $env:TEXEED_GPUI_CAPTURE -eq 'd3d'){
        Start-Sleep -Milliseconds 310
    }else{Start-Sleep -Milliseconds 100}
}
function Send-Drag([int]$X,[int]$Y,[int]$ToX,[int]$ToY,[string]$Name,[switch]$Cancel){
    Send-Pointer 0x200 0 $X $Y
    Send-Pointer 0x201 1 $X $Y
    Send-Pointer 0x200 1 ($X+18) $Y
    Send-Pointer 0x200 1 $ToX $ToY
    Save-Frame "$Name-cue"
    if($Cancel){Send-WindowKey 27}
    Send-Pointer 0x202 0 $ToX $ToY
    Start-Sleep -Milliseconds 310
    Save-Frame $Name
}
function Send-WindowKey([int]$Key){
    [void](Get-TestBounds)
    [void][WindowCheck]::PostMessage($hwnd,0x100,$Key,1)
    [void][WindowCheck]::PostMessage($hwnd,0x101,$Key,-1073741823)
    $script:lastInput=[Diagnostics.Stopwatch]::StartNew()
    Start-Sleep -Milliseconds 200
}
$activation=$null
$foregroundBefore=[WindowCheck]::GetForegroundWindow()
$old=[WindowCheck]::SetThreadDpiAwarenessContext(-4)
$light=$LightTheme -or $Scene -eq 'light'
$config=@{ThemeId=if($light){'github-light-default'}else{'ristretto'};InvertPdfColors=!$light;RecentProjects=@()}
if($Scene -eq 'draft'){$config.DebounceMs=4000}
# Keep original full-page navigation and scaling scenarios. Crop tests exercise defaults separately.
if($Scene -in 'zoom','options','sync','pages','dock','measure','pan'){$config.AutoCropPdf=$false}
if(($Scene -eq 'revise' -and $Probe -eq 'currency') -or $currencyNote -or $Scene -eq 'recovery' -or ($Scene -eq 'source' -and $LightTheme)){$config.ReplaceCurrencySymbols=$true}
$startArgs=@{}
if($Scene -eq 'menumap'){
    Set-Content "$fixture/menu-test" $Probe
    $config.LivePreview=$false
    $config.WordWrap=$true
    if($Probe -ne 'welcome'){
        $project=Join-Path $fixture 'project'
        New-Item $project -ItemType Directory -Force|Out-Null
        $file=Join-Path $project "main.$Probe"
        if($Probe -eq 'md'){Set-Content $file '# 测试文稿'}else{Copy-Item "$root/windows/assets/new.tex" $file}
        $startArgs.ArgumentList='"'+$file+'"'
    }
}
if($Scene -in @('emphasis','spanselect','unlock','replace','sharedinput','popupkeys','caret','tabbar','mixpaste','diagnostics','multi','outlinepdf','outline','document','editing','pages','print','markdown','celltools','cells','flow','gaps','prose','ink','manual','edges','fences','instant','mdmath','media','links','pan','table','code','dock','draft','project','priority','command','reload','batch','index','history','reading','fold','sections','paste','rewrite','revise','marks','branch','notes','annotate','math','mention','attachments','models','stream','live','grade','queue','recovery','rail','source','native','sync','zoom','options','crop','follow','decision','ai','measure')){
    $project=Join-Path $fixture 'project'
    if($Scene -in 'project','priority'){
        $project=Join-Path $fixture $(if($Restore){[guid]::ParseExact((Get-Content "$fixture/path.txt"),'N').ToString('N')}else{[Guid]::NewGuid().ToString('N')})
        if($Scene -eq 'priority'){Set-Content "$fixture/path.txt" (Split-Path $project -Leaf)}
    }
    New-Item $project -ItemType Directory -Force | Out-Null
    if($Scene -eq 'mention'){
        New-Item -ItemType Directory -Force "$project/notes folder" | Out-Null
        Set-Content "$project/notes folder/lesson.txt" 'Path test'
        Set-Content "$project/lesson.md" '# File'
    }
    $file=Join-Path $project 'main.tex'
    Copy-Item "$root/windows/assets/new.tex" $file -Force
    if($Scene -eq 'priority'){
        $config.LivePreview=$false
        Set-Content "$project/note.md" '# Priority'
        $list="$project/.texeed/explorer.json"
        if($Probe -eq 'keys'){Set-Content "$fixture/drop-test" 'Drop';Set-Content "$fixture/outside.md" '# Outside'}
    }
    if($Scene -eq 'batch'){
        # The catalog includes hidden directories. Include the build cache
        # before the initial scan so that the first row cannot arrive late.
        New-Item "$project/.texeed" -ItemType Directory -Force|Out-Null
        $config.LivePreview=$false
        Set-Content "$project/part.tex" 'Chapter' -NoNewline
        Set-Content "$project/second.tex" 'Another' -NoNewline
        Set-Content "$project/note.md" 'Private' -NoNewline
        Set-Content $file @('\documentclass{article}','\begin{document}','\input{part}','\input{second}','\end{document}')
    }
    if($Scene -eq 'reload'){
        $config.LivePreview=$false
        Set-Content $file 'Original' -NoNewline
    }
    if($Scene -eq 'command'){
        $config.LivePreview=$false
        Set-Content "$fixture/command-test" 'keyboard'
        Set-Content $file @('\documentclass{article}','\begin{document}','  ','\input{child}','\bibliography{src}','\label{main:key}','% comment','\end{document}')
        Set-Content "$project/child.tex" '\label{other:key}'
        Set-Content "$project/src.bib" @('@book{foo,title={First book}}','@article{bar,title={Second}}')
    }
    if($Scene -eq 'diagnostics'){
        $config.LivePreview=$true
        $config.WordWrap=$false
        Set-Content $file @"
\documentclass{article}
\begin{document}
\input{child}
\end{document}
"@
        Set-Content "$project/child.tex" @"
First line

Next paragraph
\BrokenTeXeedCommand
"@
    }
    if($Scene -eq 'multi'){
        $config.LivePreview=$false
        $config.WordWrap=$true
        Set-Content "$fixture/multi-test" 'keys'
        if($Probe -eq 'edge'){
            [IO.File]::WriteAllText($file,("line`n"*80))
            Set-Content "$project/second.tex" 'second'
        }else{[IO.File]::WriteAllText($file,"abcdef`nx`n123456`n"+('abcde '*65)+"`n")}
    }
    if($Scene -eq 'outlinepdf'){
        $config.AutoCropPdf=$false
        $config.FollowMode=0
        Set-Content $file @('\documentclass{article}','\begin{document}','\section{First}','Page one.\newpage','\input{part}','\newpage','\section{Last}','Page three.','\end{document}') -Encoding utf8NoBOM
        Set-Content "$project/part.tex" @('\section{Middle}','Second page.') -Encoding utf8NoBOM
    }
    if($Scene -eq 'outline'){
        $config.LivePreview=$false
        Set-Content $file @"
\documentclass{article}
\begin{document}
\section{总结}
\subsection{核对安全承诺}
% TODO: 检查承诺
\subsection{盘点通信和计算成本 ～ 长标题请按住横向滚动阅读}
\todo{核对求和公式}
\subsubsection{长标题用于验证横向滚动后仍能完整查看每个字}
% FIXME: 核对细节
\section{公式边界}
\subsection{高公式 `$\frac{\frac{a}{b}}{\frac{c}{\frac{d}{e}}}`$}
\subsection{矩阵 `$\begin{pmatrix}a&b\\c&d\end{pmatrix}`$ 和根号 `$\sqrt{x^2+1}`$}
\subsection{圆括号 \(x_i^2\) 方括号 \[\frac{1}{2}\]}
\subsection{未知 `$\unknownCommand{x}`$}
\subsection{求和 `$\sum_{k=0}^{114}\frac{(-1)^{2k+1}}{(2k+1)!}`$}
\subsection{\textbf{粗体} \underline{下划线} \emph{italic}}
\end{document}
"@
    }
    if($Scene -eq 'index'){
        $config.LivePreview=$false
        Set-Content $file @"
\documentclass{article}
\begin{document}
\section{Introduction}
\subsection{Overview}
\pdfbookmark[0]{Overview}{top}
\input{child}
\pdfbookmark[0]{Conclusion}{end}
% FIXME: verify conclusion
\end{document}
"@
        Set-Content "$project/child.tex" @"
\section{Findings}
\subpdfbookmark{Analysis}{result}
\label{sec:matrix}
\todo{Check proof}
\subsection{Discussion}
"@
    }
    if($Scene -eq 'project'){
        New-Item "$project/section" -ItemType Directory | Out-Null
        Set-Content "$project/section/part.tex" 'Shared chapter'
        Set-Content "$project/section/solo.tex" 'Only in the first file'
        Set-Content "$project/todo.md" '# Notes'
        $original=(Get-Content $file -Raw).Replace('\end{document}','\input{section/part} \input{section/solo} \end{document}')
        Set-Content $file $original
        Set-Content "$project/other.tex" $original.Replace('A New Beginning','Second Document').Replace('\input{section/solo}','')
    }
    if($Scene -eq 'follow'){
        $chapter=$Probe -in 'chapter','replaced'
        $config.FollowMode=if($chapter){3}else{[int]$Probe}
        $config.AutoCropPdf=$false
        Set-Content "$fixture/follow-test" 'Keyboard navigation'
        $lines=@('\documentclass{article}','\usepackage[margin=24mm]{geometry}','\begin{document}')
        foreach($pg in 1..4){
            if($pg -gt 1){$lines+='\newpage'}
            foreach($n in 1..28){$lines+="Page $pg paragraph $n. Sample text for follow mode.\par"}
        }
        if($chapter){
            New-Item "$project/.texeed" -ItemType Directory -Force|Out-Null
            Set-Content "$project/part.tex" $lines[3..($lines.Count-1)] -Encoding utf8NoBOM
            $lines=$lines[0..2]+@('\input{part}')
        }
        $lines+='\end{document}'
        Set-Content $file $lines -Encoding utf8NoBOM
    }
    if($Scene -eq 'options' -and !$Restore){
        New-Item "$project/.texeed" -ItemType Directory -Force|Out-Null
        Set-Content "$project/.texeed/project.json" '{"Name":"","Future":[7,9]}'
    }
    if($Scene -eq 'sync'){
        if($Probe -eq 'keys'){$exe=Join-Path $root 'target/debug/texeed-source-test.exe'}
        $project=Join-Path $fixture '双向 定位'
        New-Item $project -ItemType Directory -Force|Out-Null
        $file=Join-Path $project 'main.tex'
        Set-Content $file @('\documentclass{article}','\begin{document}','Page one.\newpage','\input{part}','\newpage Page three.','\end{document}') -Encoding utf8NoBOM
        Set-Content "$project/part.tex" @('% child','Second page.') -Encoding utf8NoBOM
    }
    if($Scene -eq 'print'){
        # Keep the viewport center inside page one after automatic margin
        # cropping. Three nearly blank pages can all fit in half a pane.
        $body=('Detailed sample for print preview.\par'+"`n")*23
        (Get-Content $file -Raw).Replace('\end{document}',$body+'\end{document}') | Set-Content $file
    }
    if($Scene -eq 'print' -and $Probe -eq 'keys'){
        $exe=Join-Path $root 'target/debug/texeed-source-test.exe'
        Set-Content "$fixture/print-test" 'Printing with Ctrl+P'
    }
    if($Scene -in 'pages','print' -or ($Scene -eq 'pan' -and $Probe -eq 'pdf')){
        (Get-Content $file -Raw).Replace('\end{document}','\newpage Second Page \newpage Third Page \end{document}') | Set-Content $file
    }
    if($Scene -in 'draft','project','dock','measure'){
        # The explorer includes build metadata. Reserve its row before the initial scan.
        New-Item "$project/.texeed" -ItemType Directory -Force|Out-Null
    }
    if($Scene -eq 'dock'){
        (Get-Content $file -Raw).Replace('A New Beginning','Second Document').Replace('Introduction','Second Section') | Set-Content "$project/other.tex"
        Set-Content "$project/note.md" '# Third note' -Encoding utf8NoBOM
        if($Restore){$file=Join-Path $project 'note.md'}
    }
    if(($Scene -eq 'pan' -and $Probe -eq 'chat') -or $Scene -in 'unlock','ai','decision','history','reading','fold','sections','paste','rewrite','revise','marks','branch','notes','math','mention','attachments','models','stream','live','grade','queue','recovery'){$file=Join-Path $project 'exercise.md';Set-Content $file '# 练习' -Encoding utf8NoBOM}
    if($Scene -eq 'pan' -and $Probe -eq 'wide'){
        $file=Join-Path $project 'wide.md'
        Set-Content $file @('# 横向测试','','~~~rust',('let abc = "' + ('abcdefghijklmnopqrstuvwxyz' * 9) + '";'),'~~~','','正文保持原位。') -Encoding utf8NoBOM
    }
    if($Scene -eq 'code'){
        $file=Join-Path $project 'code.md'
        $rows=@('# 测试长代码片','','起点。','','```rust')+@(1..53|ForEach-Object {"let row_$_ = $_;"})+@('```','','终点。')
        Set-Content $file $rows -Encoding utf8NoBOM
        Set-Content "$fixture/code-test" 'code'
    }
    if($Scene -eq 'annotate'){
        $config.LivePreview=$Probe -eq 'pdf'
        if($Probe -eq 'pdf'){
            $config.AutoCropPdf=$false
            $file=Join-Path $project 'main.tex'
            Set-Content $file @('\documentclass{article}','\usepackage{xcolor}','\begin{document}','\noindent\textcolor{red}{FIRST SAMPLE}\newpage','\noindent SECOND SAMPLE\newpage','\noindent THIRD SAMPLE','\end{document}') -Encoding utf8NoBOM
        }elseif($Probe -eq 'tex'){
            $file=Join-Path $project 'main.tex'
            [IO.File]::WriteAllText($file,("\documentclass{article}`n% 🍎甲乙丙丁，原文第二段。`n\begin{document}`nHello`n\end{document}"))
        }else{
            $file=Join-Path $project '圈选.md'
            [IO.File]::WriteAllText($file,"# 速度🍎`n`n甲乙丙丁，原文第二段。`n`n| 项目 | 速度 |`n| --- | --- |`n| 甲 | 每秒三米 |`n`n``````tex`n\alpha+\beta`n``````")
        }
    }
    if($Scene -eq 'caret'){
        $file=Join-Path $project 'caret.tex'
        $config.LivePreview=$false
        if($Probe -eq 'emoji-md'){$file=Join-Path $project 'emoji.md'}
        $content=if($Probe -in 'emoji','emoji-md'){
            Set-Content "$fixture/emoji-test" 'select'
            "A👩🏽‍💻B🇨🇳C1️⃣D🙂E👨‍👩‍👧‍👦F`n甲 ⚠️ 乙 ❤︎ 丙 ❤️ 丁 ✅ 戊`n🌕🌖🌗🌘🌑🌒🌓🌔"}else{''}
        if($Probe -eq 'emoji-md'){
            $content+="`n`n~~~text`nA👩🏽‍💻B🇨🇳C1️⃣D🙂E👨‍👩‍👧‍👦F`n~~~`n`n| 内容 | 例子 |`n| --- | --- |`n| 组合 | A👩🏽‍💻B🇨🇳C1️⃣D🙂E👨‍👩‍👧‍👦F |"
        }
        [IO.File]::WriteAllText($file,$content)
    }
    if($Scene -eq 'emphasis'){
        $config.LivePreview=$false
        Set-Content "$fixture/emphasis-test" 'test'
        $file=Join-Path $project 'paragraphs.md'
        $sample=@('abcdef ghi','','## 标题一','','> 引文','','- [ ] 练习内容','','| 项目 | 注释 |','| --- | --- |','| sample | ab<u>*cd*</u>ef |','','**加粗** 和 <u>正文 *斜体* 与 **加粗**</u>。','','结尾。') -join [char]10
        Set-Content $file $sample -Encoding utf8NoBOM -NoNewline
    }
    if($Scene -eq 'sharedinput'){
        $config.DebounceMs=1000
        $file=Join-Path $project 'first.tex'
        $src='\documentclass{article}\begin{document} Entry: TITLE\par\def\chapterpath{shared.md}\input{\chapterpath}\par\input{piece.tex}\end{document}'
        foreach($title in 'first','second'){Set-Content "$project/$title.tex" $src.Replace('TITLE',$title) -Encoding utf8NoBOM}
        Set-Content "$project/shared.md" 'Dynamic chapter.' -Encoding utf8NoBOM
        Set-Content "$project/notes.md" 'Standalone notes.' -Encoding utf8NoBOM
        Set-Content "$project/piece.tex" 'Common text.' -Encoding utf8NoBOM
        Set-Content "$fixture/sharedinput-test" 'shared'
    }
    if($Scene -eq 'replace'){
        $file=Join-Path $project 'replace.md'
        $sample="zero one one`na"
        [IO.File]::WriteAllText($file,$sample)
        Set-Content "$fixture/replace-test" 'current'
    }
    if($Scene -eq 'popupkeys'){
        $file=Join-Path $project 'keys.md'
        Set-Content $file @('第一段，请检查选区。','','~~~js','let x = 1;','~~~','','| 名称 | 数量 |','| --- | --- |','| 书 | 2 |','','正文。') -Encoding utf8NoBOM
        Set-Content "$fixture/popupkeys-test" 'menu'
    }
    if($Scene -eq 'tabbar'){
        $file=Join-Path $project 'first.md'
        Set-Content -LiteralPath $file -Value '第一章'
        1..10|ForEach-Object {Set-Content -LiteralPath (Join-Path $project ('chapter-{0:00}-measurement.md' -f $_)) -Value "第 $_ 节"}
        Set-Content "$fixture/tabbar-test" 'tabbar'
    }
    if($Scene -eq 'mixpaste'){
        $file=Join-Path $project 'paste.md'
        [IO.File]::WriteAllText($file,'甲乙')
        Set-Content "$fixture/mixpaste-test" 'html'
        Set-Content "$fixture/grid.txt" 'fallback'
    }
    if($Scene -eq 'flow'){
        $file=Join-Path $project 'flow.md'
        $nl=[string][char]10
        $head=@('- 父','  - 子','    1. 第三层','       - [x] ') -join $nl
        $last='正文'
        $tail=@('','', '> > 甲乙','', '10. 外层','11. 子项','    - 孙项','','末段') -join $nl
        $base=$head+$last+$tail
        if($Probe -eq 'exit' -and $LightTheme){$base=$base.Replace("`n","`r`n")}
        Set-Content "$fixture/flow-test" 'flow'
        [IO.File]::WriteAllText($file,$base)
    }
    if($Scene -eq 'gaps'){
        $file=Join-Path $project 'gaps.md'
        $nl=[string][char]10
        $base='甲'+$nl*5+'乙'+$nl+$nl+'丙'+$nl+$nl+'- [x] 导读'+$nl+'- [ ] 下文'+$nl+$nl+'- $abc$'
        [IO.File]::WriteAllText($file,$base.Replace($nl,[Environment]::NewLine))
    }
    if($Scene -eq 'prose'){
        $file=Join-Path $project 'prose.md'
        $nl=[string][char]10
        $ticks=[string][char]96
        $second=$nl+$nl+'链接'+$nl+$nl
        $third='行内 '+$ticks+'beta'+$ticks+' 和其他内容'
        $base='第一段'+$second+$third
        Set-Content "$fixture/prose-test" 'prose'
        [IO.File]::WriteAllText($file,$base)
    }
    if($Scene -eq 'ink'){
        $file=Join-Path $project 'ink.md'
        $nl=[string][char]10
        $tab=[string][char]9
        $source=@('~~~c',($tab+'int count = 1;'),'    int total = 2;',($tab+'return count + total;'),'~~~','','~~~rust','let s = r#"中文"#; // 说明','~~~','','~~~python','print("中文") # 说明','~~~','','~~~sql',"SELECT '中文' -- 说明",'~~~','','~~~go','var n = 42 // 数量','~~~') -join $nl
        Set-Content "$fixture/cells-test" 'keys'
        [IO.File]::WriteAllText($file,$source)
    }
    if($Scene -eq 'manual'){
        $file=Join-Path $project 'manual.md'
        $nl=[string][char]10
        $source=@('上文','','x','manual','','','中间正文','','~~~','existing','~~~') -join $nl
        [IO.File]::WriteAllText($file,$source)
    }
    if($Scene -eq 'edges'){
        $file=Join-Path $project 'edges.md'
        $nl=[string][char]10
        $source=@('~~~js','function f(){','return 3;','}','~~~') -join $nl
        [IO.File]::WriteAllText($file,$source)
    }
    if($Scene -eq 'fences'){
        $file=Join-Path $project 'fences.md'
        $marker=if($LightTheme){'~~~~'}else{([string][char]96)*3}
        $nl=[string][char]10
        $prefix="上文$nl$nl"
        $rest=@('已有正文','','中间正文','',$marker,'existing',$marker,'','末段') -join $nl
        [IO.File]::WriteAllText($file,$prefix+$rest)
    }
    if($Scene -eq 'spanselect'){
        $file=Join-Path $project 'span.md'
        Set-Content "$fixture/cells-test" 'span'
        $original=@('Intro','','| Head1 | Head2 | Head3 |','| --- | --- | --- |','| Golf seven | Hotel eight | India nine |','','End') -join "`n"
        if(!$Restore){Set-Content $file $original -Encoding utf8NoBOM -NoNewline}
    }
    if($Scene -in 'cells','celltools'){
        $file=Join-Path $project 'cells.md'
        Set-Content "$fixture/cells-test" 'cells'
        $original=@('第一段','','| 城市 | 春 | 秋 |','| :--- | ---: | :---: |','| 北京 | 1 | 2 |','| 西安 | 3 | 4 |','| 上海 | 5 | 6 |','','第二段','','~~~text','code','','~~~','','第三段')
        Set-Content $file $original -Encoding utf8NoBOM
    }
    if($Scene -eq 'table'){
        $file=Join-Path $project 'table.md'
        [IO.File]::WriteAllText($file,'')
        Set-Content "$fixture/table-test" 'table'
    }
    if($Scene -eq 'links'){
        $file=Join-Path $project 'links.md'
        $text=@('# 跳转测试','','参考注释[^A]，悬停阅读。','','[跳到章节](#速度)　[跨文档](第二%20章.markdown#平均-速)　[公式标签](#eq:v)　[缺少标题](#missing)','','[^a]: 第一行注释','    下一行补充内容','','$$v=2\label{eq:v}\tag{1}$$','','## 速度的定义','','第一处。','','## 速度的单位')
        Set-Content $file $text -Encoding utf8NoBOM
        Set-Content "$project/第二 章.markdown" @('# 第二章','','目标章节在下方。','','## 平均 速度','','内容。','','[返回文档](links.md#跳转)') -Encoding utf8NoBOM
    }
    if($Scene -eq 'media'){
        New-Item "$project/.texeed" -ItemType Directory -Force | Out-Null
        New-Item "$project/assets" -ItemType Directory -Force | Out-Null
        $file=Join-Path $project 'media.md'
        Copy-Item "$root/windows/assets/TeXeed.png" "$project/logo.png" -Force
        Set-Content "$project/示意 图.svg" '<svg width="240" height="120" xmlns="http://www.w3.org/2000/svg"><rect x="2" y="2" width="236" height="116" rx="10" fill="#135d6b"/><path d="M26 91L93 30L146 71L210 26" fill="none" stroke="#eec976" stroke-width="5"/></svg>'
        $text=@('# 图文混排','','在下图中，观察 $v$ 的方向。','','![速度](示意%20图.svg)','','下一行是表格。','','| 名称 | 说明 |','| --- | --- |','| 局部 | ![矢量](示意%20图.svg) |','','![缺失](missing.png)','','![图标](logo.png)')
        Set-Content $file $text -Encoding utf8NoBOM
    }
    if($Scene -eq 'mdmath'){
        $file=Join-Path $project 'formula.md'
        $text=@'
# 匀速运动

从速度 $v$ 和时间 \(t\) 算出距离 $s=v t$。公式 $\eqref{speed}$ 说明了速度与时间的关系。

$$
v=\frac{s}{t}\label{speed}\tag{1}$$

把 $s=120$ 米和 $t=4$ 秒代入可得 $v=30$ 米每秒。

\[
\text{距离}=v t
\]

| 项目 | 说明 |
| --- | --- |
| 速度 $v$ | 单位 $\mathrm{m/s}$ |
| 距离 $s$ | 显示 `$s$` 源码 |
'@
        if(!$Restore){Set-Content $file $text -Encoding utf8NoBOM}
    }
    if($Scene -eq 'instant'){
        $file=Join-Path $project 'instant.md'
        if(!$Restore){Set-Content $file @('# 文件标题','','今天开始**写作**，这里有 `code`。','','| 名称 | 数值 |','| --- | --- |','| 甲 | 10 |','| 乙 | 第一行<br />第二行 |','','- 清单','','```rust','let a = 2;','```','','结尾。') -Encoding utf8NoBOM}
    }
    if($Scene -eq 'markdown'){$file=Join-Path $project 'note.md';Set-Content $file @('# 文件标题','','今天开始写作。') -Encoding utf8NoBOM}
    if($Scene -eq 'source'){
        $file=Join-Path $project "empty.$Probe"
        [IO.File]::WriteAllText($file,'')
        $config.LivePreview=$false
    }
    $startArgs.ArgumentList='"'+$file+'"'
}elseif($Scene -notin 'welcome','menumap'){
    $config.RecentProjects=@("$fixture/main.tex","$fixture/notes/note.md")
    if($Scene -eq 'narrow' -and $Probe -eq 'recents'){
        $config.RecentProjects=@(1..10|ForEach-Object {
            $name=Join-Path $fixture ('group_{0:D2}_&_/record.md' -f $_)
            New-Item (Split-Path $name) -ItemType Directory -Force|Out-Null
            Set-Content -LiteralPath $name "# 样本 $_"
            $name
        })
    }
}
$state=if($Restore){$Restore}else{Join-Path $fixture ("state-"+[Guid]::NewGuid().ToString('N'))}
if(!$Restore){
    New-Item $state -ItemType Directory | Out-Null
    $config | ConvertTo-Json | Set-Content "$state/settings.json" -Encoding utf8NoBOM
}
if($Scene -eq 'mention'){Set-Content "$state/mention-test" 'mention'}
if($Scene -eq 'exports'){
    Set-Content "$fixture/exports-test" 'exports'
    $config.LivePreview=$false
    $config.AutoCropPdf=$false
    $config|ConvertTo-Json|Set-Content "$state/settings.json" -Encoding utf8NoBOM
    & "$PSScriptRoot/legacy-fixture.ps1" -State $state
    $item=Get-ChildItem "$state/reading-history" -Filter *.json|Select-Object -First 1
    $data=Get-Content $item.FullName -Raw|ConvertFrom-Json -AsHashtable
    $formerRoot=Split-Path $data.Entry
    $project=Join-Path $state 'renamed'
    New-Item "$project/a","$project/z" -ItemType Directory|Out-Null
    Set-Content "$project/chapter.tex" 'Chapter'
    Set-Content "$project/main.tex" '\documentclass{article}\begin{document}\input{chapter}\end{document}'
    foreach($name in 'z','a'){
        Set-Content "$project/$name/main.tex" ("\documentclass{article}\begin{document}"+$name+"\end{document}")
    }
    Copy-Item "$project/main.pdf" "$project/z/main.pdf"
    $data.MainEntries=@("$formerRoot\main.tex","$formerRoot\z\main.tex","$formerRoot\a\main.tex")
    $data.LeftTabs=@($data.Entry,"$formerRoot\chapter.tex")
    $data.RightTabs=@($data.MainEntries|ForEach-Object{"@texeed:preview:$_"})
    $data.PreviewPositions=@{}
    $data.PreviewDocks=@()
    $data.DockLayout=$null
    $data.Sidebar='outline'
    $data|ConvertTo-Json -Depth 20 |Set-Content $item.FullName -Encoding utf8NoBOM
    $file=Join-Path $project 'main.tex'
    $startArgs.ArgumentList='"'+$file+'"'
}
if($Scene -eq 'corners'){
    if(!$Restore){
        $config.LivePreview=$false
        $config.AutoCropPdf=$false
        $config|ConvertTo-Json|Set-Content "$state/settings.json" -Encoding utf8NoBOM
        & "$PSScriptRoot/legacy-fixture.ps1" -State $state
        $item=Get-ChildItem "$state/reading-history" -Filter *.json|Select-Object -First 1
        $data=Get-Content $item.FullName -Raw|ConvertFrom-Json -AsHashtable
        $originPath=Split-Path $data.Entry
        $data.MainEntries=@('main','other','notes','appendix'|ForEach-Object{"$originPath\$_.tex"})
        $data.RightTabs=@($data.MainEntries|ForEach-Object{"@texeed:preview:$_"})
        $data.LeftTabs=@($data.Entry)
        $data.PreviewPositions=@{}
        $data.PreviewDocks=@()
        $data.DockLayout=$null
        $data.Sidebar='outline'
        $data|ConvertTo-Json -Depth 20 |Set-Content $item.FullName -Encoding utf8NoBOM
        Push-Location "$state/renamed"
        try{
            foreach($name in 'other','notes','appendix'){
                Set-Content "$name.tex" ("\documentclass{article}\begin{document}\Huge "+$name+"\end{document}")
                xelatex -no-shell-escape -halt-on-error -interaction=batchmode "$name.tex"|Out-Null
                if($LASTEXITCODE){throw "Cannot compile $name"}
            }
        }finally{Pop-Location}
    }
    $file=Join-Path $state 'renamed/main.tex'
    $startArgs.ArgumentList='"'+$file+'"'
}
if($Scene -in 'legacy','invert'){
    if(!$Restore){
        $config.LivePreview=$false
        $config|ConvertTo-Json|Set-Content "$state/settings.json" -Encoding utf8NoBOM
        & "$PSScriptRoot/legacy-fixture.ps1" -State $state
        if($Probe -eq 'send'){Set-Content "$state/legacy-test" 'send'}
        if($Scene -eq 'invert'){
            Set-Content "$fixture/invert-test" 'invert'
            $config.AutoCropPdf=$false
            $config|ConvertTo-Json|Set-Content "$state/settings.json" -Encoding utf8NoBOM
            $history=Get-Item "$state/reading-history/*.json"|Select-Object -First 1
            $profile=Get-Content -LiteralPath $history.FullName -Raw|ConvertFrom-Json
            $left,$right=$profile.RightTabs
            $profile.LeftTabs=@($profile.Entry,$left)
            $profile.LeftActive=$left
            $profile.RightTabs=@($right)
            $profile.RightActive=$right
            $profile.ActivePreviewEntry=$profile.MainEntries[1]
            $profile.PreviewDocks=@()
            $profile.PreviewPositions=@{}
            $profile.SidebarExpanded=$false
            $profile.DockLayout=@{Rows=$false;Share=0.5;First=@{Group=0};Second=@{Group=1}}
            $profile|ConvertTo-Json -Depth 8|Set-Content -LiteralPath $history.FullName -Encoding utf8NoBOM
            Push-Location "$state/renamed"
            try{
                xelatex -no-shell-escape -halt-on-error -interaction=batchmode other.tex|Out-Null
                if($LASTEXITCODE){throw 'Could not prepare second preview'}
            }finally{Pop-Location}
        }
    }
    $file=Join-Path $state $(if($Restore -or $Scene -eq 'invert'){'renamed/main.tex'}else{'renamed/note.md'})
    $startArgs.ArgumentList='"'+$file+'"'
}
if($Scene -eq 'narrow' -and $Probe -eq 'levels'){
    New-Item "$state/app/Themes" -ItemType Directory -Force|Out-Null
    Copy-Item $exe "$state/app/texeed.exe"
    $exe="$state/app/texeed.exe"
    foreach($index in 1..32){
        $id="theme-$index"
        @{id=$id;name="主题 $index";isDark=$true;colors=@{Accent='#75FFC8'}} | ConvertTo-Json | Set-Content "$state/app/Themes/$id.json"
    }
}
if($Scene -eq 'title'){
    $project=Join-Path $state 'project'
    $file=Join-Path $project 'note.md'
    if($Probe -eq 'themes'){
        $theme="$state/app/Themes/bamboo.json"
        if(!$Restore){
            New-Item "$state/app/Themes" -ItemType Directory -Force|Out-Null
            Copy-Item $exe "$state/app/texeed.exe"
            Set-Content $theme '{"id":"bamboo","name":"青竹","isDark":true,"colors":{"EditorBackground":"#204634","Accent":"#75FFC8"}}' -Encoding utf8NoBOM
            Set-Content "$state/app/Themes/invalid.json" '{"id":"invalid","name":"无效主题","isDark":true,"colors":{"Invalid":"#ffeeff"}}' -Encoding utf8NoBOM
        }
        $exe="$state/app/texeed.exe"
    }
    if(!$Restore){
        New-Item -ItemType Directory "$project/.texeed" -Force|Out-Null
        Set-Content $file '# 原有项目'
        Set-Content "$project/.texeed/project.json" '{"Name":"例题","Extra":37}' -Encoding utf8NoBOM
    }
    $startArgs.ArgumentList='"'+$file+'"'
}
if($Scene -in 'budget','proof'){
    $project=Join-Path $state 'project'
    $file=Join-Path $project 'answer.md'
    if(!$Restore){
        New-Item $project -ItemType Directory|Out-Null
        Set-Content $file '# 公式检查'
        if($Scene -eq 'budget'){
            Set-Content "$state/budget-test" 'test'
            Set-Content "$project/notes.md" ('读入样本。'*350) -Encoding utf8NoBOM
        }
    }
    $startArgs.ArgumentList='"'+$file+'"'
}
if($Scene -eq 'cache'){
    $project=Join-Path $state 'project'
    $file=Join-Path $project 'paper.tex'
    if(!$Restore){
        New-Item $project -ItemType Directory|Out-Null
        Set-Content $file @('\documentclass{article}','\def\bodyfile{body.tex}','\begin{document}','\Huge\input{\bodyfile}','\end{document}')
        Set-Content "$project/body.tex" 'Last successful preview'
    }
    $startArgs.ArgumentList='"'+$file+'"'
}
if($Scene -eq 'host'){
    $project=Join-Path $state 'project'
    New-Item "$project/notes","$project/.vscode" -ItemType Directory|Out-Null
    Set-Content "$project/notes/README" 'private example for search' -NoNewline
    Set-Content "$project/.hidden" 'unavailable' -NoNewline
    Set-Content "$project/.vscode/tasks.json" '{}' -NoNewline
    if($Probe -eq 'tex'){
        $file=Join-Path $project 'main.tex'
        Set-Content $file @('\documentclass{article}','\begin{document}','First paragraph','\end{document}') -Encoding utf8NoBOM
    }else{
        $file=Join-Path $project 'note.md'
        Set-Content $file '# 第一个例子' -NoNewline -Encoding utf8NoBOM
    }
    $startArgs.ArgumentList='"'+$file+'"'
}
if($Scene -eq 'rail'){
    $project=Join-Path $state 'rail-project'
    if(!$Restore){
        New-Item $project -ItemType Directory|Out-Null
        Copy-Item "$root/windows/assets/new.tex" "$project/main.tex"
        (Get-Content "$project/main.tex" -Raw).Replace('A New Beginning','Second Document')|Set-Content "$project/other.tex"
        Set-Content "$project/note.md" '# 同一个项目' -Encoding utf8NoBOM
    }
    $entry=if(!$Restore -or $Scene -in 'index','priority'){'main.tex'}elseif($Probe -eq 'note'){'note.md'}else{'other.tex'}
    $startArgs.ArgumentList='"'+(Join-Path $project $entry)+'"'
}
$previousEnv=@($env:TEXEED_GPUI_TEST_MOTION,$env:TEXEED_GPUI_TEST_BACKGROUND,$env:TEXEED_GPUI_HOME,$env:RUST_BACKTRACE)
$previousCaptureId=$env:TEXEED_GPUI_CAPTURE_ID
$frameRequest=$null
if($env:TEXEED_GPUI_CAPTURE -eq 'd3d'){
    $env:TEXEED_GPUI_CAPTURE_ID=[guid]::NewGuid().ToString('N')
    $frameRequest=[Threading.EventWaitHandle]::new($false,'AutoReset',"Local\TeXeed-GPUI-$env:TEXEED_GPUI_CAPTURE_ID")
}
$env:TEXEED_GPUI_TEST_BACKGROUND='1'
$env:TEXEED_GPUI_HOME=$state
$env:RUST_BACKTRACE='1'
function Get-DecisionRow {
    $client=[WindowCheck+Rect]::new()
    if(![WindowCheck]::GetClientRect($hwnd,[ref]$client)){throw 'Missing decision client bounds'}
    [int]($client.Bottom/$scale)-32
}
function Invoke-Decision([scriptblock]$Action){Invoke-OwnedWindow decision $Action}
function Invoke-Picture([scriptblock]$Action){Invoke-OwnedWindow picture $Action}
function Invoke-OwnedWindow([string]$Kind,[scriptblock]$Action){
    $owner=$hwnd
    $wasFree=$script:freeBounds
    $target=Join-Path $state "$Kind-hwnd"
    $capture=Join-Path $state 'capture-child'
    for($attempt=0;$attempt -lt 70;$attempt++){
        $id=[uint32]0
        if(Test-Path $target){
            $child=[IntPtr]([long](Get-Content $target -Raw))
            if([WindowCheck]::GetWindowThreadProcessId($child,[ref]$id) -and $id -eq $proc.Id -and [WindowCheck]::GetWindow($child,4) -eq $owner){break}
        }
        Start-Sleep -Milliseconds 100
    }
    if($attempt -ge 70){throw "No owned $Kind window"}
    if([WindowCheck]::IsWindowEnabled($owner) -ne ($Kind -eq 'decision')){throw "Unexpected modal state for $Kind"}
    $hwnd=$child
    $scale=[WindowCheck]::GetDpiForWindow($hwnd)/96
    $script:freeBounds=$true
    try{
        Set-Content $capture "$child"
        Start-Sleep -Milliseconds 350
        & $Action
    }finally{
        $script:freeBounds=$wasFree
        Remove-Item -LiteralPath $capture -ErrorAction SilentlyContinue
    }
    if($Kind -eq 'picture'){
        for($attempt=0;$attempt -lt 50;$attempt++){
            if([WindowCheck]::IsWindowEnabled($owner) -and [WindowCheck]::GetWindow($child,4) -ne $owner){break}
            Start-Sleep -Milliseconds 100
        }
        if($attempt -ge 50){throw "Closing picture did not release its owner"}
        Start-Sleep -Milliseconds 430
    }
}
function Save-TestFields([string]$Name){
    Add-Type -AssemblyName UIAutomationClient
    $window=[System.Windows.Automation.AutomationElement]::FromHandle($hwnd)
    Start-Sleep -Milliseconds 350
    $fields=$window.FindAll([System.Windows.Automation.TreeScope]::Descendants,[System.Windows.Automation.Condition]::TrueCondition)
    $fields|ForEach-Object {
        $a=$_.Current
        $toggle=$null
        if($_.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern,[ref]$toggle)){
            $toggle=$toggle.Current.ToggleState.ToString()
        }
        [pscustomobject]@{Name=$a.Name;Role=$a.ControlType.ProgrammaticName;Hint=$a.HelpText;Id=$a.AutomationId;Enabled=$a.IsEnabled;Checked=$toggle;Focus=$a.HasKeyboardFocus}
    }|ConvertTo-Json -Depth 3|Set-Content "$fixture/$Name.json"
}
function Send-ChatText([string]$Text){
    foreach($ch in $Text.ToCharArray()){[void][WindowCheck]::PostMessage($hwnd,0x102,[int]$ch,1)}
    Start-Sleep -Milliseconds 380
}
$simulateCrash=$Scene -eq 'stream' -and $Probe -eq 'crash' -and !$Restore
$gateway=$null

try{
    if(($Scene -eq 'legacy' -and $Probe -eq 'send') -or ($Scene -eq 'revise' -and $Probe -eq 'repair' -and $Restore) -or ($Scene -eq 'mention' -and $Restore) -or $Scene -in 'annotate','host','proof','budget' -or ($Scene -in 'paste','branch','notes','rewrite' -and $Restore) -or ($Scene -eq 'pan' -and $Probe -eq 'chat') -or $Scene -in 'ai','decision','attachments','models','stream','live','grade','queue','recovery'){
        if($Scene -ne 'attachments' -or $Restore){
            if($Restore -and (Test-Path "$state/ai/profiles.json")){
                Move-Item -LiteralPath "$state/ai/profiles.json" -Destination "$state/ai/previous-$([guid]::NewGuid()).json"
            }
            $gateway=Start-Process -FilePath (Get-Command node).Source -ArgumentList @("--no-warnings",('"{0}/ai-fixture.mjs"' -f $PSScriptRoot),('"'+$state+'"'),'serve') -WindowStyle Hidden -PassThru -RedirectStandardError "$fixture/server-errors.txt"
            for($attempt=0;$attempt -lt 80 -and !(Test-Path "$state/ai/profiles.json");$attempt++){Start-Sleep -Milliseconds 100}
            if(!(Test-Path "$state/ai/profiles.json")){throw "No loopback server"}
        }
    }
    if($Scene -eq 'live'){$env:TEXEED_GPUI_TEST_MOTION=if($LightTheme){'off'}else{'on'}}
    $proc=Start-Process -FilePath $exe -WorkingDirectory $fixture -WindowStyle Hidden -PassThru -RedirectStandardError "$fixture/errors.txt" -RedirectStandardOutput "$fixture/stdout.txt" @startArgs
    $activation=[WindowCheck+Activation]::new($proc.Id)
    for($i=0;$i -lt 100;$i++){
        $proc.Refresh()
        if($proc.HasExited){Get-Content "$fixture/errors.txt" -Tail 36;throw "TeXeed exited $($proc.ExitCode)"}
        $hwnd=$proc.MainWindowHandle
        if($hwnd -ne 0){break}
        Start-Sleep -Milliseconds 100
    }
    if($hwnd -eq 0){throw 'No window handle'}
    Start-Sleep -Milliseconds 450
    $scale=[WindowCheck]::GetDpiForWindow($hwnd)/96
    $width=if($Scene -eq 'narrow'){620}elseif($Probe -eq 'narrow-read'){900}else{1200}
    [void][WindowCheck]::SetWindowPos($hwnd,1,0,0,[int]($width*$scale),[int](760*$scale),18)
    Start-Sleep -Milliseconds 350
    $scale=[WindowCheck]::GetDpiForWindow($hwnd)/96
    [void][WindowCheck]::SetWindowPos($hwnd,1,0,0,[int]($width*$scale),[int](760*$scale),18)
    Start-Sleep -Milliseconds $WaitMs
    $scale=[WindowCheck]::GetDpiForWindow($hwnd)/96
    if($Scene -eq 'cache' -and $Restore){Save-Frame $Probe}elseif($Restore){Save-Frame 'restored'}else{Save-Frame 'initial'}
    if($Scene -eq 'emphasis'){
        function Set-DocumentRange([int]$Start,[int]$End){
            Set-Content "$fixture/range.json" "[$Start,$End]" -Encoding utf8NoBOM
            Send-WindowKey 115
        }
        function Get-Emphasis([string]$Name){
            $path="$fixture/source.json"
            if(Test-Path $path){Remove-Item -LiteralPath $path}
            Send-WindowKey 123
            for($t=0;$t -lt 50 -and !(Test-Path $path);$t++){Start-Sleep -Milliseconds 50}
            Copy-Item $path "$fixture/$Name.json" -Force
            Get-Content $path -Raw|ConvertFrom-Json
        }
        Set-DocumentRange 2 2
        Send-WindowKey 112
        $bold=Get-Emphasis bold
        Save-Frame bold
        Send-WindowKey 119
        $held=Get-Emphasis held
        Send-WindowKey 112
        $plain=Get-Emphasis plain
        Set-DocumentRange 2 4
        Send-WindowKey 114
        Send-WindowKey 113
        $nested=Get-Emphasis nested
        Send-WindowKey 114
        $italics=Get-Emphasis italics
        Send-WindowKey 113
        $unwrapped=Get-Emphasis unwrapped
        $tail=[Text.Encoding]::UTF8.GetByteCount($sample.Substring(0,$sample.IndexOf('内容')))
        Set-DocumentRange 12 $tail
        Send-WindowKey 112
        $blocks=Get-Emphasis blocks
        Save-Frame blocks
        Send-WindowKey 116
        $undo=Get-Emphasis undo
        Set-DocumentRange 0 0
        Save-Frame reading
        Send-WindowClick 358 362
        $cell=Get-Emphasis cell
        Send-WindowKey 112
        $cellBold=Get-Emphasis cellBold
        Save-Frame cellBold
        Send-WindowKey 112
        $cellPlain=Get-Emphasis cellPlain
        $index=[Text.Encoding]::UTF8.GetByteCount($sample.Substring(0,$sample.IndexOf('sample')))
        Set-DocumentRange ($index+2) ($index+4)
        Send-WindowKey 114
        $cellUnder=Get-Emphasis cellUnder
        Send-WindowKey 113
        $cellMix=Get-Emphasis cellMix
        Send-WindowKey 27
        Save-Frame cellResult
        Send-WindowKey 116
        Send-WindowKey 116
        $cellUndo=Get-Emphasis cellUndo
        Send-WindowClick 380 107
        Send-WindowKey 118
        Send-WindowKey 112
        $source=Get-Emphasis sourceMode
        Save-Frame source
        Send-WindowKey 112
        Send-WindowKey 118
        $restored=Get-Emphasis restored
        function Assert-Emphasis($Record,[string]$Text,[int]$Start,[int]$End,[bool]$Cell=$false){
            if($Record.text -cne $Text -or !$Record.instant -or !$Record.sidebar -or $Record.cell -ne $Cell -or $Record.selection.start -ne $Start -or $Record.selection.end -ne $End){
                throw "Unexpected Markdown text, focus or range at $Start..$End. $($Record|ConvertTo-Json -Compress)"
            }
        }
        Assert-Emphasis $bold ($sample.Replace('abcdef','**abcdef**')) 4 4
        Assert-Emphasis $held $bold.text 4 4
        Assert-Emphasis $plain $sample 2 2
        Assert-Emphasis $nested ($sample.Replace('abcdef','ab<u>*cd*</u>ef')) 6 8
        Assert-Emphasis $italics ($sample.Replace('abcdef','ab*cd*ef')) 3 5
        Assert-Emphasis $unwrapped $sample 2 4
        $rich=$sample.Replace('标题一','**标题一**').Replace('引文','**引文**').Replace('练习','**练习**')
        Assert-Emphasis $blocks $rich 17 ($tail+10)
        Assert-Emphasis $undo $sample 12 $tail
        Assert-Emphasis $cell $sample ($index+2) ($index+2) $true
        Assert-Emphasis $cellBold ($sample.Replace('sample','**sample**')) ($index+4) ($index+4) $true
        Assert-Emphasis $cellPlain $sample ($index+2) ($index+2) $true
        Assert-Emphasis $cellUnder ($sample.Replace('sample','sa<u>mp</u>le')) ($index+5) ($index+7) $true
        Assert-Emphasis $cellMix ($sample.Replace('sample','sa<u>*mp*</u>le')) ($index+6) ($index+8) $true
        if($cellUndo.text -cne $sample -or $source.instant -or $source.sidebar -or $source.text -cne $sample -or !$restored.sidebar -or !$restored.instant){throw 'Undo or source-mode Ctrl+B changed the wrong surface'}
        Set-DocumentRange 2 2
        Send-WindowKey 114
        Send-WindowKey 121
        Start-Sleep -Milliseconds 770
        if([IO.File]::ReadAllText($file).Replace([string][char]13,'') -cne $sample.Replace('abcdef','<u>abcdef</u>')){throw 'Saved Markdown differs from the formatted document'}
        $sourceSaved=$true
    }
    if($Scene -eq 'menumap'){
        function Read-MenuState([string]$Name){
            Send-WindowKey 123
            $file=Join-Path $fixture 'menu.json'
            for($n=0;$n -lt 60 -and !(Test-Path $file);$n++){Start-Sleep -Milliseconds 50}
            Move-Item -LiteralPath $file -Destination "$fixture/$Name.json" -Force
        }
        if($Restore){Read-MenuState chats}else{
            Read-MenuState normal
            if($Probe -eq 'md'){
                Send-WindowKey 112
                Read-MenuState locked
                Send-WindowKey 114
                Read-MenuState blocked
                Send-WindowKey 113
                Send-WindowKey 114
                Read-MenuState source
                Send-WindowKey 114
                Read-MenuState restored
            }
            Send-WindowKey 115
            Read-MenuState wrap
            if($Probe -eq 'tex'){
                Send-WindowKey 117
                Read-MenuState sidebar
                Set-Content "$fixture/hold-preview" 'hold'
                try{
                    Send-WindowKey 116
                    Start-Sleep -Milliseconds 350
                    Read-MenuState compiling
                }finally{Remove-Item -LiteralPath "$fixture/hold-preview"}
                for($n=0;$n -lt 60;$n++){
                    Read-MenuState finished
                    if(!(Get-Content "$fixture/finished.json" -Raw|ConvertFrom-Json).groups[3][1].enabled){break}
                }
            }
        }
    }
    if($Scene -eq 'help'){
        Send-WindowClick 351 20
        Save-Frame 'menu'
        Send-WindowClick 378 57
        Start-Sleep -Milliseconds 670
        Save-Frame 'shortcuts'
        Send-WindowKey 27
        Start-Sleep -Milliseconds 560
        Save-Frame 'returned'
        Send-WindowClick 351 20
        Send-WindowClick 379 85
        Start-Sleep -Milliseconds 670
        Save-Frame 'about'
        Send-WindowKey 13
        Start-Sleep -Milliseconds 560
        Save-Frame 'dismissed'
    }
    if($Scene -eq 'priority' -and $Restore){
        Start-Sleep -Milliseconds 560
        Save-Frame restored
        Send-WindowClick 110 150
        Save-Frame activated
    }
    if($Scene -eq 'priority' -and !$Restore){
        Send-WindowClick 20 94
        Save-Frame files
        Send-Drag 110 214 136 142 escape -Cancel
        if(Test-Path $list){throw 'Priority changed on Escape'}
        Send-Drag 110 214 450 170 away
        if(Test-Path $list){throw 'Priority changed outside drop target'}
        Send-Drag 110 214 136 142 pinned
        if(((Get-Content $list -Raw|ConvertFrom-Json).PriorityFiles -join ',') -ne 'note.md'){ throw 'Drag did not pin' }
        Send-WindowClick 110 150
        Save-Frame opened
        Send-Pointer 0x204 2 107 151
        Send-Pointer 0x205 0 107 151
        Save-Frame menu
        Send-WindowClick 145 196
        Save-Frame cleared
        if(@((Get-Content $list -Raw|ConvertFrom-Json).PriorityFiles).Count){throw 'Unable to unpin'}
        if($Probe -eq 'keys'){
            Send-WindowClick 340 56
            Send-WindowClick 489 251
            Send-Pointer 0x200 0 93 148
            Send-WindowKey 123
            Send-Pointer 0x200 1 115 150
            Start-Sleep -Milliseconds 410
            Save-Frame dropping
            Send-Pointer 0x202 0 115 150
            Start-Sleep -Milliseconds 710
            Save-Frame dropped
            if(((Get-Content $list -Raw|ConvertFrom-Json).PriorityFiles -join ',') -ne 'note.md,main.tex'){ throw 'Unexpected external paths' }
            Send-Pointer 0x200 0 350 412
            Save-Frame selected
        }
    }
    if($Scene -eq 'batch'){
        Send-WindowClick 20 94
        Send-WindowClick 399 92
        Send-WindowKey 35
        Send-ChatText '% Main'
        Save-Frame main
        Send-WindowClick 115 242
        Send-WindowClick 385 112
        Send-WindowKey 35
        Send-ChatText ' draft'
        Save-Frame note
        if($Probe -eq 'mixed'){
            if(Test-Path "$fixture/mixed-test"){Remove-Item -LiteralPath "$fixture/mixed-test"}
            Set-Content "$fixture/replace-test" 'ctrl-h'
            Send-WindowClick 77 20
            Save-Frame documentFile
            Send-WindowKey 27
            Send-WindowClick 145 20
            Save-Frame documentEdit
            Send-WindowKey 27
            Send-WindowClick 815 56
            Send-WindowClick 77 20
            Save-Frame previewFile
            Send-WindowKey 27
            Send-WindowClick 145 20
            Save-Frame previewEdit
            Send-WindowKey 27
            Send-WindowKey 121
            Start-Sleep -Milliseconds 510
            Save-Frame onlyMarkdown
            if((Get-Content "$project/note.md" -Raw) -cne 'Private draft' -or (Get-Content $file -First 1).Contains('% Main')){throw 'Save did not isolate the Markdown draft'}
            Send-WindowKey 119
            Start-Sleep -Milliseconds 450
            Save-Frame replaceVisible
            Send-WindowKey 123
            $edited=Get-Content "$fixture/source.json" -Raw|ConvertFrom-Json
            if(!$edited.search.open -or $edited.text -cne 'Private draft'){throw "Wrong Ctrl+H target $($edited|ConvertTo-Json -Compress)"}
            Send-WindowKey 27
            Remove-Item -LiteralPath "$fixture/replace-test"
            Set-Content "$fixture/mixed-test" 'ctrl-enter'
            Send-WindowClick 815 56
            Send-WindowClick 145 20
            Send-WindowClick 193 142
            Save-Frame toggledSource
            Send-WindowClick 145 20
            Save-Frame sourceActions
            Send-WindowClick 190 113
            Save-Frame toggledInstant
            Send-WindowKey 35
            Send-ChatText ' extra'
            Send-WindowKey 119
            Start-Sleep -Milliseconds 4650
            Save-Frame fromMarkdown
            if(!(Get-Content $file -First 1).EndsWith('% Main')){throw 'Ctrl+Enter in Markdown did not compile the TeX project'}
            if((Get-Content "$project/note.md" -Raw) -cne 'Private draft'){throw 'Unrelated Markdown leaked into the build'}
            Send-WindowKey 121
            Start-Sleep -Milliseconds 510
            if((Get-Content "$project/note.md" -Raw) -cne 'Private draft extra'){throw 'Markdown lost focus during typesetting'}
            $sourceSaved=$true
        }else{
        Send-WindowClick 115 298
        Send-WindowClick 399 92
        Send-WindowKey 35
        Send-ChatText ' section'
        Save-Frame more
        Send-WindowClick 115 270
        Send-WindowClick 399 92
        Send-WindowKey 35
        Send-ChatText ' part'
        Save-Frame part
        Send-WindowKey 121
        Start-Sleep -Milliseconds 4150
        Save-Frame compiled
        if(!(Get-Content $file -First 1).EndsWith('% Main') -or (Get-Content "$project/part.tex" -Raw) -cne 'Chapter part' -or (Get-Content "$project/second.tex" -Raw) -cne 'Another section'){throw 'TeX sources were not saved together'}
        if((Get-Content "$project/note.md" -Raw) -cne 'Private'){throw 'Unrelated Markdown leaked into the build'}
        Send-WindowClick 115 242
        Send-WindowKey 121
        Start-Sleep -Milliseconds 500
        Save-Frame saved
        if((Get-Content "$project/note.md" -Raw) -cne 'Private draft'){throw 'Missing independent Markdown edit'}
        $sourceSaved=$true
        }
    }
    if($Scene -eq 'reload'){
        function Snapshot-Disk([string]$frame){
            Start-Sleep -Milliseconds 510
            Send-WindowKey 123
            Copy-Item "$fixture/source.json" "$fixture/$frame.json" -Force
            Save-Frame $frame
        }
        function Start-Reload {
            Send-WindowClick 77 20
            Send-WindowClick 128 204
            Start-Sleep -Milliseconds 490
        }
        Set-Content "$project/external.tmp" 'Synchronized' -NoNewline
        Move-Item -LiteralPath "$project/external.tmp" -Destination $file -Force
        Start-Sleep -Milliseconds 1370
        Snapshot-Disk sync
        Send-WindowClick 399 92
        Send-WindowKey 35
        Send-ChatText ' Draft'
        Set-Content $file 'External' -NoNewline
        Start-Sleep -Milliseconds 1330
        Snapshot-Disk dirty
        Start-Reload
        Save-Frame 'confirm'
        Send-WindowKey 27
        Snapshot-Disk cancel
        Start-Reload
        Send-WindowClick 768 162
        Snapshot-Disk conflict
        if((Get-Content $file -Raw) -cne 'External'){throw 'Overwrite during conflict'}
        Start-Reload
        Send-WindowClick 706 162
        Snapshot-Disk discard
        Send-WindowClick 399 92
        Send-WindowKey 35
        Send-ChatText ' Saved'
        Start-Reload
        Send-WindowClick 768 162
        Start-Sleep -Milliseconds 940
        Snapshot-Disk saved
        function Assert-Reload([string]$name,[string]$text,[bool]$dirty,[string]$status=''){
            $item=Get-Content "$fixture/$name.json" -Raw|ConvertFrom-Json
            if($item.text -cne $text -or $item.dirty -ne $dirty -or !$item.status.Contains($status)){throw "Unexpected $name $item"}
        }
        Assert-Reload sync 'Synchronized' $false '已同步'
        Assert-Reload dirty 'Synchronized Draft' $true '冲突'
        Assert-Reload cancel 'Synchronized Draft' $true
        Assert-Reload conflict 'Synchronized Draft' $true '未覆盖'
        Assert-Reload discard 'External' $false
        Assert-Reload saved 'External Saved' $false
        if((Get-Content $file -Raw) -cne 'External Saved'){throw 'Failed to re-read saved text'}
        $sourceSaved=$true
    }
    if($Scene -eq 'command'){
        function Snapshot-Completion([string]$frame){
            Start-Sleep -Milliseconds 510
            Send-WindowKey 123
            Copy-Item "$fixture/source.json" "$fixture/$frame.json" -Force
            Save-Frame $frame
        }
        Send-WindowClick 403 136
        Send-WindowKey 35
        Send-WindowKey 119
        Snapshot-Completion explicit
        Send-WindowKey 27
        Snapshot-Completion escaped
        Send-ChatText '\ref'
        Snapshot-Completion reference
        Send-WindowKey 9
        Snapshot-Completion chained
        Send-ChatText 'other'
        Snapshot-Completion narrowed
        Send-WindowKey 13
        Snapshot-Completion inserted
        Send-WindowKey 35
        Send-ChatText ' \cite'
        Send-WindowKey 13
        Snapshot-Completion cite
        Send-WindowKey 13
        Send-ChatText ','
        Snapshot-Completion remaining
        Send-WindowKey 9
        Send-WindowKey 35
        Send-ChatText ' \itemiz'
        Send-WindowKey 13
        Snapshot-Completion environment
        Send-WindowKey 116
        Snapshot-Completion undo
        Send-WindowKey 117
        Snapshot-Completion redo
        Send-ChatText 'Example'
        Send-WindowKey 121
        Start-Sleep -Milliseconds 3900
        $sourceSaved=$true
        foreach($pair in @('explicit:81','escaped:0','reference:1','chained:2','narrowed:1','inserted:0','cite:2','remaining:1','environment:0')){
            $name,$count=$pair.Split(':')
            $snapshot=Get-Content "$fixture/$name.json" -Raw|ConvertFrom-Json
            if($snapshot.menu -ne ([int]$count -gt 0) -or ($snapshot.menu -and $snapshot.labels.Count -ne [int]$count)){throw "Unexpected completion for $name"}
        }
        $remaining=Get-Content "$fixture/remaining.json" -Raw|ConvertFrom-Json
        if($remaining.labels[0] -ne 'bar'){throw 'Repeated citation was offered'}
        $envText=Get-Content "$fixture/environment.json" -Raw|ConvertFrom-Json
        $undo=Get-Content "$fixture/undo.json" -Raw|ConvertFrom-Json
        $redo=Get-Content "$fixture/redo.json" -Raw|ConvertFrom-Json
        if(!$undo.text.Contains('\itemiz') -or $undo.text.Contains('\begin{itemize}') -or $redo.text -cne $envText.text){throw 'Undo/redo crossed the completion boundary'}
        $lines=Get-Content $file
        if($lines[2] -cne '  \ref{other:key} \cite{foo,bar} \begin{itemize}' -or $lines[3] -cne '    \item Example' -or $lines[4] -cne '  \end{itemize}'){throw 'Wrong replacement range, indentation or snippet caret'}
    }
    if($Scene -eq 'diagnostics'){
        Send-WindowClick 391 746
        Start-Sleep -Milliseconds 830
        Save-Frame issues
        Send-WindowClick 400 544
        Start-Sleep -Milliseconds 950
        Save-Frame transcript
        Send-WindowClick 319 544
        Start-Sleep -Milliseconds 480
        Send-WindowClick 351 579
        Start-Sleep -Milliseconds 880
        Save-Frame location
        Send-ChatText '%'
        Start-Sleep -Milliseconds 6500
        if((Get-Content "$project/child.tex")[3] -cne '%\BrokenTeXeedCommand'){throw 'Diagnostic did not activate child.tex on line 4'}
        Send-Pointer 0x200 0 562 296
        Save-Frame fixed
        Send-WindowClick 391 746
        Start-Sleep -Milliseconds 750
        Save-Frame hidden
        Send-WindowClick 346 56
        Start-Sleep -Milliseconds 450
        Send-WindowClick 355 91
        Send-ChatText '\BrokenAgain'
        Start-Sleep -Milliseconds 6400
        Save-Frame closed-after-error
        Send-WindowClick 391 746
        Start-Sleep -Milliseconds 700
        Save-Frame reopened
    }
    if($Scene -eq 'multi'){
        function Measure-Selection([string]$name){
            Start-Sleep -Milliseconds 430
            Send-WindowKey 123
            Start-Sleep -Milliseconds 450
            Copy-Item "$fixture/source.json" "$fixture/before-$name.json" -Force
            Get-Content "$fixture/source.json" -Raw |ConvertFrom-Json
        }
        $base=Measure-Selection original
        if($Probe -eq 'edge'){
            $x=[int]$base.points[1][0];$y=[int]$base.points[1][1];$y2=[int]$base.points[6][1]
            Send-Pointer 0x207 16 $x $y
            Send-Pointer 0x208 0 $x $y
            Send-Pointer 0x200 0 $x $y2
            Send-WindowKey 113
            $two=Measure-Selection start
            if($two.ranges.Count -ne 2){throw 'Second cursor missing'}
            foreach($n in 1..30){Send-WindowKey 40;Start-Sleep -Milliseconds 117}
            $finish=Measure-Selection finish
            Save-Frame vertical
            Send-WindowClick 25 97
            Start-Sleep -Milliseconds 700
            Save-Frame files
            Send-WindowClick 117 214
            $same=Measure-Selection same-file
            if(!$same.multi -or $same.ranges.Count -ne 2){throw 'Same-file activation dropped a caret'}
            Send-WindowClick 120 241
            $next=Measure-Selection switched
            Save-Frame switched
            if(!$next.text.StartsWith('second') -or $next.multi){throw 'Second file inherited a selection'}
            Send-WindowClick 339 57
            $back=Measure-Selection returned
            if($back.text -cne $base.text -or $back.multi -or $back.ranges.Count -ne 1){throw 'Old cursors persisted across files'}
            if($finish.ranges.Count -ne 2 -or $finish.row -ne 31 -or $finish.visible.end -le 31 -or $finish.visible.start -lt 1){throw 'Caret did not follow the last visible row'}
        }else{
        $from=[int]$base.points[2][0];$to=[int]$base.points[4][0]
        $top=[int]$base.points[2][1];$bottom=[int]$base.points[11][1]
        Send-Pointer 0x207 16 $from $top
        Send-Pointer 0x200 16 $to $bottom
        Start-Sleep -Milliseconds 490
        Save-Frame moving
        Send-Pointer 0x208 0 $to $bottom
        $rect=Measure-Selection box
        Save-Frame rectangle
        Send-ChatText '中'
        $typed=Measure-Selection typed
        Save-Frame result
        Send-WindowKey 116
        $undo=Measure-Selection undo
        Send-WindowKey 117
        $redo=Measure-Selection redo
        if(!$rect.multi -or $rect.ranges.Count -ne 3 -or !$typed.text.StartsWith("ab中ef`nx 中`n12中56") -or $undo.text -cne $base.text -or $undo.multi -or $undo.ranges.Count -ne 1 -or $redo.text -cne $typed.text -or $redo.ranges.Count -ne 1){throw 'Rectangle, virtual column or undo mismatch'}
        Send-ChatText 'z'
        $single=Measure-Selection single
        if(!$single.text.StartsWith("ab中ef`nx 中`n12中z56")){throw 'Stale secondary selection after undo and redo'}
        Send-WindowKey 116
        Send-WindowKey 116
        $restored=Measure-Selection restored
        if($restored.text -cne $base.text){throw 'Document restore failed'}
        Send-Pointer 0x207 16 $to $bottom
        Send-Pointer 0x200 16 $from $top
        Send-Pointer 0x208 0 $from $top
        Send-WindowKey 114
        Start-Sleep -Milliseconds 620
        if([IO.File]::ReadAllText("$fixture/grid.txt") -cne "cd`r`n`r`n34"){throw 'Clipboard not in document order'}
        Send-WindowKey 115
        $cut=Measure-Selection cut
        if(!$cut.text.StartsWith("abef`nx`n1256")){throw 'Multi-cut did not remove selection'}
        [IO.File]::WriteAllText("$fixture/grid.txt","XYZ")
        Send-WindowKey 119
        $pasted=Measure-Selection pasted
        if(!$pasted.text.StartsWith("abXYZef`nxXYZ`n12XYZ56")){throw 'Paste was not repeated'}
        Send-WindowKey 27
        Send-Pointer 0x207 16 $from $top
        Send-Pointer 0x208 0 $from $top
        Send-Pointer 0x200 0 $from $bottom
        Send-WindowKey 113
        Start-Sleep -Milliseconds 480
        Send-ChatText '\('
        $pair=Measure-Selection pair
        if(!$pair.text.StartsWith("ab\(\)XYZef`nxXYZ`n12\(\)XYZ56") -or $pair.ranges.Count -ne 2){throw 'Alt-click or math pairing mismatch'}
        Send-WindowKey 116
        $again=Measure-Selection again
        if($again.text -cne $pasted.text){throw 'Pair did not undo together'}
        $h=[int]$base.points[7][1]-$top
        Send-Pointer 0x207 16 $from ($top+3*$h)
        Send-Pointer 0x200 16 $to ($top+5*$h)
        Send-Pointer 0x208 0 $to ($top+5*$h)
        $wrap=Measure-Selection wrapped
        Save-Frame wrap
        if($wrap.ranges.Count -ne 3){throw 'Wrapped lines treated as a single row'}
        Send-ChatText '{'
        $braces=Measure-Selection braces
        if(($braces.text.ToCharArray()|Where-Object {$_ -eq '{'}).Count -ne 3){throw 'Selection wrapping failed'}
        Send-WindowKey 121
        Start-Sleep -Milliseconds 640
        }
        $sourceSaved=$true
    }
    if($Scene -eq 'outlinepdf'){
        function Visit-Outline([int]$y,[string]$name){
            $xy=([int](121*$scale))+([int]($y*$scale) -shl 16)
            [void][WindowCheck]::PostMessage($hwnd,0x200,0,$xy)
            foreach($click in 1..2){
                [void][WindowCheck]::PostMessage($hwnd,0x201,1,$xy)
                [void][WindowCheck]::PostMessage($hwnd,0x202,0,$xy)
                Start-Sleep -Milliseconds 60
            }
            Start-Sleep -Milliseconds 985
            Save-Frame $name
        }
        Send-Drag 806 56 514 262 merge
        Save-Frame only
        Visit-Outline 118 last
        Visit-Outline 146 middle
        Send-WindowClick 277 20
        Send-WindowClick 315 178
        $padding=1..46|ForEach-Object{"% newer line $_"}
        Set-Content "$project/part.tex" ($padding+@('\section{Middle}','Second page.')+$padding) -Encoding utf8NoBOM
        Start-Sleep -Milliseconds 1350
        Save-Frame stale
        Visit-Outline 146 fallback
        $pt=New-Object WindowCheck+Rect
        if(![WindowCheck]::ClientToScreen($hwnd,[ref]$pt)){throw 'Missing client origin'}
        Send-Pointer 0x200 0 645 315
        $xy=(([int](645*$scale)+$pt.Left) -band 0xffff) -bor (([int](315*$scale)+$pt.Top) -shl 16)
        [void][WindowCheck]::PostMessage($hwnd,0x20a,(-480 -shl 16),$xy)
        Start-Sleep -Milliseconds 650
        Save-Frame moved
        Start-Sleep -Milliseconds 570
        Save-Frame released
        Visit-Outline 90 first
    }
    if($Scene -eq 'outline' -and !$Restore){
        # Establish the same selection for both holds and keep hover color identical.
        Send-WindowClick 185 145
        Start-Sleep -Milliseconds 850
        Send-WindowClick 185 145
        Send-Pointer 0x200 0 185 145
        Start-Sleep -Milliseconds 700
        Save-Frame stationary
        Send-Pointer 0x204 2 185 145
        Start-Sleep -Milliseconds 1690
        Save-Frame right-held
        Send-Pointer 0x205 0 185 145
        Send-Pointer 0x200 0 185 145
        Start-Sleep -Milliseconds 700
        Save-Frame right-back
        Send-Pointer 0x201 1 185 145
        Start-Sleep -Milliseconds 1620
        Save-Frame left-held
        Send-Pointer 0x202 0 185 145
        Send-Pointer 0x200 0 185 145
        Start-Sleep -Milliseconds 700
        Save-Frame left-back
        Send-WindowClick 186 145
        Start-Sleep -Milliseconds 520
        Save-Frame folded
        Send-Pointer 0x201 1 135 90
        Start-Sleep -Milliseconds 840
        Send-Pointer 0x202 0 135 90
        Start-Sleep -Milliseconds 520
        Save-Frame short
        Send-WindowClick 57 88
        Send-Pointer 0x200 0 184 450
        Start-Sleep -Milliseconds 640
        Save-Frame chevron
        Send-Pointer 0x200 0 159 222
        Start-Sleep -Milliseconds 1400
        Save-Frame formula-tip
    }
    if($Scene -eq 'index' -and !$Restore){
        function Snapshot-Index([string]$frame){
            Send-Pointer 0x200 0 180 452
            Start-Sleep -Milliseconds 560
            Save-Frame $frame
        }
        Send-WindowClick 121 90
        Snapshot-Index collapsed
        Send-WindowClick 120 90
        Snapshot-Index expanded
        Send-WindowClick 25 130
        Snapshot-Index blank
        Send-ChatText 'MATRIX'
        Snapshot-Index results
        Send-WindowClick 112 136
        Snapshot-Index child
        Send-WindowClick 25 204
        Snapshot-Index labels
        Send-WindowClick 25 239
        Snapshot-Index todos
        Send-WindowClick 25 167
        Snapshot-Index marks
        Send-WindowClick 128 127
        Snapshot-Index folded
        Send-WindowClick 130 91
        Send-ChatText 'RESULT'
        Snapshot-Index matching
        Send-WindowKey 27
        Snapshot-Index cleared
        Send-WindowClick 245 57
        Snapshot-Index opened
        Send-WindowClick 128 129
        Send-WindowClick 128 129
        Snapshot-Index jump
        Send-WindowClick 128 151
        Send-WindowKey 13
        Snapshot-Index entered
        Send-WindowClick 25 130
        Snapshot-Index again
        Send-Drag 292 339 370 339 'cancelled' -Cancel
        Send-Drag 292 339 380 339 'wide'
        Send-WindowClick 25 130
        Snapshot-Index hidden
        Send-WindowClick 25 130
        Snapshot-Index shown
    }
    if($Scene -eq 'print'){
        if($Probe -eq 'keys'){
            Send-WindowKey 113
        }else{
            Send-WindowClick 61 22
            Save-Frame 'file'
            Send-WindowClick 143 261
        }
        Start-Sleep -Milliseconds 1650
        Save-Frame 'print'
        function Show-PrintOption([int]$x,[int]$y,[string]$name){
            Send-WindowClick $x $y
            Start-Sleep -Milliseconds 650
            Save-Frame $name
        }
        Show-PrintOption 663 76 'next'
        Show-PrintOption 544 76 'previous'
        Show-PrintOption 233 310 'multiple'
        Show-PrintOption 345 310 'booklet'
        Show-PrintOption 463 310 'poster'
        Show-PrintOption 125 310 'single'
        Show-PrintOption 329 177 'region'
        Show-PrintOption 82 177 'all'
        Show-PrintOption 120 668 'setup'
        Show-PrintOption 136 112 'a3'
        Show-PrintOption 1045 668 'cancel-setup'
        Show-PrintOption 212 668 'advanced'
        Show-PrintOption 1045 668 'cancel-advanced'
        Show-PrintOption 296 668 'large'
        Show-PrintOption 1105 76 'zoomed'
        Send-WindowKey 27
        Start-Sleep -Milliseconds 750
        Save-Frame 'returned'
        Send-WindowKey 116
        Start-Sleep -Milliseconds 800
        Save-Frame 'refreshed'
        Show-PrintOption 409 366 'actual'
        $pt=New-Object WindowCheck+Rect
        if(![WindowCheck]::ClientToScreen($hwnd,[ref]$pt)){throw 'Missing client origin'}
        $xy=(([int](409*$scale)+$pt.Left) -band 0xffff) -bor (([int](366*$scale)+$pt.Top) -shl 16)
        [void][WindowCheck]::PostMessage($hwnd,0x20a,(120 -shl 16),$xy)
        Start-Sleep -Milliseconds 1100
        Save-Frame 'wheel'
        Send-WindowKey 116
        Start-Sleep -Milliseconds 900
        Save-Frame 'keep'
        Send-WindowKey 27
        Start-Sleep -Milliseconds 520
        Save-Frame 'closed'
    }
    if($Scene -eq 'rail'){
        $orderFile=Join-Path $project '.texeed/sidebar-order.json'
        if(!$Restore){
            Send-Drag 25 97 25 207 'escape' -Cancel
            Send-Pointer 0x200 0 160 320
            Save-Frame 'cancelled'
            if(Test-Path $orderFile){throw "Esc committed a new order"}
            Send-Pointer 0x201 1 25 97
            Send-Pointer 0x200 1 25 210
            Send-Pointer 0x200 1 165 210
            Save-Frame 'outside'
            Send-Pointer 0x202 0 165 210
            Start-Sleep -Milliseconds 260
            Save-Frame 'returned'
            if(Test-Path $orderFile){throw "Drop outside sidebar committed a new order"}
            Send-Drag 25 97 25 61 'moved'
            Send-Pointer 0x200 0 160 320
            Save-Frame 'reordered'
            if(((Get-Content $orderFile -Raw|ConvertFrom-Json) -join '/') -ne 'files/outline/search/bookmarks/labels/todos'){throw "Wrong sidebar order"}
        }else{Save-Frame "entry-$Probe"}
        Send-WindowClick 25 61
        Save-Frame "files-$Probe"
        Send-WindowClick 25 97
        Send-Pointer 0x200 0 480 410
        Save-Frame "outline-$Probe"
    }
    if($Scene -eq 'pan' -and $Probe -eq 'wide'){
        Send-Pointer 0x204 2 920 202
        Send-Pointer 0x201 3 920 202
        Send-Pointer 0x200 3 480 202
        Send-Pointer 0x202 2 480 202
        Send-Pointer 0x205 0 480 202
        Save-Frame 'scrolled'
    }elseif($Scene -eq 'pan'){
        if($Probe -eq 'chat'){
            Send-WindowClick 422 20
            Send-WindowClick 418 57
            Send-ChatText 'pan'
            Send-WindowClick 1152 733
            Start-Sleep -Milliseconds 1750
            $x=630
        }else{$x=937}
        Save-Frame "$Probe-start"
        foreach($dir in 'forward','return'){
            $a=if($dir -eq 'forward'){505}else{233}
            $b=738-$a
            Send-Pointer 0x204 2 $x $a
            Send-Pointer 0x201 3 $x $a
            Send-Pointer 0x200 3 $x $b
            Save-Frame "$Probe-$dir"
            Send-Pointer 0x202 2 $x $b
            Send-Pointer 0x205 0 $x $b
            Save-Frame "$Probe-$dir-idle"
        }
    }
    if($Scene -eq 'pan'){
        $wide=$Probe -eq 'wide'
        if($wide){$x=542}
        $y=if($wide){202}else{293}
        $ax=if($wide){860}else{$x}
        Send-Pointer 0x200 0 $x $y
        Save-Frame "$Probe-beforeMiddle"
        Send-Pointer 0x207 16 $x $y
        Send-Pointer 0x208 0 $x $y
        Save-Frame "$Probe-latched"
        Send-Pointer 0x200 0 ($x+8) ($y+8)
        Save-Frame "$Probe-still"
        Send-Pointer 0x200 0 $ax 526
        Start-Sleep -Milliseconds 910
        Save-Frame "$Probe-moving"
        Send-WindowKey 27
        Save-Frame "$Probe-stopped"
        Send-Pointer 0x200 0 $ax 563
        Save-Frame "$Probe-idle"
        Send-Pointer 0x207 16 $x $y
        Save-Frame "$Probe-held"
        $bx=if($wide){326}else{$x}
        Send-Pointer 0x200 16 $bx 100
        Start-Sleep -Milliseconds 820
        Send-Pointer 0x208 0 $bx 100
        Save-Frame "$Probe-released"
        Send-Pointer 0x200 0 $ax 510
        Save-Frame "$Probe-released-idle"
        Send-Pointer 0x207 16 $x $y
        Send-Pointer 0x208 0 $x $y
        Save-Frame "$Probe-again"
        Send-WindowClick $x $y
        Save-Frame "$Probe-clicked"
        if($Probe -eq 'pdf'){
            Send-Pointer 0x207 16 760 78
            Send-Pointer 0x208 0 760 78
            Save-Frame edge
            $pt=New-Object WindowCheck+Rect
            if(![WindowCheck]::ClientToScreen($hwnd,[ref]$pt)){throw 'Missing client origin'}
            $xy=(([int](920*$scale)+$pt.Left) -band 0xffff) -bor (([int](280*$scale)+$pt.Top) -shl 16)
            [void][WindowCheck]::PostMessage($hwnd,0x20a,(-120 -shl 16),$xy)
            Start-Sleep -Milliseconds 750
            Save-Frame wheeled
        }
    }
    if($Scene -eq 'caret' -and $Probe -in 'emoji','emoji-md'){
        function Assert-Emoji([string]$name,[string]$expected,[string]$prefix,[string]$chosen=''){
            Save-Frame $name
            Send-WindowKey 123
            Copy-Item "$fixture/source.json" "$fixture/$name.json" -Force
            $s=Get-Content "$fixture/$name.json" -Raw|ConvertFrom-Json
            $first=[Text.Encoding]::UTF8.GetByteCount($prefix)
            $last=$first+[Text.Encoding]::UTF8.GetByteCount($chosen)
            if($s.text -cne $expected -or $s.selection.start -ne $first -or $s.selection.end -ne $last){throw "$name expected $first..$last, got $($s|ConvertTo-Json -Compress)"}
        }
        Save-Frame emojis
        Send-WindowClick 445 102
        Send-WindowKey 36
        Send-WindowKey 39
        Assert-Emoji begin $content 'A'
        Send-WindowKey 119
        Assert-Emoji selected $content 'A' '👩🏽‍💻'
        Send-WindowKey 39
        Assert-Emoji next $content 'A👩🏽‍💻'
        Send-WindowKey 8
        Assert-Emoji removed ($content.Remove(1,'👩🏽‍💻'.Length)) 'A'
        Send-WindowKey 116
        Assert-Emoji restoredEmoji $content 'A👩🏽‍💻'
        Send-WindowKey 39
        Send-WindowKey 119
        Assert-Emoji flag $content 'A👩🏽‍💻B' '🇨🇳'
        if($Probe -eq 'emoji-md'){
            Send-WindowClick 782 362
            Save-Frame emojiCell
            Send-WindowKey 36
            Send-WindowKey 39
            Send-WindowKey 119
            Save-Frame selectedCell
            Send-WindowKey 27
            Send-WindowClick 424 241
            Send-WindowKey 36
            Send-WindowKey 39
            Send-WindowKey 119
            Save-Frame selectedCode
        }
        Send-WindowKey 121
        Start-Sleep -Milliseconds 600
        if((Get-Content $file -Raw) -cne $content){throw 'Emoji roundtrip changed the text'}
        $sourceSaved=$true
    }elseif($Scene -eq 'caret'){
        function Show-CodePopup([string]$name){
            Send-Pointer 0x200 0 455 148
            Send-Pointer 0x204 2 455 148
            Send-Pointer 0x205 0 455 148
            Start-Sleep -Milliseconds 410
            Save-Frame $name
        }
        Show-CodePopup 'empty'
        Send-WindowKey 27
        Send-WindowClick 421 92
        Send-ChatText 'AB'
        foreach($n in 1..4){Save-Frame "focus$n"}
        Show-CodePopup 'written'
        Send-WindowClick 502 202
        Save-Frame 'undone'
        Show-CodePopup 'afterUndo'
        Send-WindowClick 502 230
        Save-Frame 'redone'
        Show-CodePopup 'afterRedo'
        Send-WindowClick 502 202
        $sourceSaved=$true
    }
    if($Scene -eq 'sharedinput'){
        function Read-Previews{
            if(Test-Path "$fixture/shared.json"){Remove-Item -LiteralPath "$fixture/shared.json"}
            Send-WindowKey 123
            Get-Content "$fixture/shared.json" -Raw|ConvertFrom-Json
        }
        function Wait-Previews([int]$count,[long]$old,[int]$index=-1){
            foreach($j in 1..35){
                $s=Read-Previews
                if($s.entries.Count -eq $count -and !$s.building -and !$s.dirty -and $s.entries[$index].generation -and $s.entries[$index].generation -ne $old){
                    foreach($t in $s.entries){
                        if(!$t.md -or !$t.tex -or $t.failed){throw "Missing TeX inputs $($s|ConvertTo-Json -Compress)"}
                    }
                    return $s
                }
                Start-Sleep -Milliseconds 460
            }
            throw "Failed to refresh $($s|ConvertTo-Json -Compress)"
        }
        $null=Wait-Previews 1 0
        Send-WindowKey 119
        $both=Wait-Previews 2 0
        Save-Frame 'both'
        foreach($e in @(@(115,'shared.md'),@(113,'piece.tex'))){
            $key,$name=$e
            Send-WindowKey $key
            Start-Sleep -Milliseconds 450
            $before=Read-Previews
            if($before.current -ne $name){throw "Failed to open $name"}
            Send-ChatText 'New'
            $changed=Read-Previews
            foreach($i in 0..1){
                $t=$changed.entries[$i]
                if($t.revision -le $before.entries[$i].revision -or $t.pdf -eq $t.revision){throw "Stale preview accepted $name $($changed|ConvertTo-Json -Compress)"}
            }
            Save-Frame "$name-changed"
            $after=Wait-Previews 2 $before.entries[1].generation
            if($after.entries[1].pdf -ne $after.entries[1].revision -or $after.entries[0].generation -ne $both.entries[0].generation -or (Get-Content "$project/$name" -Raw) -notmatch 'New'){throw "Wrong live target $($after|ConvertTo-Json -Compress)"}
            Save-Frame "$name-refreshed"
        }
        Send-WindowKey 112
        Start-Sleep -Milliseconds 410
        Send-ChatText 'Note'
        Start-Sleep -Milliseconds 2300
        $note=Read-Previews
        if(!$note.dirty -or $note.current -ne 'notes.md' -or $note.building -or ($note.entries|ConvertTo-Json -Compress) -ne ($after.entries|ConvertTo-Json -Compress)){throw "Notes affected compilation $($note|ConvertTo-Json -Compress)"}
        Send-WindowKey 121
        Start-Sleep -Milliseconds 410
        $sourceSaved=$true
        $saved=Read-Previews
        if($saved.dirty -or $saved.building -or (Get-Content "$project/notes.md" -Raw) -notmatch 'NoteStandalone'){throw 'Wrong document saved'}
        Send-WindowClick 812 57
        Save-Frame stale
        $stale=Read-Previews
        if($stale.active -ne 0 -or $stale.previewStatus -notmatch '结果已过期' -or $stale.entries[0].export -notmatch '上次成功版本' -or $stale.entries[1].export -match '上次成功版本'){throw "Stale warning missing $($stale|ConvertTo-Json -Compress)"}
        Send-WindowKey 114
        Start-Sleep -Milliseconds 410
        $jump=Read-Previews
        if($jump.status -notmatch 'Markdown 文档在编辑区实时排版'){throw "SyncTeX ignored the visible Markdown editor $($jump|ConvertTo-Json -Compress)"}
        Send-WindowClick 279 20
        Send-WindowClick 279 57
        $fresh=Wait-Previews 2 $both.entries[0].generation 0
        if($fresh.entries[0].pdf -ne $fresh.entries[0].revision -or $fresh.entries[0].export -match '上次成功版本' -or $fresh.entries[1].generation -ne $after.entries[1].generation){throw 'Wrong manual target'}
        Save-Frame fresh
        if($Probe -eq 'target'){
            Set-Content "$fixture/hold-preview" 'busy'
            try{
                Send-WindowClick 279 20
                Send-WindowClick 279 57
                if(!(Read-Previews).building){throw 'Expected a running compile'}
                Send-WindowClick 944 57
                Save-Frame busySelect
                $busy=Read-Previews
                if(!$busy.building -or $busy.active -ne 0 -or $busy.focused.Preview -ne 0 -or $busy.status -notmatch '完成后切换到所选预览'){throw "Switched during build $($busy|ConvertTo-Json -Compress)"}
                Send-Pointer 0x207 16 812 57
                Send-Pointer 0x208 0 812 57
                Start-Sleep -Milliseconds 400
                $busy=Read-Previews
                if(!$busy.open[0] -or $busy.status -notmatch '请等待编译'){throw "Closed during build $($busy|ConvertTo-Json -Compress)"}
            }finally{Remove-Item -LiteralPath "$fixture/hold-preview"}
            $built=Wait-Previews 2 $fresh.entries[0].generation 0
            if($built.active -ne 1 -or $built.focused.Preview -ne 1 -or $built.status -match '正在编译|请等待编译'){
                throw "Did not resume the queued target $($built|ConvertTo-Json -Compress)"
            }
            Save-Frame switched
            Send-WindowClick 812 57
            Set-Content "$fixture/hold-preview" 'busy'
            try{
                Send-WindowClick 279 20
                Send-WindowClick 279 57
                Send-WindowClick 944 57
                Send-WindowClick 944 57
                if((Read-Previews).status -notmatch '完成后切换'){throw 'Duplicate click lost the request'}
                Send-WindowClick 812 57
                $cancel=Read-Previews
                if(!$cancel.building -or $cancel.status -match '完成后切换'){throw 'Active entry did not cancel the request'}
            }finally{Remove-Item -LiteralPath "$fixture/hold-preview"}
            $built=Wait-Previews 2 $built.entries[0].generation 0
            if($built.active -ne 0 -or $built.focused.Preview -ne 0){throw 'Canceled switch was resumed'}
            Send-WindowKey 113
            $chapter=Read-Previews
            if($chapter.current -ne 'piece.tex' -or $chapter.target -ne 0){throw 'The shared source should initially target first.tex'}
            Send-Pointer 0x204 2 950 56
            Send-Pointer 0x205 0 950 56
            Save-Frame inactiveMenu
            $context=Read-Previews
            if($context.active -ne 0 -or $context.current -ne 'piece.tex'){throw 'Right-click stole the active preview'}
            Send-WindowClick 1010 159
            Save-Frame closeLeft
            $remaining=Read-Previews
            if($remaining.open[0] -or !$remaining.open[1] -or $remaining.active -ne 1 -or $remaining.target -ne 1 -or $remaining.current -ne 'piece.tex' -or $remaining.focused.Source -ne $chapter.focused.Source){
                throw "Wrong scope or active target $($remaining|ConvertTo-Json -Compress)"
            }
            Send-ChatText 'Updated'
            $latest=Wait-Previews 2 $built.entries[1].generation 1
            if($latest.entries[0].generation -ne $built.entries[0].generation -or $latest.entries[1].pdf -ne $latest.entries[1].revision){throw 'The shared source was sent to a closed entry'}
            Save-Frame secondFresh
            Send-Pointer 0x207 16 812 57
            Send-Pointer 0x208 0 812 57
            Start-Sleep -Milliseconds 420
            $none=Read-Previews
            if($none.open -contains $true -or $none.target -ne 1){throw 'Closing the final preview lost its compile target'}
            Save-Frame closedAll
            Send-WindowClick 730 57
            Save-Frame eyeOpen
            $eye=Read-Previews
            if($eye.open[0] -or !$eye.open[1] -or $eye.focused.Preview -ne 1 -or $eye.entries[1].generation -ne $latest.entries[1].generation){
                throw "The closed eye did not restore the remaining PDF $($eye|ConvertTo-Json -Compress)"
            }
            Send-WindowClick 685 56
            Save-Frame pieceActive
            $piece=Read-Previews
            if ($piece.current -ne 'piece.tex' -or $null -eq $piece.focused.Source){throw 'Shared source did not regain focus'}
            Send-WindowClick 703 56
            Save-Frame eyeExisting
            $again=Read-Previews
            if($again.open[0] -or $again.focused.Preview -ne 1 -or $again.building -or $again.entries[1].generation -ne $eye.entries[1].generation){throw "The open eye failed to select the same preview $($again|ConvertTo-Json -Compress)"}
        }
    }
    if($Scene -eq 'replace'){
        function Check-Edit([string]$frame,[string]$text,[int]$start=-1,[int]$end=-1){
            Save-Frame $frame
            Send-WindowKey 123
            Copy-Item "$fixture/source.json" "$fixture/$frame.json" -Force
            $info=Get-Content "$fixture/source.json" -Raw |ConvertFrom-Json
            if($info.text -cne $text -or ($start -ge 0 -and ($info.selection.start -ne $start -or $info.selection.end -ne $end))){throw "$frame text or selection mismatch $(Get-Content "$fixture/source.json" -Raw)"}
            return $info.search
        }
        Send-WindowClick 366 94
        Send-WindowKey 119
        Start-Sleep -Milliseconds 400
        Send-ChatText 'one'
        $found=Check-Edit 'found' $sample 5 8
        if($found.matches -ne 2){throw "Search count $found"}
        Send-WindowKey 13
        $next=Check-Edit 'next' $sample 9 12
        Send-WindowKey 13
        $next=Check-Edit 'wrapped' $sample 5 8
        Send-WindowKey 9
        Send-ChatText 'three'
        Send-Drag 332 178 366 178 'dragged'
        Start-Sleep -Milliseconds 350
        $next=Check-Edit 'other' $sample 0 4
        Send-WindowClick 1075 120
        $next=Check-Edit 'selected' $sample 5 8
        if($next.result.Ok -ne 0){throw "Unexpected modification $next"}
        Send-WindowClick 1075 120
        $next=Check-Edit 'changed' "zero three one`na" 11 14
        if(!$next.focused -or $next.result.Ok -ne 1){throw "Wrong replacement focus $next"}
        Send-WindowKey 116
        $next=Check-Edit 'undo' $sample
        Send-WindowKey 27
        $next=Check-Edit 'closed' $sample
        if($next.open){throw 'Panel did not close'}
        Send-WindowClick 1070 741
        Send-WindowKey 119
        Start-Sleep -Milliseconds 390
        Save-Frame 'regex-entry'
        Send-WindowClick 990 92
        Save-Frame 'regex-active'
        Send-WindowClick 410 93
        Send-WindowKey 120
        Send-ChatText '^|$'
        $next=Check-Edit 'boundaries' $sample
        if(!$next.regex -or $next.matches -ne 4){throw "Expected four boundaries $next"}
        Send-WindowClick 410 120
        Send-WindowKey 120
        Send-ChatText '|'
        Send-WindowClick 1155 120
        $next=Check-Edit 'all' "|zero one one|`n|a|"
        if(!$next.focused -or $next.result.Ok -ne 4){throw "Wrong replace all result $next"}
        Send-WindowKey 116
        $next=Check-Edit 'all-undo' $sample
        Send-WindowKey 117
        $next=Check-Edit 'all-redo' "|zero one one|`n|a|"
        Send-WindowKey 116
        Send-WindowClick 410 93
        Send-WindowKey 120
        Send-ChatText '(?<key>one)'
        Send-WindowClick 410 120
        Send-WindowKey 120
        Send-ChatText '${2147483648}'
        Send-WindowClick 1155 120
        $next=Check-Edit 'invalid' $sample
        if(!$next.result.Err){throw "Invalid expression accepted $next"}
        Send-WindowClick 410 120
        Send-WindowKey 120
        Send-ChatText '\ref{${key}} $$ $1'
        Send-WindowClick 1155 120
        $expected='zero \ref{one} $ one \ref{one} $ one'+"`na"
        $next=Check-Edit 'named' $expected
        if($next.result.Ok -ne 2){throw "Wrong group expansion $next"}
        Send-WindowClick 410 93
        Send-WindowKey 120
        Send-ChatText '(?<=\\ref\{)([^}]+)(?=\})'
        $next=Check-Edit 'context' $expected
        if($next.matches -ne 2){throw "Unexpected context count $next"}
        Send-WindowKey 9
        Send-ChatText '$1-new'
        Send-WindowKey 13
        $before=Get-Content "$fixture/context.json" -Raw|ConvertFrom-Json
        $offset=$before.selection.start
        if($offset -notin @(($expected.IndexOf('{one}')+1),($expected.LastIndexOf('{one}')+1))){throw "Wrong context offset $offset"}
        $updated=$expected.Insert($offset+3,'-new')
        if($next.result.Ok -ne $null){throw 'New query retained the previous status'}
        $next=Check-Edit 'context-one' $updated
        if(!$next.focused -or $next.result.Ok -ne 1){throw "Enter did not replace current $next"}
        Send-WindowKey 116
        $next=Check-Edit 'context-undo' $expected
        Send-WindowKey 27
        Send-WindowKey 121
        if(([IO.File]::ReadAllText($file)).Replace([string][char]13,'') -cne $expected){throw 'Replacement save differs'}
        $sourceSaved=$true
    }
    if($Scene -eq 'popupkeys'){
        function Check-Popup([string]$name){
            Send-WindowKey 123
            $before=Get-Content "$fixture/source.json" -Raw|ConvertFrom-Json
            if($name -eq 'para' -and $before.selection.start -eq $before.selection.end){throw 'Missing selection'}
            Copy-Item "$fixture/source.json" "$fixture/before-$name.json" -Force
            foreach($key in 93,119){
                Send-WindowKey $key
                Start-Sleep -Milliseconds 390
                Save-Frame "$name-$key"
                Send-WindowKey 27
                Start-Sleep -Milliseconds 240
                Send-WindowKey 123
                $after=Get-Content "$fixture/source.json" -Raw|ConvertFrom-Json
                if($before.cursor -ne $after.cursor -or $before.selection.start -ne $after.selection.start -or $before.selection.end -ne $after.selection.end -or $before.text -cne $after.text){throw "Popup $name, key $key changed selection or buffer"}
            }
        }
        Send-Drag 333 108 425 108 para
        Check-Popup 'para'
        Send-WindowClick 416 188
        Save-Frame code
        Check-Popup 'code'
        Send-WindowClick 350 308
        Save-Frame cell
        Check-Popup 'cell'
        Send-WindowKey 118
        Send-WindowClick 438 167
        Save-Frame source
        Check-Popup 'source'
    }
    if($Scene -eq 'tabbar'){
        function Read-Strip([string]$name){
            Start-Sleep -Milliseconds 420
            Save-Frame $name
            Send-WindowKey 123
            $info=Get-Content "$fixture/tabs.json" -Raw|ConvertFrom-Json
            $info|ConvertTo-Json -Depth 6|Set-Content "$fixture/$name.json"
            return $info
        }
        Send-WindowKey 119
        Start-Sleep -Milliseconds 1000
        $far=Read-Strip far
        if($far.items.Count -ne 11 -or !$far.arrows[0] -or $far.arrows[1] -or !$far.items[-1].active){throw 'Last tab was not revealed'}
        foreach($loc in 'title','close'){
            $x=if($loc -eq 'title'){$far.items[-1].x+40}else{$far.items[-1].end-15}
            Send-Pointer 0x200 0 $x 56
            Start-Sleep -Milliseconds 1150
            Save-Frame "hint-$loc"
        }
        Send-WindowClick ($far.x+14) 56
        $back=Read-Strip back
        if([Math]::Abs($far.offset-$back.offset-($far.end-$far.x)*0.65) -gt 1 -or !$back.arrows[1]){throw 'Missing tab scroll to left'}
        Send-WindowClick ($far.end-14) 56
        $next=Read-Strip next
        if([Math]::Abs($far.offset-$next.offset) -gt 1){throw 'Missing tab scroll to right'}
        Send-WindowKey 116
        $first=Read-Strip first
        if(!$first.items[0].active -or $first.arrows[0] -or !$first.arrows[1]){throw 'Ctrl+Tab did not wrap'}
        $pt=New-Object WindowCheck+Rect
        if(![WindowCheck]::ClientToScreen($hwnd,[ref]$pt)){throw 'Missing client origin'}
        Send-Pointer 0x200 0 409 56
        $xy=(([int](409*$scale)+$pt.Left) -band 0xffff) -bor (([int](56*$scale)+$pt.Top) -shl 16)
        [void][WindowCheck]::PostMessage($hwnd,0x20a,(-120 -shl 16),$xy)
        $wheel=Read-Strip wheel
        if([Math]::Abs($wheel.offset-120) -gt 1 -or !$wheel.items[0].active){throw "Unexpected tab wheel $($wheel.offset)"}
        Send-WindowKey 117
        $last=Read-Strip last
        if(!$last.items[-1].active -or $last.arrows[1]){throw 'Ctrl+Shift+Tab did not wrap'}
        $x=[int]($last.items[-1].x+40)
        Send-Pointer 0x200 0 $x 56
        Send-Pointer 0x201 1 $x 56
        Send-Pointer 0x200 1 ($x-20) 56
        Send-Pointer 0x200 1 ($far.x+8) 56
        Start-Sleep -Milliseconds 520
        $held=Read-Strip held
        Send-WindowKey 27
        Send-Pointer 0x202 0 ($far.x+8) 56
        $escaped=Read-Strip escaped
        $stopped=Read-Strip stopped
        if(!$held.drag -or $held.offset -gt $last.offset-72 -or $escaped.drag -or $escaped.offset -ne $stopped.offset -or ($last.items.name -join ',') -cne ($stopped.items.name -join ',')){throw 'Failed edge scroll or Escape'}
    }
    if($Scene -eq 'mixpaste'){
        function Test-WebPaste([string]$name,[string]$expected,[int]$at=-1){
            Save-Frame $name
            Send-WindowKey 123
            $v=Get-Content "$fixture/source.json" -Raw|ConvertFrom-Json
            $v|ConvertTo-Json -Depth 5|Set-Content "$fixture/$name.json"
            if($v.text -cne $expected -or ($at -ge 0 -and ($v.cursor -ne $at -or !$v.caret))){throw "Paste $name at $($v.cursor) expected $at in $($v.text)"}
        }
        function Send-WebPaste([string]$html){
            [IO.File]::WriteAllText("$fixture/grid.html","Version:1.0<!--StartFragment-->$html<!--EndFragment-->")
            Send-WindowKey 119
        }
        $nl=[string][char]10
        $fence=([string][char]96)*3
        Send-WindowClick 411 105
        Send-WindowKey 36
        Send-WindowKey 39
        Test-WebPaste before '甲乙' 3
        Remove-Item -LiteralPath "$fixture/grid.txt"
        Send-WebPaste "<p>保留</p><img src='https://example.invalid/unavailable.png'>"
        Test-WebPaste rejected '甲乙' 3
        $reject=Get-Content "$fixture/rejected.json" -Raw|ConvertFrom-Json
        if($reject.status -notlike '*无法完整粘贴*' -or $reject.dirty){throw 'Invalid HTML must not mutate the document'}
        Set-Content "$fixture/grid.txt" 'fallback'
        Send-WebPaste "<pre><code class='language-rust'><span>fn</span> main() {<br>    hello();<br>}</code></pre>"
        $expected=@('甲乙','',($fence+'rust'),'fn main() {','    hello();','}',$fence) -join $nl
        Test-WebPaste code $expected 3
        Send-WindowKey 116
        Test-WebPaste undo '甲乙'
        Send-WindowKey 117
        Test-WebPaste redo $expected 3
        Send-ChatText 'Z'
        Test-WebPaste continue ('甲Z'+$expected.Substring(1)) 4
        Send-WindowKey 116
        Test-WebPaste aftertyping $expected 3
        Send-WindowKey 116
        Test-WebPaste reverted '甲乙' 3
        Send-WindowKey 120
        Send-WebPaste "<h2>小节</h2><blockquote>见 <a href='demo.md'>说明</a></blockquote><ol><li>打开<ul><li>编辑</li></ul></li><li><b>保存</b></li></ol>"
        $article=@('## 小节','','> 见 [说明](demo.md)','','1. 打开','   - 编辑','2. **保存**') -join $nl
        Test-WebPaste article $article ([Text.Encoding]::UTF8.GetByteCount($article))
        Send-WindowKey 116
        Test-WebPaste selection '甲乙'
        $range=Get-Content "$fixture/selection.json" -Raw|ConvertFrom-Json
        if($range.selection.start -ne 0 -or $range.selection.end -ne 6){throw 'Undo lost selected text'}
        Send-WindowKey 117
        Test-WebPaste restored $article ([Text.Encoding]::UTF8.GetByteCount($article))
        Send-WindowKey 121
        Start-Sleep -Milliseconds 700
        if([IO.File]::ReadAllText($file).Replace([string][char]13,'') -cne $article){throw 'Web paste changed on save'}
        $sourceSaved=$true
    }
    if($Scene -eq 'flow' -and $Probe -in 'exit','listquote','listblocks','listlayout'){
        function Read-ListState {
            $response=Join-Path $fixture 'source.json'
            if(Test-Path -LiteralPath $response){Remove-Item -LiteralPath $response}
            Send-WindowKey 123
            # F12 publishes a new snapshot by renaming a fully written file.
            $clock=[Diagnostics.Stopwatch]::StartNew()
            while(!(Test-Path -LiteralPath $response)){
                if($clock.ElapsedMilliseconds -gt 4000){throw "Missing $Probe editor snapshot"}
                Start-Sleep -Milliseconds 20
            }
            Get-Content -LiteralPath $response -Raw | ConvertFrom-Json
        }
        if($Probe -eq 'exit'){. "$PSScriptRoot/list-exit-test.ps1"}
        elseif($Probe -eq 'listlayout'){. "$PSScriptRoot/list-layout-test.ps1"}
        elseif($Probe -eq 'listblocks'){. "$PSScriptRoot/list-block-test.ps1"}
        else{. "$PSScriptRoot/list-quote-test.ps1"}
    }elseif($Scene -eq 'flow'){
        function Test-Flow([string]$name,[string]$start,[string]$end){
            Save-Frame $name
            Send-WindowKey 123
            $v=Get-Content "$fixture/source.json" -Raw|ConvertFrom-Json
            $v|ConvertTo-Json -Depth 5|Set-Content "$fixture/$name.json"
            $want=[Text.Encoding]::UTF8.GetByteCount($start)
            if($v.text -cne ($start+$end) -or $v.cursor -ne $want -or !$v.caret){throw "Flow $name at $($v.cursor) expected $want in $($v.text)"}
            if($name -in 'home','split'){return $v.caret[0]}
        }
        Send-WindowClick 487 191
        Send-WindowKey 35
        Send-WindowKey 36
        $left=Test-Flow home $head ($last+$tail)
        Send-WindowKey 35
        Send-WindowKey 119
        $soft=$head+$last+$nl+(' '*9)
        $x=Test-Flow split $soft $tail
        if([Math]::Abs($x-$left) -gt .5){throw "Shift+Enter moved first column $left to $x"}
        Send-ChatText '甲'
        Test-Flow typed ($soft+'甲') $tail
        Send-WindowKey 116
        Test-Flow untyped $soft $tail
        Send-WindowKey 116
        Test-Flow undo ($head+$last) $tail
        Send-WindowKey 117
        Test-Flow redo $soft $tail
        Send-WindowKey 8
        Test-Flow back ($head+$last) $tail
        Send-WindowKey 119
        Send-ChatText 'Z'
        Send-WindowKey 13
        $peer=$soft+'Z'+$nl+'       - [ ] '
        Test-Flow peer $peer $tail
        Send-WindowKey 116
        Send-WindowKey 116
        Send-WindowKey 116
        Test-Flow reset ($head+$last) $tail
        Send-WindowClick 382 242
        Send-WindowKey 36
        Send-WindowKey 39
        Send-WindowKey 13
        $quotes=$head+$last+$nl+$nl+'> > 甲'+$nl+'> >'+$nl+'> > '
        $rest=$tail.Substring($tail.IndexOf('乙'))
        Test-Flow quote $quotes $rest
        Send-WindowKey 8
        Test-Flow outer ($quotes.Substring(0,$quotes.Length-2)) $rest
        Send-WindowKey 116
        Send-WindowKey 116
        Send-WindowClick 399 319
        Send-WindowKey 35
        Send-WindowKey 9
        $indented=$base.Replace('11. 子项','    1. 子项').Replace('    - 孙项','       - 孙项')
        $cut=$indented.IndexOf('子项')+2
        Test-Flow indent $indented.Substring(0,$cut) $indented.Substring($cut)
        Send-WindowKey 115
        $cut=$base.IndexOf('子项')+2
        Test-Flow outdent $base.Substring(0,$cut) $base.Substring($cut)
        Send-WindowClick 350 400
        Send-WindowKey 35
        Send-WindowKey 119
        Test-Flow plain ($base+$nl) ''
        Send-ChatText '- 结尾'
        Send-WindowKey 13
        Send-WindowKey 13
        Test-Flow exit ($base+$nl+'- 结尾'+$nl) ''
        Send-ChatText '后文'
        $final=$base+$nl+'- 结尾'+$nl+$nl+'后文'
        Test-Flow after $final ''
        Send-WindowKey 121
        Start-Sleep -Milliseconds 650
        if([IO.File]::ReadAllText($file) -cne $final){throw 'Incorrectly saved list'}
        $sourceSaved=$true
    }
    if($Scene -eq 'gaps'){
        function Test-Gap([string]$name,[int]$at,[string]$want=$base){
            Save-Frame $name
            Send-WindowKey 123
            $v=Get-Content "$fixture/source.json" -Raw|ConvertFrom-Json
            $v|ConvertTo-Json -Depth 5|Set-Content "$fixture/$name.json"
            if($v.text -cne $want -or $at -ne $v.cursor){throw "Gap $name at $($v.cursor) expected $at in $($v.text)"}
        }
        Send-WindowClick 349 111
        Send-WindowKey 35
        Send-WindowKey 39
        Test-Gap first 5
        Send-WindowKey 39
        Test-Gap second 6
        Send-WindowKey 118
        Test-Gap source 6
        Send-WindowKey 39
        Test-Gap last 7
        Send-WindowKey 118
        Test-Gap snap 8
        Send-WindowKey 37
        Test-Gap backwards 6
        Send-WindowClick 351 161
        Test-Gap click 5
        Send-ChatText '新'
        Test-Gap typing 8 ('甲'+$nl+$nl+'新'+$nl*3+$base.Substring(6))
        Send-WindowKey 116
        Send-WindowClick 349 111
        Send-WindowKey 35
        Send-WindowKey 46
        Test-Gap delete 3 ('甲'+$nl*4+$base.Substring(6))
        Send-WindowKey 46
        Test-Gap single 3 ('甲'+$nl*2+$base.Substring(6))
        Send-WindowKey 13
        Test-Gap created 5 ('甲'+$nl*4+$base.Substring(6))
        Send-WindowKey 8
        Test-Gap removed 3 ('甲'+$nl*2+$base.Substring(6))
        Send-WindowKey 46
        $joined='甲'+$base.Substring(6)
        Test-Gap joined 3 $joined
        Send-WindowClick 395 215
        Send-WindowKey 35
        Send-WindowKey 46
        $tasks=$joined.Replace(('导读'+$nl+'- [ ] 下文'),'导读下文')
        Test-Gap tasks ([Text.Encoding]::UTF8.GetByteCount($tasks.Split('下文')[0])) $tasks
        Send-WindowClick 379 263
        Send-WindowKey 35
        Send-WindowKey 37
        Send-WindowKey 37
        Send-WindowKey 9
        $final=$tasks.Replace('abc',('ab'+[string][char]9+'c'))
        Test-Gap math ([Text.Encoding]::UTF8.GetByteCount($final)-2) $final
        Send-WindowKey 121
        Start-Sleep -Milliseconds 650
        if([IO.File]::ReadAllText($file) -cne $final.Replace($nl,[Environment]::NewLine)){throw 'Saved source lost CRLF'}
        $sourceSaved=$true
    }
    if($Scene -eq 'prose'){
        function Test-Prose([string]$name,[string]$want,[string]$left){
            Save-Frame $name
            Send-WindowKey 123
            $v=Get-Content "$fixture/source.json" -Raw|ConvertFrom-Json
            $v|ConvertTo-Json -Depth 5|Set-Content "$fixture/$name.json"
            if($v.text -cne $want -or ($left -and $v.cursor -ne [Text.Encoding]::UTF8.GetByteCount($left))){throw "Bad source at $name. $($v.text) at $($v.cursor)"}
        }
        Send-WindowClick 349 111
        Send-WindowKey 35
        Send-ChatText '('
        Test-Prose paired $base.Replace('第一段','第一段()') '第一段('
        Send-WindowKey 8
        Test-Prose empty $base '第一段'
        $first='第一段((x)) [x](x)'
        Send-ChatText '((x)) [x](x)'
        Test-Prose rapid ($first+$second+$third) $first
        Send-WindowClick 351 162
        Send-WindowKey 35
        Send-WindowKey 115
        Send-WindowKey 115
        Send-ChatText '['
        $prefix=$first+$nl+$nl
        Test-Prose wrapped ($prefix+'[链接]'+$nl+$nl+$third) ($prefix+'[')
        Send-WindowKey 116
        Test-Prose back ($first+$second+$third)
        Send-WindowClick 351 162
        Send-WindowKey 35
        Send-WindowKey 115
        Send-WindowKey 115
        Send-WindowKey 119
        $suffix=$nl+$nl+$third
        Test-Prose link ($prefix+'[链接]()'+$suffix) ($prefix+'[链接](')
        Send-ChatText 'note.md'
        Test-Prose address ($prefix+'[链接](note.md)'+$suffix) ($prefix+'[链接](note.md')
        Send-WindowKey 36
        Send-WindowKey 39
        Send-WindowKey 39
        Send-WindowKey 13
        $parts=$prefix+'[链](note.md)'+$nl+$nl+'[接](note.md)'
        Test-Prose separate ($parts+$suffix) ($prefix+'[链](note.md)'+$nl+$nl+'[')
        Send-WindowClick 351 265
        Send-WindowKey 36
        foreach($j in 1..6){Send-WindowKey 39}
        Send-WindowKey 13
        $left=$parts+$nl+$nl+'行内 '+$ticks+'be'+$ticks+$nl+$nl+$ticks
        $final=$left+'ta'+$ticks+' 和其他内容'
        Test-Prose inline $final $left
        Send-WindowKey 121
        Start-Sleep -Milliseconds 500
        if([IO.File]::ReadAllText($file).Replace([string][char]13,'') -cne $final){throw 'Saved source differs'}
        $sourceSaved=$true
    }
    if($Scene -eq 'ink' -and $Probe -eq 'keys'){
        function Test-Ink([string]$name,[string]$expected){
            Save-Frame $name
            Send-WindowKey 123
            $v=Get-Content "$fixture/source.json" -Raw|ConvertFrom-Json
            $v | ConvertTo-Json -Depth 4 |Set-Content "$fixture/$name.json"
            if($v.text -cne $expected){throw "Unexpected code before $name. $($v.text)"}
            $v
        }
        Send-WindowClick 425 139
        Send-WindowKey 36
        Send-WindowKey 113
        $selected=Test-Ink tab $source
        if($selected.selection.start -ne 5 -or $selected.selection.end -ne 6){throw "Selected more than one tab. $($selected.selection)"}
        Send-ChatText ' '
        $null=Test-Ink space $source.Replace($tab+'int',' int')
        Send-WindowKey 116
        $null=Test-Ink restored $source
        Send-WindowClick 415 111
        Send-WindowKey 35
        Send-WindowKey 8
        Send-ChatText 'text'
        $null=Test-Ink plain $source.Replace('~~~c','~~~text')
        Send-WindowKey 121
        Start-Sleep -Milliseconds 500
        if([IO.File]::ReadAllText($file).Replace([string][char]13,'') -cne $source.Replace('~~~c','~~~text')){throw 'Code language save failed'}
        $sourceSaved=$true
    }
    if($Scene -eq 'manual'){
        Send-WindowClick 350 160
        Send-WindowKey 35
        Send-WindowKey 8
        Send-ChatText '~~~js'
        Save-Frame 'opening'
        Send-WindowClick 368 211
        Save-Frame 'before'
        Send-WindowKey 123
        $draft=Get-Content "$fixture/source.json" -Raw|ConvertFrom-Json
        if($draft.text -cne $source.Replace($nl+'x'+$nl,$nl+'~~~js'+$nl) -or $draft.cursor -ne [Text.Encoding]::UTF8.GetByteCount('上文'+$nl+$nl+'~~~js'+$nl+'manual'+$nl)){throw "Missing closing slot $($draft.text) $($draft.cursor)"}
        Send-ChatText '~~~'
        Save-Frame 'paired'
        Send-WindowKey 123
        $closed=Get-Content "$fixture/source.json" -Raw|ConvertFrom-Json
        if($closed.text -cne $draft.text.Replace('manual'+$nl,'manual'+$nl+'~~~')){throw "Unexpected closer $($closed.text)"}
        Send-WindowKey 116
        Save-Frame 'reopened'
        Send-WindowKey 123
        $again=Get-Content "$fixture/source.json" -Raw|ConvertFrom-Json
        if($again.text -cne $draft.text){throw 'Manual closer undo'}
        Send-WindowKey 121
        Start-Sleep -Milliseconds 500
        if([IO.File]::ReadAllText($file).Replace([string][char]13,'') -cne $draft.text){throw 'Unclosed source was not saved exactly'}
        $sourceSaved=$true
    }
    if($Scene -eq 'edges'){
        function Test-Edge([string]$name,[string]$want){
            Save-Frame $name
            Send-WindowKey 123
            $value=Get-Content "$fixture/source.json" -Raw|ConvertFrom-Json
            $value|ConvertTo-Json -Depth 5|Set-Content "$fixture/$name.json"
            if($value.text -cne $want){throw "Wrong edge source for $name. $($value.text)"}
        }
        Send-WindowClick 408 157
        Send-Pointer 0x204 2 408 157
        Send-Pointer 0x205 0 408 157
        Save-Frame 'menu'
        Send-WindowKey 35
        Send-WindowKey 13
        $formatted=$source.Replace('return','    return')
        Test-Edge 'formatted' $formatted
        Send-WindowKey 116
        Test-Edge 'undo' $source
        foreach($vk in 37,38,39,40,27){
            $up=$vk -in 37,38
            if($up){
                Send-WindowClick 402 111
                Send-WindowKey 36
            }else{
                Send-WindowClick 389 207
                Send-WindowKey 35
            }
            Send-WindowKey $vk
            Test-Edge "edge$vk" $source
            $expected=if($up){'正文'+$nl+$nl+$source}else{$source+$nl+$nl+'正文'}
            Send-ChatText '正文'
            Test-Edge "typed$vk" $expected
            Send-WindowKey 116
            Test-Edge "undo$vk" $source
        }
        $sourceSaved=$true
    }
    if($Scene -eq 'fences'){
        function Get-FenceState([string]$name,[string]$want){
            Save-Frame $name
            Send-WindowKey 123
            $value=Get-Content "$fixture/source.json" -Raw|ConvertFrom-Json
            $value|ConvertTo-Json -Depth 6|Set-Content "$fixture/$name.json"
            if($value.text -cne $want){throw "Wrong fence source at $name. $($value.text)"}
            $value
        }
        Send-WindowClick 350 160
        Send-WindowKey 36
        Send-ChatText ($marker+'js')
        $draft=$prefix+$marker+'js'+$rest
        $draftState=Get-FenceState 'draft' $draft
        Send-WindowKey 38
        Send-WindowKey 40
        Start-Sleep -Milliseconds 320
        Send-WindowKey 36
        for($i=0;$i -lt $marker.Length+2;$i++){Send-WindowKey 39}
        $moved=Get-FenceState 'back' $draft
        if($moved.cursor -ne $draftState.cursor){throw "Caret did not return. $($moved.cursor) $($draftState.cursor)"}
        Send-WindowKey 13
        $opening=$prefix+$marker+'js'+$nl
        $ending=$nl+$marker+$nl+$rest
        $inside=Get-FenceState 'created' ($opening+$ending)
        if($inside.cursor -ne [Text.Encoding]::UTF8.GetByteCount($opening)){throw 'Caret outside new fence'}
        Send-WindowKey 116
        $null=Get-FenceState 'undo' $draft
        Send-WindowKey 117
        $null=Get-FenceState 'redo' ($opening+$ending)
        Send-WindowKey 116
        Send-WindowKey 13
        $null=Get-FenceState 'again' ($opening+$ending)
        Send-ChatText 'call([字])'
        $call=Get-FenceState 'call' ($opening+'call([字])'+$ending)
        if($call.cursor -ne [Text.Encoding]::UTF8.GetByteCount($opening+'call([字])')){throw 'Skipped closer caret'}
        Send-WindowKey 116
        $null=Get-FenceState 'inner' ($opening+'call([])'+$ending)
        Send-WindowKey 117
        Send-WindowKey 120
        $selected=Get-FenceState 'selected' ($opening+'call([字])'+$ending)
        if($selected.selection.start -ne $inside.cursor -or $selected.selection.end -ne $call.cursor){throw "Whole body selection failed $($selected.selection)"}
        Send-ChatText 'function f() {'
        $null=Get-FenceState 'pair' ($opening+'function f() {}'+$ending)
        Send-WindowKey 8
        $null=Get-FenceState 'erased' ($opening+'function f() '+$ending)
        Send-ChatText '{'
        Send-WindowKey 13
        $body='function f() {'+$nl+'    '+$nl+'}'
        $indent=Get-FenceState 'indent' ($opening+$body+$ending)
        if($indent.cursor -ne [Text.Encoding]::UTF8.GetByteCount($opening+$body)-2){throw "Bad indentation caret"}
        Send-ChatText 'return 3;'
        $saved=$opening+$body.Replace('    ','    return 3;')+$ending
        $null=Get-FenceState 'typed' $saved
        Send-WindowKey 120
        $wide='START'+('0123456789'*17)+'END'
        Send-ChatText $wide
        Start-Sleep -Milliseconds 700
        $null=Get-FenceState 'wide' ($opening+$wide+$ending)
        Send-WindowKey 36
        Start-Sleep -Milliseconds 600
        Save-Frame 'home'
        Send-Drag 600 210 1080 210 'dragged'
        Save-Frame 'afterDrag'
        Send-WindowKey 116
        $null=Get-FenceState 'returned' $saved
        Send-Pointer 0x204 2 435 211
        Send-Pointer 0x205 0 435 211
        Save-Frame 'menu'
        Send-WindowKey 36
        foreach($step in 1..5){Send-WindowKey 40}
        Save-Frame 'choice'
        Send-WindowKey 27
        Save-Frame 'closed'
        Send-WindowKey 121
        Start-Sleep -Milliseconds 550
        if([IO.File]::ReadAllText($file).Replace([string][char]13,'') -cne $saved){throw 'Saved fence differs'}
        $sourceSaved=$true
        Send-Pointer 0x204 2 435 211
        Send-Pointer 0x205 0 435 211
        Start-Sleep -Milliseconds 420
        Send-WindowKey 36
        foreach($step in 1..7){Send-WindowKey 40}
        Send-WindowKey 13
        $all=Get-FenceState 'withMarkers' $saved
        if($all.selection.start -ne [Text.Encoding]::UTF8.GetByteCount($prefix) -or $all.selection.end -ne [Text.Encoding]::UTF8.GetByteCount($opening+$body.Replace('    ','    return 3;')+$nl+$marker)){throw 'Wrong selection including fences'}
    }
    if($Scene -eq 'code'){
        $unchanged=[IO.File]::ReadAllText($file).Replace([string][char]13,'')
        Send-WindowKey 123
        $panOrigin=Get-Content "$fixture/source.json" -Raw|ConvertFrom-Json
        Send-Pointer 0x201 1 525 532
        Send-Pointer 0x204 3 525 532
        Send-Pointer 0x200 3 525 348
        Save-Frame 'pan'
        Send-Pointer 0x205 1 525 348
        Send-Pointer 0x202 0 525 348
        Save-Frame 'idle'
        Send-Pointer 0x204 2 525 348
        Send-Pointer 0x201 3 525 348
        Send-Pointer 0x200 3 525 532
        Send-Pointer 0x202 2 525 532
        Send-Pointer 0x205 0 525 532
        Save-Frame 'at-top'
        Send-WindowKey 123
        $afterPan=Get-Content "$fixture/source.json" -Raw|ConvertFrom-Json
        if($panOrigin.cursor -ne $afterPan.cursor -or $panOrigin.text -ne $afterPan.text){throw 'Pan altered the selection or document'}
        Send-WindowClick 416 199
        Send-WindowKey 123
        $beforeFence=Get-Content "$fixture/source.json" -Raw|ConvertFrom-Json
        Save-Frame 'beside'
        if($beforeFence.text -ne $unchanged){throw 'Moving beside a code fence changed the buffer'}
        Send-ChatText '插段'
        Send-WindowKey 123
        $typedFence=(Get-Content "$fixture/source.json" -Raw|ConvertFrom-Json).text
        Save-Frame 'paragraph'
        $lf=[string][char]10
        if(!$typedFence.Contains("起点。$($lf)$($lf)插段$lf$lf")){throw "Bad code gap $($typedFence.Substring(0,60))"}
        Send-WindowKey 116
        Send-WindowKey 123
        if((Get-Content "$fixture/source.json" -Raw|ConvertFrom-Json).text -ne $unchanged){throw 'Undo did not restore the source gaps'}
        Send-Pointer 0x200 0 582 403
        Send-WindowKey 119
        Save-Frame 'middle'
        Send-WindowClick 615 403
        Save-Frame 'point'
        Send-ChatText 'typed'
        Save-Frame 'typed'
        Send-WindowKey 123
        Send-WindowKey 121
        Send-WindowKey 119
        Save-Frame 'lower'
        Send-WindowKey 119
        Save-Frame 'last'
    }
    if($Scene -eq 'celltools'){
        Send-WindowClick 350 201
        Send-WindowClick 1116 132
        Save-Frame more
        Send-WindowKey 35
        Send-WindowKey 38
        Save-Frame format
        Send-WindowKey 13
        Start-Sleep -Milliseconds 520
        Save-Frame formatted
        Send-Pointer 0x204 2 355 196
        Send-Pointer 0x205 0 355 196
        Save-Frame menu
        Send-WindowKey 36
        # The first two actions annotate a cell and the whole table. With
        # no selection the next enabled text command is paste.
        foreach($step in 1..3){Send-WindowKey 40}
        Save-Frame above
        Send-WindowKey 13
        Start-Sleep -Milliseconds 500
        Save-Frame inserted
        Send-WindowClick 355 197
        Send-WindowClick 346 132
        Save-Frame resize
        Send-ChatText '2'
        Save-Frame warning
        Send-WindowKey 13
        Start-Sleep -Milliseconds 710
        Save-Frame resized
        [void][WindowCheck]::PostMessage($hwnd,0x10,0,0)
        Start-Sleep -Milliseconds 640
        Save-Frame saving
        Send-WindowClick 767 163
        Start-Sleep -Milliseconds 400
        $sourceSaved=$true
        $want=@('第一段','','| 城市 | 春 |','| :--- | ---: |','|  |  |','| 北京 | 1 |','| 西安 | 3 |','| 上海 | 5 |')+$original[7..15]
        if(((Get-Content $file) -join '|') -cne ($want -join '|')){throw 'Resize or row insertion changed unexpected fields'}
    }
    if($Scene -eq 'spanselect'){
        function Get-Span([string]$name){
            Save-Frame $name
            Send-WindowKey 123
            $value=Get-Content "$fixture/source.json" -Raw|ConvertFrom-Json
            $value|ConvertTo-Json|Set-Content "$fixture/$name.json"
            $value
        }
        function Assert-SpanCopy([string]$expected){
            Set-Content "$fixture/grid.txt" "unset"
            Send-WindowKey 114
            $got=Get-Content "$fixture/grid.txt" -Raw
            if($got -cne $expected){throw "Expected '$expected' got '$got'"}
        }
        function Assert-SpanText([string]$name,[string]$wanted){
            $value=Get-Span $name
            if($value.text -cne $wanted){throw "$name expected '$wanted' got '$($value.text)'"}
        }
        if($Restore){
            Assert-SpanText reopened 'Intr合nd'
            $sourceSaved=$true
        }else{
        Assert-SpanText original $original
        Send-Drag 364 100 632 161 first
        Assert-SpanCopy "o`r`nHead1`tH"
        Send-WindowKey 46
        Assert-SpanText deleted ($original.Replace('Intro','Intr').Replace('Head1 | Head2',' | ead2'))
        Send-WindowKey 116
        Assert-SpanText undo $original
        Send-Drag 344 254 933 198 back
        Assert-SpanCopy "nine`r`nE"
        Send-ChatText '乙'
        Assert-SpanText typed ($original.Replace('India nine','India 乙').Replace('End','nd'))
        Send-WindowKey 116
        Assert-SpanText undoTyped $original
        Send-WindowClick 357 100
        Send-WindowKey 35
        Send-WindowKey 113
        Send-WindowKey 113
        Assert-SpanCopy "`r`nH"
        Save-Frame shifted
        Send-WindowKey 115
        Send-WindowKey 115
        $f=Get-Span shrunk
        if($f.cursor -ne 5 -or $f.selection.start -ne 5){throw 'Failed to retract preceding paragraph'}
        Send-WindowClick 344 254
        Send-WindowKey 115
        Send-WindowKey 115
        Assert-SpanCopy "India nine`r`nE"
        Send-WindowKey 115
        Send-WindowKey 126
        Assert-SpanCopy "eight`tIndia nine`r`nE"
        Save-Frame words
        Set-Content "$fixture/grid.txt" 'unset'
        Send-WindowKey 128
        Assert-SpanText cut ($original.Replace('Hotel eight | India nine','Hotel  | ').Replace('End','nd'))
        if((Get-Content "$fixture/grid.txt" -Raw) -cne "eight`tIndia nine`r`nE"){throw 'Wrong clipped fields'}
        Send-WindowKey 116
        Assert-SpanText uncut $original
        Send-Drag 632 161 364 100 outOfHeader
        Assert-SpanCopy "o`r`nHead1`tH"
        Send-Drag 933 198 344 254 outOfLast
        Assert-SpanCopy "nine`r`nE"
        Send-WindowClick 357 100
        Send-WindowKey 35
        Send-WindowKey 125
        $v=Get-Span vertical
        Send-WindowKey 125
        Assert-SpanCopy "`r`nHead1`t"
        Send-WindowKey 124
        $r=Get-Span retracted
        if($v.cursor -le 10 -or $v.cursor -ne $r.cursor){throw "Vertical reversal at $($v.cursor) to $($r.cursor)"}
        Send-WindowKey 124
        $r=Get-Span outside
        if($r.cursor -ne 5 -or $r.selection.start -ne 5){throw 'Vertical retraction missed prose anchor'}
        Send-Drag 344 254 364 100 backwards
        $full="o`r`nHead1`tHead2`tHead3`r`nGolf seven`tHotel eight`tIndia nine`r`nE"
        Assert-SpanCopy $full
        Set-Content "$fixture/grid.txt" "甲`r`n乙" -NoNewline
        Send-WindowKey 119
        Assert-SpanText multiline "Intr甲`n乙nd"
        Send-WindowKey 116
        Assert-SpanText restored $original
        Send-Drag 364 100 344 254 whole
        Assert-SpanCopy $full
        Send-ChatText '合'
        Assert-SpanText finished 'Intr合nd'
        Send-WindowKey 121
        Start-Sleep -Milliseconds 670
        if((Get-Content $file -Raw) -cne 'Intr合nd'){throw 'Wrong saved document'}
        $sourceSaved=$true
        }
    }
    if($Scene -eq 'cells'){
        if($Probe -eq 'keys'){
            function Get-TableSource([string]$name){
                Save-Frame $name
                Send-WindowKey 123
                $value=Get-Content "$fixture/source.json" -Raw|ConvertFrom-Json
                $value|ConvertTo-Json|Set-Content "$fixture/$name.json"
                $value.text
            }
            Send-Drag 340 199 1110 199 selected
            Send-WindowKey 114
            if((Get-Content "$fixture/grid.txt" -Raw) -cne "北京`t1`t2" -or !(Get-Content "$fixture/grid.html" -Raw).Contains('<table>')){throw 'Cross-cell text or HTML missing'}
            Send-Drag 1110 237 340 237 destination
            Send-WindowKey 119
            $pasted=Get-TableSource pasted
            Send-WindowKey 116
            $before=Get-TableSource before
            if(!$pasted.Contains("| 北京 | 1 | 2 |`n| 北京 | 1 | 2 |") -or $before -cne ($original -join "`n")+"`n"){throw "Grid paste failed $pasted $before"}
            Send-Drag 340 199 1110 199 formatting
            Send-WindowKey 112
            $bold=Get-TableSource bold
            Send-WindowKey 112
            $plain=Get-TableSource plain
            Send-Drag 340 199 1110 199 replace
            Send-ChatText '中'
            $changed=Get-TableSource changed
            Send-WindowKey 116
            $undo=Get-TableSource original
            Send-Drag 1110 199 340 199 reverse
            Send-WindowKey 46
            $deleted=Get-TableSource cleared
            Send-WindowKey 116
            $back=Get-TableSource back
            Send-WindowClick 356 197
            Send-WindowKey 35
            Send-WindowKey 113
            Send-WindowKey 113
            $key=Get-TableSource keyboard
            Send-WindowKey 27
            Send-WindowClick 356 197
            Send-WindowKey 35
            Send-WindowKey 122
            Send-ChatText '乙'
            $split=Get-TableSource breakTag
            Send-WindowKey 116
            Send-WindowKey 116
            Save-Frame unbroken
            if(!$bold.Contains('| **北京** | **1** | **2** |') -or $plain -cne ($original -join "`n")+"`n"){throw "Format cells failed. $bold $plain"}
            if(!$changed.Contains('| 中 |  |  |') -or $undo -cne $plain -or !$deleted.Contains('|  |  |  |') -or $back -cne $plain){throw "Selection damaged table. $changed $undo $deleted $back"}
            if(!$split.Contains('| 北京<br />乙 |')){throw "Wrong table break $split"}
            $sel=(Get-Content "$fixture/keyboard.json" -Raw|ConvertFrom-Json).selection
            if($sel.end - $sel.start -ne 4){throw "Wrong selection $sel"}
        }
        Send-WindowClick 355 196
        Save-Frame tools
        Send-Pointer 0x204 2 355 196
        Send-Pointer 0x205 0 355 196
        Save-Frame menu
        Send-WindowKey 27
        Save-Frame dismissed
        Send-WindowClick 355 196
        Send-WindowClick 402 132
        Save-Frame centered
        Send-WindowClick 346 132
        Save-Frame resize
        Send-WindowKey 27
        Start-Sleep -Milliseconds 320
        Start-Sleep -Milliseconds 900
        Save-Frame afterDialog
        Send-Drag 330 198 372 273 row
        Send-Drag 362 148 951 173 column
        Send-WindowClick 362 199
        Send-Drag 458 132 440 501 cancelled -Cancel
        Send-Drag 458 132 440 94 moved
        if($Probe -eq 'keys'){
            Send-WindowKey 123
            $after=Get-Content "$fixture/source.json" -Raw|ConvertFrom-Json
            if(!$after.text.StartsWith('| 春 | 秋 | 城市 |')){throw 'Table move missing'}
            Send-WindowKey 121
            Start-Sleep -Milliseconds 670
            $sourceSaved=$true
        }else{
            [void][WindowCheck]::PostMessage($hwnd,0x10,0,0)
            Start-Sleep -Milliseconds 640
            Save-Frame saving
            Send-WindowClick 767 163
            Start-Sleep -Milliseconds 400
            $sourceSaved=$true
        }
        $want=@('| 春 | 秋 | 城市 |','| ---: | :---: | :---: |','| 3 | 4 | 西安 |','| 5 | 6 | 上海 |','| 1 | 2 | 北京 |','','第一段','')+$original[8..15]
        $got=Get-Content $file
        if(($want -join '|') -cne ($got -join '|')){throw "Table move failed. $got"}
    }
    if($Scene -eq 'table'){
        Send-WindowClick 365 106
        Send-WindowKey 114
        Save-Frame 'picker'
        Send-WindowKey 27
        Send-WindowKey 123
        if((Get-Content "$fixture/source.json" -Raw|ConvertFrom-Json).text -ne ''){throw 'Cancel inserted a table'}
        Send-WindowClick 365 106
        Send-WindowKey 114
        Send-Pointer 0x200 0 530 248
        Save-Frame 'size'
        if($Probe -eq 'grid'){Send-WindowClick 530 248}else{Send-WindowKey 13}
        Save-Frame 'inserted'
        Send-ChatText '表头'
        Send-WindowKey 9
        Send-ChatText '值'
        Send-WindowKey 115
        Send-WindowKey 35
        Send-ChatText '标题'
        Save-Frame 'previous'
        Send-WindowKey 116
        Save-Frame 'undo'
        Send-WindowKey 123
        $undo=(Get-Content "$fixture/source.json" -Raw|ConvertFrom-Json).text
        Send-WindowKey 117
        Save-Frame 'redo'
        if($Probe -ne 'grid'){
            Send-WindowKey 124
            Send-ChatText '标题'
            Save-Frame 'find'
            Send-WindowKey 13
            Send-WindowKey 27
            Send-WindowKey 125
            Save-Frame 'replace'
            Send-WindowClick 410 120
            Send-ChatText '名称'
            Send-WindowClick 1075 120
            Save-Frame 'replaced'
            Send-WindowKey 123
            $replaced=(Get-Content "$fixture/source.json" -Raw|ConvertFrom-Json).text
            if(!$replaced.Contains('表头名称')){throw "Replace failed $replaced"}
            Send-WindowKey 27
            Send-WindowKey 116
        }
        if($Probe -eq 'grid'){
            Send-WindowKey 9
            Send-ChatText '改'
            Send-WindowKey 112
            Send-ChatText '测试'
            Send-WindowKey 113
            Send-WindowKey 119
            Send-WindowKey 123
            $moved=(Get-Content "$fixture/source.json" -Raw|ConvertFrom-Json).text
            Save-Frame 'moved'
            if($moved.Split([char]10)[3] -ne '|  | 测试 |' -or $moved.Split([char]10)[0] -ne '| 改 | 表头标题 |'){throw "Grid nav or reorder failed $moved"}
            Send-WindowKey 122
            Send-WindowKey 123
            if((Get-Content "$fixture/source.json" -Raw|ConvertFrom-Json).text.Contains('测试')){throw 'Delete row failed'}
            Send-WindowKey 116
            Send-WindowKey 123
            if((Get-Content "$fixture/source.json" -Raw|ConvertFrom-Json).text -ne $moved){throw 'Undo row deletion failed'}
        }
        Send-WindowKey 118
        Save-Frame 'source'
        Send-WindowKey 121
        Send-WindowKey 123
        $expect=if($Probe -eq 'grid'){'| 表头标题 | 值 |'}else{'| 表头标题 | 值 |  |'}
        if($undo.Split([char]10)[0] -ne $expect.Replace('标题','') -or (Get-Content $file -First 1) -ne $(if($Probe -eq 'grid'){'| 改 | 表头标题 |'}else{$expect})){throw "Table, edit, undo or save mismatch $undo"}
    }
    if($Scene -eq 'links'){
        $results=@{}
        function Test-Link([int]$x,[int]$y,[string]$name) {
            Send-Pointer 0x200 0 $x $y
            Send-WindowKey 113
            Start-Sleep -Milliseconds 490
            Save-Frame $name
            Send-WindowKey 123
            $s=Get-Content "$fixture/source.json" -Raw|ConvertFrom-Json
            $results[$name]=$s
            "$name -> $($s.cursor) $($s.text.Split([char]10)[0]) $($s.status)" | Add-Content "$fixture/links.log"
        }
        Send-Pointer 0x200 0 426 173
        Start-Sleep -Milliseconds 920
        Save-Frame footnote
        Send-Pointer 0x200 0 660 173
        Save-Frame dismissed
        Test-Link 367 224 title
        Test-Link 513 224 formula
        Test-Link 602 224 unknown
        Test-Link 446 224 cross
        Send-WindowKey 35
        Send-ChatText '更新'
        Save-Frame unsaved
        Test-Link 365 336 back
        Test-Link 446 224 again
        Send-WindowKey 116
        Send-WindowKey 123
        Save-Frame restored
        $changed=Get-Content "$fixture/source.json" -Raw|ConvertFrom-Json
    }
    if($Scene -eq 'media' -and $Probe -notin 'base','current'){
        if($Probe -eq 'keys'){
            Send-Pointer 0x200 0 720 260
            Send-WindowKey 113
            Invoke-Picture {
                Save-Frame zoom
                Send-WindowKey 187
                Save-Frame plus
                Send-WindowKey 27
            }
            Save-Frame closed
        }
        Send-WindowClick 710 260
        Save-Frame edit
        Send-ChatText '线图'
        Save-Frame label
        Send-WindowClick 380 175
        Save-Frame reading
        $svg="$project/示意 图.svg"
        (Get-Content $svg -Raw).Replace('#135d6b','#914e86')|Set-Content $svg
        Start-Sleep -Milliseconds 2100
        Save-Frame recolor
        Send-WindowClick 20 94
        Save-Frame files
        Send-WindowClick 114 326
        Start-Sleep -Milliseconds 730
        Invoke-Picture {
            Save-Frame explorer
            Send-WindowKey 187
            Save-Frame enlarged
            Send-WindowKey 189
            Save-Frame originalSize
            [void][WindowCheck]::PostMessage($hwnd,0x10,0,0)
        }
        Save-Frame fileReturned
        if($Probe -eq 'keys'){
            Send-WindowClick 420 369
            Set-Content "$fixture/drop-test" "Image"
            Send-Pointer 0x200 0 542 369
            Send-WindowKey 123
            Send-Pointer 0x200 1 555 369
            Start-Sleep -Milliseconds 460
            Save-Frame marker
            Send-Pointer 0x202 0 555 369
            Start-Sleep -Milliseconds 1100
            Save-Frame dropped
            Remove-Item -LiteralPath "$fixture/drop-test"
            Send-WindowKey 123
            $value=(Get-Content "$fixture/source.json" -Raw|ConvertFrom-Json).text
            Send-WindowKey 116
            Send-WindowKey 123
            $undo=(Get-Content "$fixture/source.json" -Raw|ConvertFrom-Json).text
            Send-WindowKey 116
            Save-Frame undone
            Send-WindowKey 114
            Start-Sleep -Milliseconds 1200
            Save-Frame pasted
            Send-WindowKey 123
            $paste=(Get-Content "$fixture/source.json" -Raw|ConvertFrom-Json).text
            Send-WindowKey 116
        }
        Send-WindowClick 1080 739
        Save-Frame source
        if($Probe -eq 'keys'){
            Send-Drag 119 326 523 198 inserted
            Send-WindowKey 123
            $raw=(Get-Content "$fixture/source.json" -Raw|ConvertFrom-Json).text
            Send-WindowKey 116
            Save-Frame reverted
        }
        [void][WindowCheck]::PostMessage($hwnd,0x10,0,0)
        Start-Sleep -Milliseconds 560
        Save-Frame confirm
        Send-WindowClick 767 163
    }
    # The timing build also creates and imports the reading fixture. The normal
# debug executable may have been built without the Direct3D capture feature.
if($Scene -eq 'reading' -and $fixture.EndsWith('reading-measure') -and $Probe -in 'measure','import'){
    $exe=Join-Path $root 'target/debug/texeed-profile-current.exe'
}
if($Scene -in 'media','mdmath','ink' -and $Probe -in 'base','current'){
        Save-Frame "$Probe-instant"
        foreach($k in 1..22){
            Send-WindowClick 1080 739
            Start-Sleep -Milliseconds 440
            if($k -eq 1){Save-Frame "$Probe-source"}
        }
        Save-Frame "$Probe-return"
    }
    if($Scene -eq 'mdmath' -and !$Restore -and !$Probe){
        Send-WindowClick 584 173
        Save-Frame inline
        Send-ChatText 's=2vt'
        Start-Sleep -Milliseconds 1600
        Save-Frame typed
        Send-WindowClick 485 296
        Save-Frame rendered
        Send-WindowClick 719 234
        Save-Frame display
        Send-WindowClick 360 175
        Save-Frame returned
        Send-WindowClick 387 443
        Save-Frame cell
        Send-WindowKey 27
        Send-WindowClick 1080 739
        Save-Frame source
        Send-WindowClick 1080 739
        [void][WindowCheck]::PostMessage($hwnd,0x10,0,0)
        Start-Sleep -Milliseconds 560
        Save-Frame confirm
        Send-WindowClick 767 163
    }
    if($Scene -eq 'instant' -and !$Restore){
        Send-WindowClick 390 173
        Send-ChatText '插入'
        Save-Frame 'typing'
        Send-WindowClick 765 266
        Send-ChatText '7'
        Save-Frame 'cell'
        Send-WindowKey 9
        Send-WindowKey 35
        Send-ChatText '改'
        Save-Frame 'next-cell'
        Send-WindowKey 27
        Save-Frame 'left-cell'
        Send-WindowClick 1075 746
        Save-Frame 'raw'
        [void][WindowCheck]::PostMessage($hwnd,0x10,0,0)
        Start-Sleep -Milliseconds 500
        Save-Frame 'confirm'
        Send-WindowKey 27
        Save-Frame 'cancelled-close'
        Send-WindowClick 1075 746
        Send-WindowClick 632 544
        Send-ChatText '继续'
        Send-WindowKey 13
        Send-ChatText '另起一段'
        Save-Frame 'continued'
        [void][WindowCheck]::PostMessage($hwnd,0x10,0,0)
        Start-Sleep -Milliseconds 500
        Save-Frame 'save-confirm'
        Send-WindowClick 767 163
    }
    if($Scene -eq 'source'){
        function Assert-Source([string]$Text,[int]$Cursor=-1){
            $sample="$fixture/source.json"
            if(Test-Path $sample){Remove-Item -LiteralPath $sample}
            Send-WindowKey 123
            if(!(Test-Path $sample)){throw "No editor snapshot"}
            $actual=Get-Content $sample -Raw|ConvertFrom-Json
            if($actual.text -cne $Text -or ($Cursor -ge 0 -and $actual.cursor -ne $Cursor)){
                Save-Frame 'mismatch'
                throw "Expected <$Text> at $Cursor, got $($actual|ConvertTo-Json -Compress)"
            }
        }
        if($Probe -eq 'md'){Send-WindowKey 118}
        Send-ChatText '甲￥€£'
        if($LightTheme){Assert-Source '甲$$$'}else{Assert-Source '甲￥€£'}
        Send-WindowKey 120
        Send-ChatText '甲'
        Send-ChatText '\('
        Assert-Source '甲\(\)' 5
        Send-WindowKey 116
        Assert-Source '甲' 3
        Send-WindowKey 117
        Assert-Source '甲\(\)' 5
        Send-ChatText 'x\)乙'
        Assert-Source '甲\(x\)乙' 11
        Send-ChatText '\['
        Assert-Source '甲\(x\)乙\[\]' 13
        Send-ChatText 'y\]'
        Assert-Source '甲\(x\)乙\[y\]' 16
        Save-Frame 'math'
        Send-WindowKey 120
        Send-WindowKey 8
        Send-ChatText 'first next  end'
        Send-WindowKey 116
        Assert-Source 'first next  '
        Send-WindowKey 116
        Assert-Source 'first next'
        Send-WindowKey 116
        Assert-Source 'first'
        if($Probe -eq 'tex'){
            Send-WindowKey 120
            Send-ChatText '{'
            Assert-Source '{first}' 6
            Send-WindowKey 39
            Send-WindowKey 39
            Send-ChatText '[]'
            Assert-Source '{first}[]' 9
            Send-WindowKey 37
            Send-WindowKey 8
            Assert-Source '{first}' 7
            Send-WindowKey 120
            Send-ChatText '% \('
            Assert-Source '% \('
            Send-WindowKey 120
            Send-ChatText '甲'
            Send-WindowKey 9
            Assert-Source '甲  ' 5
            Send-WindowKey 116
            Assert-Source '甲' 3
            Send-WindowKey 118
            Assert-Source '% 甲'
            Send-WindowClick 138 20
            Save-Frame 'menu'
            Send-WindowClick 173 114
            Assert-Source '甲'
            Send-WindowClick 138 20
            Send-WindowClick 173 143
            Assert-Source '  甲'
            Send-WindowClick 138 20
            Send-WindowClick 173 170
            Assert-Source '甲'
            Send-WindowKey 120
            Send-ChatText '\begin{document}'
            Send-WindowKey 13
            Send-ChatText '正文'
            Send-WindowKey 13
            Send-ChatText '\end{document}'
            $nl=[char]10
            $expected="\begin{document}$nl  正文$nl\end{document}"
            Send-WindowKey 119
            Assert-Source $expected
            Send-WindowKey 116
            Assert-Source $expected.Replace('  正文','正文')
            Send-WindowClick 138 20
            Send-WindowClick 173 198
            Assert-Source $expected
        }else{
            $expected='first'
        }
        Save-Frame 'edited'
        Send-WindowKey 121
        Start-Sleep -Milliseconds 500
        if(([IO.File]::ReadAllText($file)).Replace([string][char]13,'') -cne $expected){throw 'Saved source differs from editor'}
        $sourceSaved=$true
    }
    if($Scene -eq 'sync'){
        Send-WindowClick 787 739
        Send-ChatText '2'
        Send-WindowKey 13
        Save-Frame 'second'
        Send-Pointer 0x204 2 872 178
        Send-Pointer 0x205 0 872 178
        Save-Frame 'context'
        Send-WindowClick 932 196
        Start-Sleep -Milliseconds 550
        Save-Frame 'part'
        if($Probe -eq 'keys'){
            Send-WindowClick 339 55
            Save-Frame 'main'
            Send-Pointer 0x200 0 872 178
            Send-WindowKey 113
            Start-Sleep -Milliseconds 560
            Save-Frame 'control'
        }
        Send-WindowClick 900 376
        Send-WindowKey 36
        Save-Frame 'home'
        Send-WindowClick 406 119
        Send-WindowKey 36
        if($Probe -eq 'keys'){
            Send-WindowKey 114
        }else{
            Send-WindowClick 279 20
            Send-WindowClick 302 143
        }
        Start-Sleep -Milliseconds 580
        Save-Frame 'highlight'
        Start-Sleep -Milliseconds 2050
        Save-Frame 'jump'
        Set-Content "$project/part.tex" 'Changed outside the editor.' -Encoding utf8NoBOM
        Send-Pointer 0x204 2 872 303
        Send-Pointer 0x205 0 872 303
        Send-WindowClick 933 321
        Start-Sleep -Milliseconds 480
        Save-Frame 'stale'
        Send-Pointer 0x204 2 747 303
        Send-Pointer 0x205 0 747 303
        Save-Frame 'margin'
        Send-WindowKey 27
    }
    if($Scene -eq 'follow' -and $chapter){
        Send-WindowClick 20 94
        Send-WindowClick 786 740
        Send-ChatText '3'
        Send-WindowKey 13
        Start-Sleep -Milliseconds 1050
        Send-WindowClick 851 184
        Start-Sleep -Milliseconds 950
        Send-WindowKey 35
        Start-Sleep -Milliseconds 1250
        Set-Content "$fixture/center.txt" ''
        Send-WindowKey 122
        Start-Sleep -Milliseconds 300
        $center=(Get-Content "$fixture/center.txt" -Raw).Trim()
        if(!$center.StartsWith('4:')){throw "PDF viewport not on page four at $center"}
        Push-Location $project
        try{
            $sync=synctex edit -o $center
            $row=[int](($sync|Where-Object {$_ -match '^Line:'}|Select-Object -First 1) -replace '^Line:','')-1
            if($row -lt 87 -or $row -gt 114){throw "Unexpected source row $row for $center"}
        }finally{Pop-Location}
        Send-WindowKey 123
        Save-Frame before
        $before=Get-Content "$fixture/source.json" -Raw|ConvertFrom-Json
        if($before.tabs -ne 1){throw 'Bidirectional follow opened an editor before the user requested it'}
        if($Probe -eq 'replaced'){Set-Content "$project/part.tex" ('% changed'+[Environment]::NewLine+(Get-Content "$project/part.tex" -Raw))}
        Send-WindowClick 115 242
        Start-Sleep -Milliseconds 1150
        Send-WindowKey 123
        Save-Frame after
        $after=Get-Content "$fixture/source.json" -Raw|ConvertFrom-Json
        Write-Host "Opened $($after.file), row=$($after.row) viewport=$($after.source_y) target=$row visible=$($after.visible.start)..$($after.visible.end)"
        if($after.file -ne 'part.tex'){throw 'Chapter was not opened'}
        if($Probe -eq 'replaced'){
            if($after.row -ne 0 -or $after.source_y -ne 0){throw 'Outdated follow location applied to changed source'}
        }elseif($after.row -lt 58 -or $after.row -gt 85 -or $after.source_y -ge -1450 -or $row -lt $after.visible.start -or $row -ge $after.visible.end){throw 'Expected click on page three and viewport on page four'}
    }elseif($Scene -eq 'follow'){
        function Save-Follow([string]$label){
            Start-Sleep -Milliseconds 700
            Send-WindowKey 122
            Save-Frame "$Probe-$label"
            $m=Get-Content "$fixture/page.json" -Raw|ConvertFrom-Json
            $m|ConvertTo-Json|Set-Content "$fixture/$Probe-$label.json"
            Write-Host "$label source line=$($m.line) y=$($m.source_y) pdf=$($m.current) y=$($m.pdf_y) focus=$($m.pdf_focus)"
            return $m
        }
        Send-WindowClick 403 130
        Send-WindowKey 117
        $last=Save-Follow 'last'
        Send-WindowKey 116
        $first=Save-Follow 'first'
        Send-Pointer 0x200 0 508 376
        Send-WindowKey 119
        $view=Save-Follow 'view'
        Send-WindowKey 116
        Start-Sleep -Milliseconds 625
        Send-WindowClick 786 740
        Send-ChatText '3'
        Send-WindowKey 13
        $scroll=Save-Follow 'scroll'
        Send-WindowClick 851 184
        $click=Save-Follow 'click'
        Send-WindowKey 35
        $end=Save-Follow 'end'
        if($view.line -ne 0 -or $view.source_y -gt -900 -or $view.current -ne $(if([int]$Probe -ge 2){3}else{1})){throw "Unexpected wheel follow mode $Probe"}
        if($last.line -ne 119 -or $last.current -ne $(if([int]$Probe){4}else{1}) -or $first.line -ne 0 -or $first.current -ne 1){throw "Unexpected source to PDF navigation for follow mode $Probe"}
        if($scroll.current -ne 3 -or $scroll.line -ne 0 -or !$click.pdf_focus -or !$end.pdf_focus -or $end.current -ne 4){throw "Unexpected focus or page for mode $Probe"}
        if([int]$Probe -eq 3){
            if($scroll.source_y -gt -900 -or $click.line -lt 61 -or $click.line -gt 88 -or $end.line -ne $click.line -or $end.source_y -ge $click.source_y){throw "Expected PDF to move source view, and a click to move caret"}
        }elseif($end.line -ne 0 -or $end.source_y -ne 0 -or $click.line -ne 0){throw "One-way follow changed source"}
        Send-WindowClick 278 20
        Send-WindowClick 278 206
        Start-Sleep -Milliseconds 500
        Save-Frame 'settings'
        Send-WindowClick 792 516
        Save-Frame 'modes'
        $picked=([int]$Probe + 1)%4
        Send-WindowClick 494 (552+26*$picked)
        Send-WindowClick 835 690
        Start-Sleep -Milliseconds 430
        $after=Get-Content "$state/settings.json" -Raw|ConvertFrom-Json
        if($after.FollowMode -ne $picked){throw "Follow mode did not persist. Expected $picked"}
    }
    if($Scene -eq 'crop'){
        function Get-CropSample([string]$label,[int]$y){
            Send-Pointer 0x200 0 884 $y
            Send-WindowKey 122
            Save-Frame $label
            $sample=Get-Content "$fixture/page.json" -Raw|ConvertFrom-Json
            $sample|ConvertTo-Json|Set-Content "$fixture/$label.json"
            return $sample
        }
        $start=Get-CropSample 'compressed' 134
        if($start.bands -lt 2 -or $start.inset -lt 70 -or !$start.y){throw "Invalid compressed sheet. $($start|ConvertTo-Json -Compress)"}
        Send-WindowKey 112
        $larger=Get-CropSample 'magnified' 134
        if([math]::Abs($larger.y-$start.y) -gt 1 -or [math]::Abs($larger.x-$start.x) -gt 1){throw 'Compressed page point moved under pointer'}
        Send-WindowClick 278 20
        Send-WindowClick 278 206
        Start-Sleep -Milliseconds 450
        Save-Frame 'options'
        Send-WindowClick 462 486
        Send-WindowClick 763 690
        Start-Sleep -Milliseconds 400
        $cancelled=Get-CropSample 'cancelled' 134
        if($cancelled.bands -ne $start.bands -or [math]::Abs($larger.y-$cancelled.y) -gt 1){throw 'Cancelled compression changed the preview'}
        Send-WindowClick 278 20
        Send-WindowClick 278 206
        Start-Sleep -Milliseconds 450
        Send-WindowClick 462 486
        Save-Frame 'preview-edge'
        Send-WindowClick 837 690
        Start-Sleep -Milliseconds 430
        $edge=Get-CropSample 'edge' 134
        if($edge.bands -ne 1 -or $edge.inset -ne $start.inset -or $edge.height -lt 550){throw "Expected outer trim only. $($edge|ConvertTo-Json -Compress)"}
        Send-WindowClick 278 20
        Send-WindowClick 278 206
        Start-Sleep -Milliseconds 450
        Send-WindowClick 335 486
        Save-Frame 'preview-full'
        Send-WindowClick 837 690
        Start-Sleep -Milliseconds 430
        $full=Get-CropSample 'full' 134
        if($full.bands -ne 1 -or $full.inset -ne 0 -or $full.height -le $edge.height){throw "Expected entire PDF. $($full|ConvertTo-Json -Compress)"}
    }
    if($Scene -eq 'options'){
        Send-WindowClick 278 20
        Save-Frame 'menu'
        Send-WindowClick 278 206
        Start-Sleep -Milliseconds 500
        Save-Frame $(if($Restore){'reopened'}else{'options'})
        if(!$Restore){
            Send-WindowClick 832 616
            Start-Sleep -Milliseconds 430
            Save-Frame 'families'
            Send-ChatText 'Consolas'
            Start-Sleep -Milliseconds 370
            Save-Frame 'matching'
            Send-WindowKey 13
            Save-Frame 'family'
            Send-WindowClick 850 397
            Send-WindowClick 335 459
            Save-Frame 'preview'
            Send-WindowClick 765 690
            Start-Sleep -Milliseconds 500
            Save-Frame 'cancelled'
            Send-WindowClick 278 20
            Send-WindowClick 278 206
            Start-Sleep -Milliseconds 400
            Send-WindowClick 817 133
            Send-WindowClick 815 264
            Save-Frame 'detected'
            Send-WindowClick 812 165
            Save-Frame 'engines'
            Send-WindowClick 537 252
            Send-WindowClick 850 397
            Send-WindowClick 335 586
            Send-WindowClick 832 616
            Start-Sleep -Milliseconds 410
            Send-ChatText 'Consolas'
            Start-Sleep -Milliseconds 490
            Send-WindowKey 13
            Save-Frame 'chosen'
            Send-WindowClick 837 690
            Start-Sleep -Milliseconds 500
            Save-Frame 'saved'
            $prefs=Get-Content "$state/settings.json" -Raw|ConvertFrom-Json
            $info=Get-Content "$project/.texeed/project.json" -Raw|ConvertFrom-Json
            if($prefs.EditorFontFamily -cne 'Consolas'){throw "Unexpected editor family $($prefs.EditorFontFamily)"}
            if($prefs.Engine -ne 2 -or !$prefs.ReplaceCurrencySymbols -or $prefs.InvertPdfColors -ne !$light -or $info.Name -cne 'A New Beginning' -or $info.Future[1] -ne 9){throw "Options did not persist or overwrote unknown settings"}
        }
    }
    if($Scene -eq 'zoom'){
        function Read-Paper([string]$frame){
            Send-Pointer 0x200 0 879 287
            Send-WindowKey 122
            $bounds=Get-Content "$fixture/page.json" -Raw|ConvertFrom-Json
            $bounds|ConvertTo-Json|Set-Content "$fixture/$frame.json"
            Save-Frame $frame
            return $bounds
        }
        function Assert-Paper($base,$actual,$ratio){
            if($actual.page -ne $base.page -or [math]::Abs($actual.x-$base.x) -gt 1.2 -or [math]::Abs($actual.y-$base.y) -gt 1.2 -or [math]::Abs($base.width*$ratio-$actual.width) -gt 1.5){throw "Paper drift. $($base | ConvertTo-Json -Compress) -> $($actual|ConvertTo-Json -Compress)"}
        }
        if(!$Restore){
            $start=Read-Paper 'fit'
            if($null -eq $start.x -or $null -ne $start.scale){throw 'Expected automatic fit and pointer on paper'}
            Send-WindowKey 115
            $small=Read-Paper 'smaller'
            Assert-Paper $start $small (1/1.1)
            1..4|ForEach-Object{Send-WindowKey 112}
            $large=Read-Paper 'larger'
            Assert-Paper $start $large ([math]::Pow(1.1,3))
            Start-Sleep -Milliseconds 830
            Save-Frame xIdle
            Send-Pointer 0x200 0 912 715
            Send-Pointer 0x201 1 912 715
            Send-Pointer 0x200 1 945 715
            Save-Frame xDrag
            Send-Pointer 0x202 0 945 715
            Start-Sleep -Milliseconds 730
            $right=Read-Paper 'xRight'
            if($large.left-$right.left -lt 25 -or [math]::Abs($large.pdf_y-$right.pdf_y) -gt 0.5 -or $large.scale -ne $right.scale){
                throw "Unexpected horizontal drag. $($right|ConvertTo-Json -Compress)"
            }
        }else{
            $previousZoom=Get-Content "$fixture/xRight.json" -Raw|ConvertFrom-Json
            $again=Read-Paper 'again'
            Assert-Paper $previousZoom $again 1
        }
    }
    if($Scene -eq 'native'){
        $first=Get-Content $file -First 1
        Send-ChatText '\(x\)'
        Send-WindowClick 138 20
        Send-WindowClick 173 114
        Send-WindowClick 138 20
        Send-WindowClick 173 198
        Start-Sleep -Milliseconds 2400
        Save-Frame 'formatted'
        $lines=Get-Content $file
        if($lines[0] -cne ('% \(x\)'+$first) -or !($lines -ccontains '  \maketitle') -or !($lines -ccontains '    E = mc^2')){
            throw "Unexpected live-saved source. First line $($lines[0])"
        }
    }
    if($Scene -eq 'login'){
        Send-WindowClick 422 20
        Send-WindowClick 419 84
        Save-Frame list
        Send-WindowClick 673 205
        Save-Frame new
        $redirect=Join-Path $state 'denied-callback.txt'
        function Read-Denial {
            $until=(Get-Date).AddSeconds(5)
            while(!(Test-Path $redirect) -and (Get-Date) -lt $until){Start-Sleep -Milliseconds 80}
            $uri=[uri](Get-Content $redirect -Raw)
            if($uri.Scheme -ne 'http' -or $uri.Host -ne '127.0.0.1' -or $uri.AbsolutePath -ne '/auth/callback' -or $uri.Query -notmatch '^\?state=[A-Za-z0-9_-]+&error=access_denied$'){throw 'Invalid local callback'}
            Remove-Item -LiteralPath $redirect
            $uri
        }
        Send-WindowClick 407 319
        Send-ChatText 'local-model'
        Send-WindowClick 815 430
        Save-Frame pending
        $first=Read-Denial
        Send-WindowClick 812 154
        Save-Frame cancelled
        Send-WindowClick 814 430
        Save-Frame retry
        $second=Read-Denial
        if($second.Query -eq $first.Query){throw 'Login state was reused'}
        $response=Invoke-WebRequest -Uri $second -NoProxy -MaximumRedirection 0 -TimeoutSec 3
        if($response.StatusCode -ne 200){throw 'Local callback did not finish'}
        Start-Sleep -Milliseconds 700
        Save-Frame denied
        Send-WindowClick 814 430
        $third=Read-Denial
        if($third.Query -eq $second.Query){throw 'Authorization was not restarted'}
        Send-WindowClick 795 242
        Save-Frame unrelated
        Send-WindowClick 460 422
        Send-ChatText 'separate'
        Send-WindowClick 812 154
        Save-Frame continued
        $saved=Get-Content "$state/ai/profiles.json" -Raw|ConvertFrom-Json
        if(!($saved.HostId -match '^urn:uuid:') -or $saved.ActiveProfileId -or $saved.Profiles.Count){throw 'Login cancellation or refusal modified the connection list'}
        Send-WindowClick 813 529
        Save-Frame other-saved
        $saved=Get-Content "$state/ai/profiles.json" -Raw|ConvertFrom-Json
        if($saved.Profiles.Count -ne 1 -or $saved.Profiles[0].Kind -ne 'magpie' -or $saved.Profiles[0].Model -ne 'separate' -or $saved.ActiveProfileId){throw 'An unrelated profile draft was lost while signing in'}
    }
    if($Scene -eq 'profiles'){
        Send-WindowClick 422 20
        Send-WindowClick 419 84
        Save-Frame 'list'
        Send-WindowClick 787 206
        Save-Frame 'add'
        Send-WindowClick 454 316
        Send-ChatText 'fixture-key'
        Send-WindowClick 438 381
        Send-ChatText 'fixture-model'
        Send-WindowClick 450 445
        Send-ChatText 'high'
        Send-WindowClick 820 490
        Save-Frame 'saved'
        $profilesFile=Join-Path $state 'ai/profiles.json'
        $raw=Get-Content $profilesFile -Raw
        if($raw.Contains('fixture-key')){throw 'Key stored as plaintext'}
        $list=$raw|ConvertFrom-Json
        if($list.ActiveProfileId -or !$list.Profiles[0].ProtectedKey -or $list.Profiles[0].ReasoningEffort -ne 'high'){throw 'Unexpected activation or missing protected key'}
        Send-WindowClick 719 172
        Save-Frame 'activated'
        Send-WindowClick 786 233
        Send-WindowClick 455 382
        Send-ChatText 'other'
        Send-WindowClick 815 490
        Save-Frame 'pair'
        Send-WindowClick 824 232
        Save-Frame 'confirm'
        $pair=Get-Content $profilesFile -Raw|ConvertFrom-Json
        if($pair.Profiles.Count -ne 2 -or $pair.ActiveProfileId -ne $list.Profiles[0].Id){throw "Creating or pending deletion modified active profile"}
        Send-WindowClick 724 178
        Send-WindowClick 771 232
        Send-WindowClick 489 381
        Send-ChatText '2'
        Send-WindowClick 817 490
        $pair=Get-Content $profilesFile -Raw|ConvertFrom-Json
        if($pair.Profiles[1].Model -ne 'other2' -or $pair.ActiveProfileId -ne $list.Profiles[0].Id){throw "Editing inactive connection changed selection"}
        Send-WindowClick 824 232
        Send-WindowClick 779 178
        Send-WindowClick 719 172
        Send-WindowClick 70 65
        Save-Frame 'returned'
        $single=Get-Content $profilesFile -Raw|ConvertFrom-Json
        if($single.Profiles.Count -ne 1 -or $single.ActiveProfileId){throw "Expected one inactive profile"}
    }
    if($Scene -eq 'annotate' -and $Restore){
        Save-Frame restored
        Send-WindowClick 340 632
        Save-Frame leftover
        Send-WindowClick 470 511
        Save-Frame returned
    }elseif($Scene -eq 'annotate' -and $Probe -eq 'pdf'){
        Send-Drag 804 125 1022 209 cancel -Cancel
        Send-Drag 804 125 1022 209 box
        Send-Pointer 0x204 2 862 177
        Send-Pointer 0x205 0 862 177
        Save-Frame menu
        Send-WindowClick 902 223
        Start-Sleep -Milliseconds 1000
        Save-Frame editing
        Send-ChatText '红字'
        Send-WindowKey 27
        Save-Frame done
        Send-WindowClick 822 136
        Start-Sleep -Milliseconds 500
        Save-Frame reopen-pin
        Send-ChatText '复核'
        Send-WindowKey 27
        Send-Pointer 0x204 2 955 310
        Send-Pointer 0x205 0 955 310
        Send-WindowClick 1002 355
        Save-Frame marking
        Send-WindowClick 901 453
        Save-Frame click
        Send-Drag 809 530 1035 681 multi
        Start-Sleep -Milliseconds 800
        Save-Frame another
        Send-WindowKey 27
        Send-WindowKey 27
        Send-WindowClick 912 56
        Save-Frame conversation
        Send-WindowClick 792 628
        Save-Frame pendingList
        Send-WindowClick 816 424
        Start-Sleep -Milliseconds 730
        Save-Frame pendingContext
        Send-WindowClick 952 477
        Invoke-Picture {
            Save-Frame pendingOriginal
            Send-WindowKey 27
        }
        Send-WindowKey 27
        Send-WindowClick 1167 737
        Start-Sleep -Milliseconds 1800
        Save-Frame sent
        Send-WindowClick 864 96
        Start-Sleep -Milliseconds 490
        Save-Frame source-again
        Start-Sleep -Milliseconds 870
        Save-Frame shotLoaded
        Send-WindowClick 936 270
        Invoke-Picture {
            Save-Frame originalPdf
            Send-WindowKey 187
            Save-Frame largerPdf
            Send-WindowKey 27
        }
        Save-Frame backToShot
        foreach($vk in 13,32){
            [void][WindowCheck]::PostMessage($hwnd,0x100,$vk,1)
            Invoke-Picture {
                Save-Frame "keyImage$vk"
                Send-WindowKey 27
            }
            [void][WindowCheck]::PostMessage($hwnd,0x101,$vk,-1073741823)
            Start-Sleep -Milliseconds 400
            if(![WindowCheck]::IsWindowEnabled($hwnd)){throw "Key release reopened the PDF image"}
        }
        Send-WindowClick 864 117
        Start-Sleep -Milliseconds 940
        Save-Frame secondShot
        Send-WindowKey 27
        Save-Frame shotDismissed
    }elseif($Scene -eq 'annotate'){
        # The glyph boundaries for 乙 and 第 are at client x=391.5 and 481.5 DIP.
        if($Probe -eq 'tex'){$x=392;$y=110;$end=482}else{$x=330;$y=160;$end=410}
        Send-Drag $x $y $end $y quote
        Send-Pointer 0x204 2 ($x+55) $y
        Send-Pointer 0x205 0 ($x+55) $y
        Save-Frame menu
        Send-WindowClick ($x+110) ($y+17)
        Start-Sleep -Milliseconds 600
        Save-Frame editing
        Send-ChatText '请查错'
        if($currencyNote){Send-ChatText '￥x£';Save-Frame typed}
        Send-WindowKey 27
        Save-Frame saved
        if($Probe -eq 'tex'){Send-WindowClick 452 56}else{
            Send-WindowClick 1171 173
            Start-Sleep -Milliseconds 500
            Save-Frame reopen-pin
            Send-ChatText '原文'
            Send-WindowKey 27
            Send-WindowClick 565 170
            Send-Pointer 0x204 2 790 265
            Send-Pointer 0x205 0 790 265
            Save-Frame cell
            # The full table menu fits against the bottom of the window and opens above the pointer.
            Send-WindowClick 855 122
            Save-Frame selected-cell
            Send-WindowKey 27
            Send-Pointer 0x204 2 790 265
            Send-Pointer 0x205 0 790 265
            Send-WindowClick 855 151
            Save-Frame whole
            Send-WindowKey 27
            Send-Pointer 0x204 2 446 352
            Send-Pointer 0x205 0 446 352
            Save-Frame code
            Send-WindowClick 490 370
            Save-Frame pen
            Send-Drag 385 349 491 349 code-block
            Save-Frame code-note
            Send-WindowKey 27
            Send-WindowKey 27
            Send-WindowClick 415 56
        }
        Save-Frame conversation
        if($Probe -eq 'tex'){Send-WindowClick 714 737}else{
            Send-WindowClick 340 632
            Save-Frame references
            Send-WindowClick 326 594
            Save-Frame unchecked-table
            Send-WindowKey 27
            Send-WindowClick 1162 737
        }
        Start-Sleep -Milliseconds 1800
        Save-Frame sent
        Send-WindowClick 463 96
        Start-Sleep -Milliseconds 560
        Save-Frame firstSnapshot
        Send-WindowClick 463 96
        Save-Frame hiddenSnapshot
        if($Probe -ne 'tex'){
            Send-WindowClick 463 117
            Save-Frame anotherSnapshot
            Send-WindowKey 27
            Save-Frame escapedSnapshot
        }
    }
    if($Scene -eq 'notes' -and $Restore -and $Probe -eq 'targets'){
        Save-Frame original
        Send-Pointer 0x204 2 390 223
        Send-Pointer 0x205 0 390 223
        Save-Frame destinations
        Send-Pointer 0x200 0 479 325
        Start-Sleep -Milliseconds 650
        Save-Frame overflow
        Send-Pointer 0x200 0 475 269
        Start-Sleep -Milliseconds 380
        Send-WindowClick 475 269
        Save-Frame picking
        Send-Drag 348 227 496 227 cross
        Start-Sleep -Milliseconds 525
        Send-ChatText '保留给乙'
        Save-Frame toOther
        Send-WindowKey 27
        Send-WindowKey 27
        Send-WindowClick 537 55
        Save-Frame target
    }elseif($Scene -eq 'notes' -and $Probe -eq 'post'){
        Save-Frame pending
        Send-WindowClick 1160 735
        Start-Sleep -Milliseconds 1500
        Save-Frame sent
    }elseif($Scene -eq 'notes' -and $Probe -eq 'reopen'){
        Save-Frame retained
        Send-WindowClick 1004 325
        Start-Sleep -Milliseconds 540
        Send-ChatText '？'
        Save-Frame resumed
        Send-WindowClick 852 509
        Save-Frame confirm
        Send-WindowClick 860 509
        Save-Frame removed
        Send-WindowKey 27
        Send-Pointer 0x204 2 390 223
        Send-Pointer 0x205 0 390 223
        Save-Frame start
        Send-WindowClick 445 242
        Save-Frame marking
        Send-Drag 348 227 496 227 pen
        Start-Sleep -Milliseconds 510
        Send-ChatText '仅批注'
        Save-Frame second
        Send-WindowKey 27
        Send-WindowKey 27
        Save-Frame exited
        Start-Sleep -Milliseconds 3200
        Save-Frame cleared
    }elseif($Scene -eq 'notes' -and $Restore){
        Save-Frame answer
        Send-Drag 435 299 527 299 quote
        Send-Pointer 0x204 2 471 299
        Send-Pointer 0x205 0 471 299
        Save-Frame menu
        Send-WindowClick 530 318
        Start-Sleep -Milliseconds 480
        Save-Frame editing
        Send-ChatText '请解释这里'
        Save-Frame typed
        if($Probe -eq 'keys'){
            Set-Content "$fixture/notes-test" 'keyboard'
            Send-WindowKey 119
            Start-Sleep -Milliseconds 500
        }else{Send-WindowClick 795 485}
        Save-Frame saved
        Send-WindowKey 27
        Save-Frame closed
    }
    if($Scene -eq 'branch' -and $Probe -eq 'reopen'){
        Save-Frame reopened
        Send-WindowClick 586 299
        Save-Frame reread
        Send-WindowClick 970 58
        Save-Frame upstream
    }elseif($Scene -eq 'branch' -and $Restore){
        Save-Frame answer
        Send-Drag 435 299 527 299 quote
        Send-Pointer 0x204 2 471 299
        Send-Pointer 0x205 0 471 299
        Save-Frame menu
        Send-WindowClick 535 345
        Save-Frame branch
        Send-WindowClick 1148 56
        Save-Frame graph
        Send-WindowKey 38
        Save-Frame chosen
        Send-WindowKey 13
        Save-Frame parent
        Send-WindowClick 1077 55
        Save-Frame children
        Send-WindowClick 1117 75
        Save-Frame child
        Send-WindowClick 1133 100
        Save-Frame back
        Send-WindowClick 1156 56
        Save-Frame map
        $xy=([int](505*$scale))+([int](188*$scale) -shl 16)
        [void][WindowCheck]::PostMessage($hwnd,0x200,0,$xy)
        foreach($click in 1..2){
            [void][WindowCheck]::PostMessage($hwnd,0x201,1,$xy)
            [void][WindowCheck]::PostMessage($hwnd,0x202,0,$xy)
            Start-Sleep -Milliseconds 60
        }
        Start-Sleep -Milliseconds 800
        Save-Frame again
        Send-WindowClick 410 665
        Send-ChatText '请解释'
        Send-WindowClick 1160 735
        Start-Sleep -Milliseconds 1450
        Save-Frame sent
        Send-WindowClick 970 58
        Save-Frame source
        Send-WindowClick 586 299
        Save-Frame inline
        Send-WindowClick 410 147
        Save-Frame cited
        if($env:TEXEED_GPUI_CAPTURE -eq 'd3d'){
            Set-Content "$state/read-selection" 1
            Send-Drag 348 299 765 299 selected
            $selected=Get-Content "$state/selection.txt" -Raw
            if($selected.Trim() -cne '两次出现。第二次出现。再次核对。'){throw "Inline link leaked into selection $selected"}
        }
    }
    if($Scene -eq 'marks' -and $Probe -eq 'emoji' -and $Restore){
        Save-Frame emojiChat
        Send-Pointer 0x204 2 414 190
        Send-Pointer 0x205 0 414 190
        Save-Frame emojiMenu
        Send-WindowClick 455 355
        Start-Sleep -Milliseconds 700
        Save-Frame editSegment
    }elseif($Scene -eq 'marks' -and $Probe -eq 'pictures' -and $Restore){
        Save-Frame photos
        Send-WindowClick 452 270
        Invoke-Picture {
            Save-Frame opened
            Send-WindowClick 473 64
            Save-Frame magnified
            $savedRect=Get-TestBounds
            function Resize-Picture([int]$WidthPx,[int]$HeightPx,[string]$Name){
                $oldRect=Get-TestBounds
                if(![WindowCheck]::SetWindowPos($hwnd,0,$oldRect.Left+14,$oldRect.Top+8,$WidthPx,$HeightPx,20)){throw 'Picture move/resize failed'}
                Start-Sleep -Milliseconds 660
                $newRect=Get-TestBounds
                if($newRect.Left -ne $oldRect.Left+14 -or $newRect.Top -ne $oldRect.Top+8){throw 'Picture did not move'}
                Save-Frame $Name
            }
            Resize-Picture (360*$scale) (280*$scale) manualSmall
            $rect=Get-TestBounds
            $center=($rect.Right-$rect.Left)/$scale/2-6
            Send-WindowClick ($center+10) 65
            Save-Frame fitSmall
            Resize-Picture ($savedRect.Right-$savedRect.Left) ($savedRect.Bottom-$savedRect.Top) fitLarge
            foreach($k in 1..10){Send-WindowKey 187}
            Save-Frame maxZoom
            Send-WindowKey 187
            Save-Frame atMax
            Send-WindowClick 565 65
            Save-Frame natural
            foreach($k in 1..14){Send-WindowKey 189}
            Save-Frame minZoom
            Send-WindowKey 189
            Save-Frame atMin
            Send-WindowKey 27
        }
        Save-Frame dismissed
        Send-Pointer 0x204 2 452 270
        Send-Pointer 0x205 0 452 270
        Save-Frame selectedPhoto
        Send-WindowClick 498 343
        Save-Frame caption
        Send-WindowKey 13
        Save-Frame tagged
        Send-Pointer 0x204 2 452 270
        Send-Pointer 0x205 0 452 270
        Start-Sleep -Milliseconds 420
        Send-WindowClick 496 287
        Save-Frame annotatePhoto
        Send-ChatText '轨道'
        Save-Frame annotatedPhoto
        Send-WindowClick 779 447
        Save-Frame savedPhoto
    }elseif($Scene -eq 'marks' -and $Probe -eq 'restoredPhoto' -and $Restore){
        Save-Frame persistedPhoto
        Send-WindowClick 1159 380
        Save-Frame photoList
        Send-WindowClick 886 490
        Start-Sleep -Milliseconds 650
        Save-Frame jumpedPhoto
    }elseif($Scene -eq 'marks' -and $Probe -eq 'reopen'){
        Send-WindowClick 1030 229
        Save-Frame restored
        Send-WindowClick 948 306
        Save-Frame sorting
        Send-WindowClick 975 352
        Save-Frame sorted
        Send-WindowClick 982 338
        Save-Frame removed
        Send-WindowKey 27
    }elseif($Scene -eq 'marks' -and $Restore){
        Save-Frame answer
        Send-WindowClick 1159 380
        Save-Frame list
        Send-WindowClick 728 499
        Send-Drag 435 299 527 299 quote
        Send-Pointer 0x204 2 471 299
        Send-Pointer 0x205 0 471 299
        Save-Frame menu
        Send-WindowClick 534 372
        Save-Frame dialog
        Send-ChatText '乙段'
        Send-WindowKey 13
        Save-Frame marked
        Send-WindowClick 1159 380
        Save-Frame found
        Send-WindowClick 711 431
        Send-WindowClick 392 265
        Save-Frame folded
        if($Probe -eq 'keys'){
            Set-Content "$fixture/marks-test" 'keyboard'
            Send-WindowKey 119
            Start-Sleep -Milliseconds 630
        }else{
            Send-WindowClick 1159 380
            Send-WindowClick 908 415
        }
        Send-ChatText '乙'
        Send-WindowKey 40
        Save-Frame filter
        Send-WindowKey 9
        Save-Frame filled
        Send-WindowKey 13
        Save-Frame jumped
        Send-Drag 1159 380 1030 229 moved
        Send-WindowClick 1030 229
        Save-Frame relocated
    }
    if($Scene -eq 'paste' -and $Restore){
        Set-Content "$fixture/paste-test" 'paste'
        New-Item "$project/resources" -ItemType Directory -Force|Out-Null
        if($Probe -eq 'photo'){
            Send-WindowClick 562 665
            Send-WindowKey 112
            Start-Sleep -Milliseconds 1250
            Save-Frame imageOnly
            Send-WindowClick 1160 735
            Start-Sleep -Milliseconds 2400
            Save-Frame imageSent
        }elseif($Probe -eq 'photo-reopen'){
            Save-Frame imageReopened
        }elseif($Probe -eq 'send'){
            Save-Frame restoredPaste
            Send-WindowClick 342 631
            Start-Sleep -Milliseconds 1200
            Save-Frame quoted
            Send-WindowClick 430 428
            Send-WindowKey 35
            Send-ChatText '补充'
            Send-WindowKey 112
            Start-Sleep -Milliseconds 1200
            Save-Frame trayEdited
            Set-Content "$fixture/notes-test" 'keyboard'
            Send-WindowKey 119
            Save-Frame traySaved
            Send-WindowClick 410 632
            Start-Sleep -Milliseconds 1200
            Save-Frame attached
            Send-WindowClick 410 632
            Save-Frame dismissed
            Send-WindowClick 1160 735
            Start-Sleep -Milliseconds 1800
            Save-Frame sentPaste
        }else{
            Send-Drag 435 299 527 299 quote
            Send-Pointer 0x204 2 471 299
            Send-Pointer 0x205 0 471 299
            Send-WindowClick 530 318
            Start-Sleep -Milliseconds 480
            Send-ChatText '请看图'
            Send-WindowKey 112
            Start-Sleep -Milliseconds 1000
            Save-Frame first
            Send-WindowKey 113
            Start-Sleep -Milliseconds 900
            Save-Frame second
            Send-WindowClick 807 479
            Save-Frame removed
            Send-WindowKey 27
            Send-WindowClick 562 665
            Send-WindowKey 112
            Start-Sleep -Milliseconds 900
            Save-Frame composer
            Send-WindowKey 114
            Start-Sleep -Milliseconds 900
            Save-Frame files
        }
    }
    if($Scene -eq 'rewrite' -and $Restore){
        Save-Frame original
        Send-WindowClick 1160 735
        Start-Sleep -Milliseconds 2350
        Save-Frame response
        if($Probe -in 'allow','deny'){
            Invoke-Decision {
                Save-Frame requested
                if($Probe -eq 'allow'){Send-WindowClick 542 (Get-DecisionRow)}else{Send-WindowClick 465 (Get-DecisionRow)}
            }
            Start-Sleep -Milliseconds 1600
            Save-Frame approval
        }
        if($Probe -eq 'clarify'){
            Send-WindowClick 491 539
            Send-ChatText '采用第二版'
            Save-Frame clarification
            Send-WindowClick 508 571
            Start-Sleep -Milliseconds 2550
            Save-Frame continued
        }
    }
    if($Scene -eq 'revise' -and $Restore){
        if($Probe -eq 'open-first'){
            Send-WindowClick 492 262
            Start-Sleep -Milliseconds 1000
            Save-Frame firstChild
        }elseif($Probe -eq 'review'){
            Save-Frame persisted
            Send-Pointer 0x204 2 458 299
            Send-Pointer 0x205 0 458 299
            Send-WindowClick 480 519
            Start-Sleep -Milliseconds 630
            Save-Frame versions
            Send-WindowKey 27
            Send-Pointer 0x204 2 458 299
            Send-Pointer 0x205 0 458 299
            Send-WindowClick 480 492
            Start-Sleep -Milliseconds 580
            Save-Frame request
        }else{
            $resume=$Probe -in 'resume','save-keys','reopen-empty'
            if($resume){Save-Frame resuming}else{Save-Frame before}
            Send-Pointer 0x204 2 458 299
            Send-Pointer 0x205 0 458 299
            Save-Frame menu
            Send-WindowClick 483 470
            Start-Sleep -Milliseconds 740
            if($Probe -eq 'empty'){
                Start-Sleep -Milliseconds 590
                Save-Frame linked
                Send-WindowKey 120
                Start-Sleep -Milliseconds 420
                Send-WindowKey 46
                Start-Sleep -Milliseconds 790
                Save-Frame cleared
                Send-WindowKey 116
                Start-Sleep -Milliseconds 840
                Save-Frame undoClear
                Send-WindowKey 117
                Start-Sleep -Milliseconds 870
                Save-Frame redoClear
                Send-ChatText '甲'
                Start-Sleep -Milliseconds 680
                Save-Frame beforeReferences
                Send-WindowKey 121
                Start-Sleep -Milliseconds 1080
                Save-Frame linkedSaved
            }elseif($Probe -eq 'reopen-empty'){
                Save-Frame reopenedLinks
                Send-WindowKey 27
            }elseif($Probe -eq 'objects'){
                Start-Sleep -Milliseconds 560
                Save-Frame atomInput
                Send-WindowKey 120
                Start-Sleep -Milliseconds 430
                Save-Frame atomSelection
                Send-WindowKey 46
                Start-Sleep -Milliseconds 690
                Save-Frame justAtoms
                Send-WindowKey 116
                Start-Sleep -Milliseconds 630
                Save-Frame atomUndo
                Send-WindowKey 120
                Start-Sleep -Milliseconds 400
                Send-ChatText '保留'
                Start-Sleep -Milliseconds 780
                Save-Frame atomReplaced
                Send-WindowKey 46
                Start-Sleep -Milliseconds 450
                Send-ChatText '甲'
                Save-Frame atomMoved
                Send-WindowKey 121
                Start-Sleep -Milliseconds 980
                Save-Frame atomSaved
            }elseif($Probe -eq 'arrows'){
                Start-Sleep -Milliseconds 520
                foreach($item in @(@(38,'priorHeading'),@(39,'nextText'),@(37,'backToTitle'),@(40,'downToText'),@(38,'backAgain'))){
                    Send-WindowKey $item[0]
                    Start-Sleep -Milliseconds 630
                    Save-Frame $item[1]
                }
                Send-ChatText '大小'
                Send-WindowKey 27
                Start-Sleep -Milliseconds 440
                Save-Frame revisedHeading
                Send-WindowKey 121
                Start-Sleep -Milliseconds 860
                Save-Frame savedHeading
            }elseif($Probe -eq 'rows'){
                Save-Frame beginRows
                function Show-RowMenu([int]$y,[string]$frame){
                    Send-Pointer 0x204 2 448 $y
                    Send-Pointer 0x205 0 448 $y
                    Start-Sleep -Milliseconds 440
                    Save-Frame $frame
                }
                Show-RowMenu 227 rowMenu
                Send-Pointer 0x200 0 500 243
                Start-Sleep -Milliseconds 590
                Save-Frame submenu
                Send-WindowClick 626 326
                Start-Sleep -Milliseconds 540
                Save-Frame levelThree
                Start-Sleep -Milliseconds 540
                Send-WindowKey 27
                Start-Sleep -Milliseconds 520
                Save-Frame numbered
                Send-WindowKey 116
                Start-Sleep -Milliseconds 600
                Save-Frame unlevelled
                Show-RowMenu 227 choosing
                Send-WindowClick 495 268
                Save-Frame selecting
                Show-RowMenu 227 zero
                Send-WindowKey 27
                Send-WindowClick 405 228
                Send-WindowKey 27
                Save-Frame cancelledPick
                Show-RowMenu 227 again
                Send-WindowClick 495 268
                Start-Sleep -Milliseconds 540
                Send-WindowClick 405 228
                Send-WindowClick 397 267
                Save-Frame picked
                Show-RowMenu 228 confirmRows
                Send-WindowClick 500 270
                Start-Sleep -Milliseconds 550
                Save-Frame removed
                Send-WindowKey 116
                Start-Sleep -Milliseconds 700
                Save-Frame returned
                Send-WindowKey 117
                Start-Sleep -Milliseconds 700
                Save-Frame redone
                Send-WindowKey 121
                Start-Sleep -Milliseconds 900
                Save-Frame savedRows
            }elseif($resume){
                Save-Frame reopened
                if($Probe -eq 'save-keys'){Send-WindowKey 121}else{Send-WindowClick 1090 428}
                Start-Sleep -Milliseconds 850
                Save-Frame committed
            }else{
                Save-Frame edit
                Send-ChatText '正确'
                if($Probe -eq 'currency'){Send-ChatText '￥x€'}
                if($Probe -in 'invalid','repair'){
                    Send-ChatText ' $\bogus{a}$ '
                    Start-Sleep -Milliseconds 630
                    Send-WindowClick 1090 388
                    if($Probe -eq 'repair'){Start-Sleep -Milliseconds 3400}
                    Start-Sleep -Milliseconds 1500
                    Save-Frame invalid
                    return
                }
                Save-Frame typed
                Send-WindowKey 13
                Start-Sleep -Milliseconds 680
                Save-Frame split
                if($Probe -eq 'keys'){
                    Send-WindowKey 8
                    Start-Sleep -Milliseconds 650
                    Save-Frame merged
                    Send-WindowKey 116
                    Start-Sleep -Milliseconds 650
                    Save-Frame undone
                    Send-WindowKey 117
                    Start-Sleep -Milliseconds 650
                    Save-Frame redone
                    Send-WindowKey 116
                    Start-Sleep -Milliseconds 620
                }
                Send-ChatText '再次'
                Save-Frame more
                Send-WindowKey 27
                Save-Frame blur
            }
        }
    }
    if($Scene -eq 'math' -and $Restore){
        function Save-Formula([string]$frame){
            Send-Pointer 0x200 0 155 406
            Start-Sleep -Milliseconds 560
            Save-Frame $frame
        }
        Save-Formula typeset
        Send-WindowClick 518 226
        Save-Formula preview
        Send-WindowKey 27
        Save-Formula closed
        Send-WindowClick 592 359
        Save-Formula cjk
        Send-WindowClick 395 403
        Save-Formula hidden
        Send-WindowClick 394 404
        Save-Formula shown
        Send-WindowClick 1060 192
        Send-WindowKey 35
        Save-Formula bottom
        Send-WindowClick 522 546
        Save-Formula missing
        Send-WindowKey 27
        Send-WindowClick 441 546
        Save-Formula cross
        Send-WindowKey 27
        $xy=([int](441*$scale))+([int](546*$scale) -shl 16)
        [void][WindowCheck]::PostMessage($hwnd,0x200,0,$xy)
        foreach($click in 1..2){
            [void][WindowCheck]::PostMessage($hwnd,0x201,1,$xy)
            [void][WindowCheck]::PostMessage($hwnd,0x202,0,$xy)
            Start-Sleep -Milliseconds 70
        }
        Start-Sleep -Milliseconds 800
        Save-Formula jumped
        if($env:TEXEED_GPUI_CAPTURE -eq 'd3d'){
            Set-Content "$state/read-selection" 1
            Send-Drag 348 548 610 582 selected
            $selected=Get-Content "$state/selection.txt" -Raw
            $expected='多项式在行末继续排版 $f(x)=a_1 x+a_2 x^2+a_3 x^3+a_4 x^4+a_5 x^5+a_6 x^6+a_7 x^7+a_8 x^8+\frac{1+x}{1-x}+(p+q)^2+a_9 x^9$，然后继续正文。'
            if($selected.Trim() -cne $expected){throw "Unexpected multiline selection $selected"}
            Write-Output 'Verified wrapped TeX, full selection, references and jump.'
        }
    }
    if($Scene -eq 'unlock' -and $Restore -and $Probe -in 'base','current'){
        # Prior versions use equal columns. Identify the actual checkbox by
        # the two bright edges on its empty middle row, before collecting samples.
        $bitmap=[Drawing.Bitmap]::new("$fixture/restored.png")
        try{
            $x=foreach($candidate in 645,778){
                $edges=foreach($dx in -11..11){
                    $c=$bitmap.GetPixel([int](($candidate+$dx)*$bitmap.Width/1200),[int](291*$bitmap.Height/760))
                    if($c.R -gt 104){$dx}
                }
                if(@($edges).Count -and $edges[0] -lt -4 -and $edges[-1] -gt 4){$candidate}
            }
            if(@($x).Count -ne 1){throw "Cannot identify practice checkbox at $x"}
        }finally{$bitmap.Dispose()}
        foreach($step in 1..22){
            Send-WindowClick $x 291
            Start-Sleep -Milliseconds 140
        }
        Start-Sleep -Milliseconds 510
        Save-Frame "$Probe-after"
    }
    if($Scene -eq 'unlock' -and $Restore -and $Probe -in 'uploads','upload-return'){
        function Read-UploadState([int]$Pending,[int]$Entries,[string]$Reason,[bool]$Paused=$true){
            $path="$fixture/upload.json"
            if(Test-Path $path){Remove-Item -LiteralPath $path}
            Send-WindowKey 123
            $until=(Get-Date).AddSeconds(5)
            while(!(Test-Path $path) -and (Get-Date) -lt $until){Start-Sleep -Milliseconds 60}
            $snap=Get-Content $path -Raw|ConvertFrom-Json
            if($snap.pending -ne $Pending -or $snap.reads -ne $Pending -or $snap.entries.Count -ne $Entries -or
                $snap.queue.Paused -ne $Paused -or $snap.queue.PauseReason -notmatch $Reason -or $snap.queue.Items.Count -ne 1 -or
                $snap.queue.Items[0].Id -ne 'old' -or $snap.queue.Items[0].State -ne 'pending' -or
                $snap.queue.Items[0].Prompt -ne '待发' -or $snap.queue.Items[0].Entries.Count -ne 0 -or
                $snap.draft -ne '未发送' -or $snap.locked -or $snap.turns -ne 1){
                throw "Upload state mismatch ($Pending / $Entries / $Reason) in $path"
            }
            foreach($entry in $snap.entries){
                $origin=$entry.__texeed_form_attachment_origin_v1
                if($origin.TurnId -ne 't1' -or $origin.ConversationId -ne 'c1' -or $origin.FieldId -ne 'source' -or
                    $origin.Purpose -ne '核对资料' -or !$entry.Selected -or $entry.Files.Count -ne 1){throw "Wrong attachment origin in $path"}
            }
            $snap
        }
        function Start-Upload([string]$Name){
            Set-Content "$fixture/form-upload-test" "$Name.txt"
            Set-Content "$fixture/$Name.hold" 'wait'
            if($Name -ne 'missing'){Set-Content "$fixture/$Name.txt" "fixture $Name"}
            Send-WindowKey 112
            Start-Sleep -Milliseconds 425
        }
        function Complete-Upload([string]$Name){
            Remove-Item -LiteralPath "$fixture/$Name.hold"
            Start-Sleep -Milliseconds 750
        }
        Set-Content "$fixture/form-upload-test" 'cancel'
        if($Probe -eq 'uploads'){
            Send-WindowKey 112
            Start-Sleep -Milliseconds 440
            $null=Read-UploadState 0 0 '待核对'
            Start-Upload one
            Send-WindowKey 113
            if((Read-UploadState 1 0 '待核对').status -notmatch '读取表单附件'){throw 'Resume not blocked'}
            Send-WindowKey 115
            Send-WindowKey 114
            $null=Read-UploadState 1 0 '待核对' $false
            foreach($key in 116..119){
                Send-WindowKey $key
                if((Read-UploadState 1 0 '待核对' $false).status -notmatch '读取表单附件'){throw "Action $key not blocked"}
            }
            Save-Frame pending
            Complete-Upload one
            $null=Read-UploadState 0 1 '不包含新附件'
            Save-Frame added
            Start-Upload missing
            Start-Upload second
            $null=Read-UploadState 2 1 '不包含新附件'
            Complete-Upload missing
            $null=Read-UploadState 1 1 '不包含新附件'
            Complete-Upload second
            $null=Read-UploadState 0 2 '未能添加'
            Save-Frame failed
        }else{
            $null=Read-UploadState 0 2 '未能添加'
            Save-Frame uploadRestored
        }
    }
    if($Scene -eq 'unlock' -and $Restore -and $Probe -in 'ownline','numbers'){
        Save-Frame first
        $pt=New-Object WindowCheck+Rect
        if(![WindowCheck]::ClientToScreen($hwnd,[ref]$pt)){throw 'Missing client origin'}
        $xy=(([int](580*$scale)+$pt.Left) -band 0xffff) -bor (([int](305*$scale)+$pt.Top) -shl 16)
        if($Probe -eq 'numbers'){
            Send-WindowClick 580 305
            foreach($count in 12,82){
                foreach($step in 1..$count){
                    [void][WindowCheck]::PostMessage($hwnd,0x20a,(-120 -shl 16),$xy)
                    Start-Sleep -Milliseconds 15
                }
                Start-Sleep -Milliseconds 520
                Save-Frame "wheel$count"
            }
            Send-WindowClick 540 391
            Send-ChatText 'X'
            Save-Frame typed
            Send-ChatText ('资料'*20)
            Save-Frame lastLine
        }else{
            Send-WindowClick 1012 228
            Send-ChatText 'one'
            Send-WindowClick 996 319
            Send-ChatText 'first'
            Send-WindowKey 13
            Send-ChatText 'second'
            Send-WindowClick 996 481
            Send-ChatText 'three'
            Save-Frame wideAnswers
            Send-WindowClick 476 555
            Send-ChatText 'four'
            Send-WindowClick 441 593
            Send-ChatText 'five'
            Send-Pointer 0x200 0 580 305
            foreach($step in 1..11){
                [void][WindowCheck]::PostMessage($hwnd,0x20a,(-120 -shl 16),$xy)
                Start-Sleep -Milliseconds 15
            }
            Start-Sleep -Milliseconds 520
            Save-Frame bottom
            Send-WindowClick 428 433
            Send-ChatText 'six'
            Send-WindowClick 665 527
            Send-ChatText 'seven'
            Send-WindowClick 819 527
            Send-ChatText 'eight'
            Save-Frame cellsAnswered
        }
        $script:freeBounds=$true
        [void][WindowCheck]::SetWindowPos($hwnd,1,0,0,[int](785*$scale),[int](760*$scale),18)
        Start-Sleep -Milliseconds 1200
        Save-Frame reduced
        Copy-Item "$fixture/reduced.png" "$fixture/$Probe-narrow.png" -Force
        [void][WindowCheck]::SetWindowPos($hwnd,1,0,0,[int]($width*$scale),[int](760*$scale),18)
        Start-Sleep -Milliseconds 1150
        $script:freeBounds=$false
        Save-Frame expanded
        Copy-Item "$fixture/expanded.png" "$fixture/$Probe-expanded.png" -Force
    }
    if($Scene -eq 'unlock' -and $Restore -and $Probe -eq 'graded-fields'){
        Save-TestFields info
        Save-Frame annotatedFields
    }
    if($Scene -eq 'unlock' -and $Restore -and $Probe -eq 'aliases'){
        Save-Frame aliasStart
        Send-WindowClick 399 321
        Send-WindowClick 438 679
        Save-Frame otherValue
        Send-WindowClick 446 321
        Send-WindowClick 347 351
        Send-WindowClick 438 679
        Save-Frame sharedValue
        Send-WindowClick 439 190
        Send-ChatText 'single'
        Send-WindowClick 419 245
        Send-ChatText 'multi'
        Send-WindowClick 438 679
        Start-Sleep -Milliseconds 650
        Save-Frame syncedFields
    }
    if($Scene -eq 'unlock' -and $Restore -and $Probe -eq 'conflict'){
        Send-Pointer 0x200 0 705 244
        Start-Sleep -Milliseconds 1250
        Save-Frame sharedKey
        Send-WindowClick 705 244
        Send-WindowKey 9
        Send-WindowKey 13
        Save-Frame editable
        Send-WindowClick 705 244
        Send-ChatText '42'
        Send-Pointer 0x200 0 645 291
        Start-Sleep -Milliseconds 1250
        Save-Frame secondKey
        Send-WindowClick 645 291
        Send-WindowClick 440 671
        Save-Frame assigned
    }
    if($Scene -eq 'unlock' -and $Restore -and $Probe -eq 'keys'){
        Send-WindowClick 571 244
        Send-WindowKey 9
        Send-WindowKey 13
        Send-WindowClick 571 244
        Save-Frame tabStart
        foreach($step in 1..6){
            Send-WindowKey 9
            Start-Sleep -Milliseconds 135
        }
        Save-Frame tabEnd
        Send-WindowKey 35
        Send-ChatText '7'
        foreach($step in 1..6){
            Send-WindowKey 115
            Start-Sleep -Milliseconds 135
        }
        Save-Frame tabBack
    }
    if($Scene -eq 'unlock' -and $Restore -and $Probe -eq 'rich'){
        Start-Sleep -Milliseconds 4500
        Save-Frame rich
        Send-Drag 473 456 1092 456 columns
        Send-WindowClick 891 245
        Send-ChatText '12'
        Send-WindowClick 553 349
        Send-ChatText '5'
        Send-WindowClick 1111 291
        Send-WindowClick 506 672
        Start-Sleep -Milliseconds 500
        Save-Frame answers
    }
    if($Scene -eq 'unlock' -and $Restore -and $Probe -eq 'reread'){
        Start-Sleep -Milliseconds 2000
        Save-Frame savedFields
        Send-Drag 356 245 452 245 richSelected
    }
    if($Scene -eq 'unlock' -and $Restore -and $Probe -eq 'wide'){
        Send-Drag 465 267 1080 267 slide
        Send-WindowClick 1090 244
        Save-Frame last
        Send-WindowKey 9
        Send-WindowKey 13
        Save-Frame wideReopened
        Send-WindowClick 1090 244
        Send-ChatText '7'
        Send-WindowClick 444 675
        Save-Frame wideEdited
    }
    if($Scene -eq 'unlock' -and $Restore -and !$Probe){
        foreach($field in @(@('text',795,244),@('reason',466,302),@('radio',357,380),@('check',358,409),@('file',395,441))){
            $name,$x,$y=$field
            Send-WindowClick $x $y
            Save-Frame $name
            Send-WindowKey 27
            Save-Frame "$name-closed"
        }
        Send-WindowKey 32
        Save-Frame action
        Send-WindowKey 13
        Save-Frame reopened
    }
    if($Scene -eq 'sections' -and $Restore){
        function Save-Heading([string]$Frame){
            Send-Pointer 0x200 0 166 422
            Start-Sleep -Milliseconds 475
            Save-Frame $Frame
        }
        if(!$Probe){
            Send-WindowClick 433 301
            Send-ChatText '42'
            Send-WindowClick 436 682
            Save-Heading answer
            Send-WindowClick 415 263
            Save-Heading inner
            Send-WindowClick 399 191
            Save-Heading outer
            Send-WindowClick 399 191
            Save-Heading returned
        }else{
            Save-Heading persisted
            Send-WindowClick 415 263
            Save-Heading exposed
        }
    }
    if($Scene -eq 'fold' -and $Restore -and !$Probe){
        function Send-DoubleClick([int]$x,[int]$y){
            $xy=([int]($x*$scale))+([int]($y*$scale) -shl 16)
            [void][WindowCheck]::PostMessage($hwnd,0x200,0,$xy)
            foreach($click in 1..2){
                [void][WindowCheck]::PostMessage($hwnd,0x201,1,$xy)
                [void][WindowCheck]::PostMessage($hwnd,0x202,0,$xy)
                Start-Sleep -Milliseconds 60
            }
            Start-Sleep -Milliseconds 545
        }
        Save-Frame 'separate'
        Send-WindowClick 490 194
        Save-Frame 'single'
        Send-WindowKey 13
        Save-Frame 'joined'
        Send-WindowKey 32
        Save-Frame 'expanded'
        Send-DoubleClick 440 98
        Send-Pointer 0x200 0 138 344
        Save-Frame 'grouped'
    }
    if($Scene -eq 'reading' -and $Probe -in 'base','current'){
        Save-Frame "$Probe-first"
        foreach($sample in 1..22){
            $target=if($sample%2){504}else{433}
            Send-WindowClick $target 54
            Start-Sleep -Milliseconds 500
            if($sample -eq 1){Save-Frame "$Probe-second"}
        }
        Save-Frame "$Probe-return"
    }
    if($Scene -eq 'reading' -and $Probe -eq 'cold'){
        Save-Frame 'cold'
        $db=(Get-ChildItem "$state/ai/projects/*.db").FullName
        $hash=(Get-FileHash $db).Hash
        foreach($step in 1..5){
            $a=if($step -eq 5){475}else{145}
            $b=620-$a
            Send-Pointer 0x204 2 650 $a
            Send-Pointer 0x201 3 650 $a
            Send-Pointer 0x200 3 650 $b
            Send-Pointer 0x202 2 650 $b
            Send-Pointer 0x205 0 650 $b
            Save-Frame "move-$step"
        }
        Start-Sleep -Milliseconds 1250
        Save-Frame 'still'
        Send-WindowClick 687 292
        Send-WindowKey 33
        Save-Frame 'page-up'
        Send-WindowKey 34
        Save-Frame 'page-down'
        $pt=New-Object WindowCheck+Rect
        if(![WindowCheck]::ClientToScreen($hwnd,[ref]$pt)){throw 'Missing client origin'}
        $xy=(([int](687*$scale)+$pt.Left) -band 0xffff) -bor (([int](292*$scale)+$pt.Top) -shl 16)
        foreach($direction in 1,-1){
            foreach($step in 1..12){
                [void][WindowCheck]::PostMessage($hwnd,0x20a,(($direction*120) -shl 16),$xy)
                Start-Sleep -Milliseconds 12
            }
            Start-Sleep -Milliseconds 490
            Save-Frame "wheel-$direction"
        }
        if((Get-FileHash $db).Hash -ne $hash){throw 'Reading changed the transcript database'}
        Send-WindowClick 504 54
        Send-WindowClick 650 274
        Send-WindowKey 34
        Save-Frame 'other-chat'
        Send-WindowClick 433 54
        Save-Frame 'back'
    }
    if($Scene -eq 'reading' -and $Restore -and $Probe -eq 'narrow-read'){
        Save-Frame narrowRead
        $width=1200
        [void](Get-TestBounds)
        Start-Sleep -Milliseconds 1600
        Save-Frame wideRead
    }
    if($Scene -eq 'reading' -and $Restore -and $Probe -eq 'resize-read'){
        # Move well into the current turn and allow the position sidecar to flush.
        Send-WindowClick 647 287
        Send-WindowKey 34
        Start-Sleep -Milliseconds 1600
        Save-Frame savedRead
        $width=900
        [void](Get-TestBounds)
        Start-Sleep -Milliseconds 1700
        Save-Frame resizedRead
    }
    if($Scene -eq 'reading' -and $Restore -and $Probe -eq 'find'){
        Set-Content "$fixture/find-test" 'find'
        Send-WindowKey 119
        Start-Sleep -Milliseconds 500
        Save-Frame findBox
        Send-ChatText 'NeedLe'
        Start-Sleep -Milliseconds 600
        Save-Frame foundQuestion
        Send-WindowClick 1167 88
        Save-Frame foundAnswer
        Send-WindowClick 1167 88
        Save-Frame wrapped
        Send-WindowClick 1137 88
        Save-Frame previous
        Send-WindowKey 119
        Start-Sleep -Milliseconds 400
        Send-ChatText 'nomatch'
        Save-Frame missing
        Send-WindowKey 27
        Send-ChatText '新'
        Save-Frame continued
    }
    if($Scene -eq 'reading' -and $Probe -eq 'return'){
        Send-WindowClick 504 54
        Save-Frame 'restored-other'
    }
    if($Scene -eq 'history' -and $Restore -and !$Probe){
        Send-WindowClick 422 20
        Save-Frame 'menu'
        Send-Pointer 0x200 0 432 118
        Start-Sleep -Milliseconds 1450
        Save-Frame recentHint
        Send-WindowKey 35
        Send-WindowKey 13
        Save-Frame 'library'
        Send-WindowClick 1157 725
        Save-Frame 'next'
        Send-WindowClick 414 103
        Send-ChatText 'needle'
        Start-Sleep -Milliseconds 250
        Save-Frame 'search'
        Send-WindowClick 375 179
        Start-Sleep -Milliseconds 800
        Save-Frame 'opened'
        Send-WindowClick 457 54
        Start-Sleep -Milliseconds 450
        Send-WindowClick 385 138
        Save-Frame 'protected'
        Send-WindowClick 379 179
        Send-WindowClick 379 179
        Save-Frame 'rename'
        Send-ChatText 'Edited'
        Send-WindowKey 13
        Save-Frame 'renamed'
        Send-WindowClick 418 104
        1..6|ForEach-Object {Send-WindowKey 8}
        Send-ChatText '答案 1'
        Start-Sleep -Milliseconds 250
        Send-WindowClick 386 139
        Save-Frame 'selected'
        Send-WindowClick 524 139
        Start-Sleep -Milliseconds 380
        Save-Frame 'deleted'
        Send-WindowClick 553 55
        Send-WindowClick 553 55
        Save-Frame 'rename-tab'
        Send-WindowKey 27
        Send-WindowClick 422 20
        Send-WindowClick 419 84
        Save-Frame 'project-settings'
    }
    if($Scene -eq 'attachments' -and $Restore -and !$Probe){
        Send-WindowClick 422 20
        Save-Frame 'menu'
        Send-WindowClick 421 117
        Save-Frame 'question'
        Send-WindowClick 400 226
        Save-Frame 'controls'
        Send-WindowKey 27
        Send-WindowClick 320 731
        Save-Frame 'add'
        Send-WindowKey 27
        Send-WindowClick 411 632
        Save-Frame tray
        Send-WindowClick 779 375
        Save-Frame 'removed'
        Send-WindowClick 395 419
        Send-WindowClick 395 481
        Send-WindowClick 395 588
        Save-Frame 'empty'
        Send-WindowClick 395 419
        Send-WindowClick 395 481
        Save-Frame 'waiting'
        Send-WindowClick 395 588
        Send-WindowKey 27
        Send-WindowClick 484 262
        Start-Sleep -Milliseconds 620
        Save-Frame 'confirmed'
        Send-WindowClick 1152 737
        Start-Sleep -Milliseconds 620
        Save-Frame 'received'
    }
    if($Scene -eq 'recovery' -and !$Restore){
        Send-WindowClick 422 20
        Send-WindowClick 418 57
        Send-ChatText 'recovery'
        Send-WindowClick 1160 735
        Start-Sleep -Milliseconds 500
        Send-WindowClick 418 244
        Send-ChatText 'answer'
        Save-Frame 'ready'
        Send-WindowClick 478 286
        Save-Frame 'overload'
        Send-WindowClick 1160 735
        Start-Sleep -Milliseconds 1500
        Save-Frame 'aborted'
        if((Get-Content "$state/sent.jsonl").Count -ne 3){throw "A stopped request was retried"}
        Send-WindowClick 438 663
        Send-ChatText 'draft￥€'
        Send-WindowClick 590 301
        Start-Sleep -Milliseconds 600
        Save-Frame 'recovered'
    }
    if($Scene -eq 'grade' -and !$Restore){
        Send-WindowClick 422 20
        Send-WindowClick 418 57
        Send-ChatText 'grade'
        Send-WindowClick 1160 735
        Start-Sleep -Milliseconds 500
        Save-Frame 'exercise'
        Send-WindowClick 446 223
        Send-ChatText '5'
        Send-WindowClick 354 255
        Send-WindowClick 443 670
        Send-ChatText '请批改'
        Send-WindowClick 1160 735
        Start-Sleep -Milliseconds 500
        Save-Frame 'graded'
        Save-TestFields initialGrade
        Send-Pointer 0x200 0 553 218
        Start-Sleep -Milliseconds 900
        Save-Frame 'comment'
        Send-WindowClick 415 224
        Send-WindowKey 35
        Send-WindowKey 8
        Send-ChatText '4'
        Save-Frame 'revised'
        Save-TestFields changedGrade
        Send-WindowClick 443 670
        Send-ChatText '下一步'
        Send-WindowClick 1160 735
        Start-Sleep -Milliseconds 550
        Save-Frame 'resubmitted'
    }
    if($Scene -eq 'queue' -and !$Restore){
        Send-WindowClick 422 20
        Send-WindowClick 418 57
        Send-ChatText 'queue'
        Send-WindowClick 1160 735
        Start-Sleep -Milliseconds 550
        Invoke-Decision { Send-WindowClick 565 230 }
        Start-Sleep -Milliseconds 400
        Save-Frame 'running'
        foreach($name in 'first','second','third'){
            if($name -eq 'second'){Send-WindowClick 564 632;Save-Frame excluded}
            Send-WindowClick 427 676
            Send-ChatText $name
            Send-WindowClick 1169 698
        }
        Save-Frame 'enqueued'
        Send-Drag 369 540 395 604 'moved'
        Send-WindowClick 1084 540
        Send-WindowKey 35
        Send-ChatText '-edited'
        Save-Frame 'edit-queue'
        Send-WindowClick 1158 539
        Save-Frame 'saved-queue'
        Send-WindowClick 1134 569
        Start-Sleep -Milliseconds 550
        Save-Frame 'converted'
        Send-WindowClick 564 632
        Save-Frame included
        Send-WindowClick 421 676
        Send-ChatText 'guide'
        Send-WindowClick 1168 675
        Start-Sleep -Milliseconds 1600
        Save-Frame 'advanced'
        Send-WindowClick 421 676
        Send-ChatText 'later'
        Send-WindowClick 1169 698
        Send-WindowClick 421 676
        Send-ChatText 'unknown'
        Send-WindowClick 1168 675
        Send-WindowClick 421 676
        Send-ChatText 'draft'
        Start-Sleep -Milliseconds 1400
        Save-Frame 'paused'
    }
    if($Scene -eq 'legacy' -and $Probe -eq 'send'){
        Send-WindowClick 1160 735
        Start-Sleep -Milliseconds 2200
        Save-Frame sent
    }
    if($Scene -eq 'live' -and !$Restore){
        Send-WindowClick 422 20
        Send-WindowClick 418 57
        Send-ChatText 'live'
        Send-WindowClick 1160 735
        Save-Frame pending
        Start-Sleep -Milliseconds 3200
        foreach($frame in 0..5){
            Save-Frame "active-$frame"
            Start-Sleep -Milliseconds 240
        }
        Set-Content "$state/live-end" 'commit'
        Start-Sleep -Milliseconds 2800
        Save-Frame completed
    }
    if($Scene -eq 'stream' -and $Probe -eq 'crash'){
        if(!$Restore){
            Send-WindowClick 422 20
            Send-WindowClick 418 57
            Send-ChatText 'checkpoint'
            Send-WindowClick 1160 735
            Send-WindowClick 424 668
            Send-ChatText 'unsent'
            Start-Sleep -Milliseconds 1750
            Save-Frame checkpoint
            node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state journal
            if($LASTEXITCODE -or $proc.HasExited -or $proc.Path -ne $exe){throw 'Expected isolated application with two saved chunks'}
        }else{
            Send-WindowClick 422 20
            Save-Frame recent
            Send-WindowClick 426 117
            Save-Frame recovered
        }
    }elseif($Scene -eq 'stream' -and !$Restore){
        Send-WindowClick 422 20
        Send-WindowClick 418 57
        Send-ChatText 'stream'
        Send-WindowClick 1160 735
        Start-Sleep -Milliseconds 430
        Invoke-Decision {Save-Frame 'decision';Send-WindowClick 565 230}
        Save-Frame 'disconnect'
        Start-Sleep -Milliseconds 1100
        Save-Frame 'service'
        Start-Sleep -Milliseconds 1950
        Save-Frame 'partial'
        Start-Sleep -Milliseconds 1850
        Save-Frame 'complete'
        Send-WindowClick 434 676
        Send-ChatText 'halt'
        Send-WindowClick 1160 735
        Start-Sleep -Milliseconds 340
        Save-Frame 'processing'
        Send-WindowClick 1160 735
        Send-WindowClick 424 668
        Send-ChatText 'unsent'
        Save-Frame 'aborted'
        Send-WindowClick 590 454
        Start-Sleep -Milliseconds 1550
        Save-Frame 'auth-failure'
        Send-Pointer 0x201 1 590 544
        Send-Pointer 0x200 1 697 544
        Send-Pointer 0x202 0 697 544
        Send-WindowKey 32
        [void][WindowCheck]::PostMessage($hwnd,0x100,32,1)
        1..5|ForEach-Object {[void][WindowCheck]::PostMessage($hwnd,0x100,32,1073741825); Start-Sleep -Milliseconds 90}
        [void][WindowCheck]::PostMessage($hwnd,0x101,32,-1073741823)
        Start-Sleep -Milliseconds 300
        Save-Frame 'held'
        if((Get-Content "$state/sent.jsonl").Count -ne 6){throw 'Space triggered retry or server error repeated'}
        Send-WindowKey 13
        Start-Sleep -Milliseconds 700
        Save-Frame 'retried'
    }
    if($Scene -eq 'models' -and !$Restore){
        Send-WindowClick 422 20
        Send-WindowClick 418 57
        Send-ChatText 'models'
        Save-Frame 'ready'
        Send-WindowClick 375 735
        Save-Frame 'permission'
        Send-WindowClick 390 728
        Send-WindowClick 420 737
        Save-Frame 'effort'
        Send-WindowClick 454 728
        Save-Frame 'chosen'
        Send-WindowClick 1160 735
        Start-Sleep -Milliseconds 520
        Save-Frame 'asked'
        Send-WindowClick 1098 737
        Save-Frame 'models'
        Send-WindowClick 1102 726
        Save-Frame 'second'
        Send-WindowClick 404 245
        Send-ChatText 'yes'
        Send-WindowClick 481 285
        Start-Sleep -Milliseconds 500
        Save-Frame 'resumed'
        Send-WindowClick 423 682
        Send-ChatText 'next'
        Send-WindowClick 1160 735
        Start-Sleep -Milliseconds 500
        Save-Frame 'new-turn'
        Send-WindowClick 423 682
        Send-ChatText 'retained'
        Send-WindowClick 323 737
        Send-WindowClick 366 700
        Start-Sleep -Milliseconds 400
        Send-WindowClick 1160 735
        Save-Frame 'unavailable'
        Send-WindowClick 422 20
        Send-WindowClick 418 57
        Send-ChatText 'fresh'
        Save-Frame 'fresh'
    }
    if($Scene -eq 'decision'){
        Send-WindowClick 422 20
        Send-WindowClick 418 57
        Send-ChatText 'decide'
        Send-WindowClick 1148 730
        Start-Sleep -Milliseconds 380
        if($Probe -eq 'stop'){
            Invoke-Decision {Save-Frame pendingDecision}
            Send-WindowClick 1160 735
            Start-Sleep -Milliseconds 1100
            $child=[IntPtr]([long](Get-Content "$state/decision-hwnd" -Raw))
            $id=[uint32]0
            if([WindowCheck]::GetWindowThreadProcessId($child,[ref]$id) -and $id -eq $proc.Id){throw 'Stale prompt after Stop'}
        }else{
            Invoke-Decision {Save-Frame 'ask'; Send-WindowClick 565 230}
            Start-Sleep -Milliseconds 380
            Invoke-Decision {
                Send-WindowClick 645 230
                Send-ChatText 'alternate'
                Start-Sleep -Milliseconds 510
                Save-Frame feedback
            }
            Send-WindowClick 427 676
            Send-ChatText 'retained'
            Save-Frame concurrentDraft
            Invoke-Decision { Send-WindowClick 645 230 }
            Start-Sleep -Milliseconds 400
            Invoke-Decision {
                if($LightTheme){
                    $pt=New-Object WindowCheck+Rect
                    if(![WindowCheck]::ClientToScreen($hwnd,[ref]$pt)){throw 'Missing decision origin'}
                    $xy=(([int](683*$scale)+$pt.Left) -band 0xffff) -bor (([int](20*$scale)+$pt.Top) -shl 16)
                    [void][WindowCheck]::PostMessage($hwnd,0xa1,20,$xy)
                    [void][WindowCheck]::PostMessage($hwnd,0xa2,20,$xy)
                }else{[void][WindowCheck]::PostMessage($hwnd,0x10,0,0)}
            }
        }
        Start-Sleep -Milliseconds 450
        Save-Frame 'answered'
    }
    if($Scene -eq 'budget'){
        if(!$Restore){
            Send-WindowClick 422 20
            Send-WindowClick 418 57
            Start-Sleep -Milliseconds 500
        }
        $questions=if($Probe -eq 'edit'){'budget-edit'}elseif($Restore){'budget-third','budget-work'}else{'budget-start','budget-two'}
        foreach($question in $questions){
            # The composer includes top padding. Place the caret on the first
            # line beyond the restored four-character draft, then append.
            Send-WindowClick 510 667
            Send-ChatText $question
            Send-WindowClick 1160 735
            $until=(Get-Date).AddSeconds(14)
            while(!(Test-Path "$state/$question-done") -and (Get-Date) -lt $until){Start-Sleep -Milliseconds 100}
            Start-Sleep -Milliseconds 1100
            Save-Frame $question
            if(!(Test-Path "$state/$question-done")){throw "No final response for $question"}
        }
        if($Restore -and !$Probe){Send-WindowClick 430 655;Send-ChatText '保留草稿';Save-Frame draft}
    }
    if($Scene -eq 'proof' -and !$Restore){
        Send-WindowClick 422 20
        Send-WindowClick 418 57
        Send-ChatText "proof-$Probe"
        Send-WindowClick 1160 735
        $until=(Get-Date).AddSeconds(22)
        while(!(Test-Path "$state/observed") -and (Get-Date) -lt $until){Start-Sleep -Milliseconds 100}
        Start-Sleep -Milliseconds 2450
        Save-Frame answered
        if($Probe -eq 'repair'){
            Send-WindowClick 389 196
            Save-Frame expanded
            Send-WindowClick 389 196
            Save-Frame collapsed
        }
        Send-WindowClick 461 655
        Send-ChatText '下一问'
        Save-Frame retained
    }
    if($Scene -eq 'host'){
        if($Probe -notin 'tex','readonly','consent'){
            Send-WindowClick 448 92
            Send-WindowKey 35
            Send-ChatText '未保存'
        }
        Send-WindowClick 422 20
        Send-WindowClick 418 57
        Send-ChatText "project-$Probe"
        if($Probe -eq 'consent'){
            Send-WindowClick 375 735
            Send-WindowClick 390 695
        }
        if($Probe -eq 'readonly'){
            Send-WindowClick 375 735
            Save-Frame permission
            Send-WindowClick 390 728
            Save-Frame chosen
        }
        Send-WindowClick $(if($Probe -eq 'tex'){708}else{1160}) 735
        if($Probe -eq 'consent'){
            Start-Sleep -Milliseconds 1400
            Invoke-Decision {
                Save-Frame approval
                $y=Get-DecisionRow
                Send-WindowClick 350 ($y-42)
                Start-Sleep -Milliseconds 550
                Save-Frame detail
                Send-WindowClick 350 ($y-42)
                Start-Sleep -Milliseconds 550
                Send-WindowClick 403 $y
            }
            Start-Sleep -Milliseconds 660
            Invoke-Decision {Save-Frame once; Send-WindowClick 474 (Get-DecisionRow)}
            Start-Sleep -Milliseconds 1900
            Invoke-Decision {Save-Frame similar; Send-WindowClick 555 (Get-DecisionRow)}
            Start-Sleep -Milliseconds 3500
            Invoke-Decision {
                Save-Frame changedCommand
                Send-WindowClick 645 (Get-DecisionRow)
                Send-ChatText '先说明'
                Start-Sleep -Milliseconds 720
                Save-Frame feedback
                Send-WindowClick 655 (Get-DecisionRow)
            }
        }
        if($Probe -eq 'stop'){
            $until=(Get-Date).AddSeconds(10)
            while(!(Test-Path "$project/ready.txt") -and (Get-Date) -lt $until){Start-Sleep -Milliseconds 100}
            if(!(Test-Path "$project/ready.txt")){Save-Frame timeout; throw 'Command did not start'}
            Send-WindowClick 333 54
            Send-WindowClick 448 92
            Send-WindowKey 35
            Send-ChatText '禁止'
            Save-Frame locked
            Send-WindowClick 1069 746
            Send-WindowKey 118
            Save-Frame stillLocked
            Send-WindowClick 132 20
            Save-Frame lockedMenu
            Send-WindowKey 27
            Send-WindowKey 123
            $source=Get-Content "$fixture/source.json" -Raw|ConvertFrom-Json
            if(!$source.readonly -or $source.text -ne '# 第一个例子未保存'){throw "Read-only Markdown changed $source"}
            Send-WindowClick 455 54
            Send-WindowClick 1160 735
            Start-Sleep -Milliseconds 1000
            Save-Frame stopped
            Send-WindowClick 333 54
            Send-WindowClick 448 92
            Send-WindowKey 35
            Send-ChatText '恢复'
            Send-WindowKey 123
            $source=Get-Content "$fixture/source.json" -Raw|ConvertFrom-Json
            Save-Frame editable
            if($source.readonly -or $source.text -ne '# 第一个例子未保存恢复'){throw "Editing still disabled $source"}
            Send-WindowKey 121
            Start-Sleep -Milliseconds 710
        }else{
        $until=(Get-Date).AddSeconds(30)
        while(!(Test-Path "$state/observed") -and (Get-Date) -lt $until){Start-Sleep -Milliseconds 200}
        Start-Sleep -Milliseconds 850
        Save-Frame answered
        Send-ChatText '下一问'
        Save-Frame draft
        Send-WindowClick 333 54
        Save-Frame document
        if($Probe -eq 'undo'){
            $step=0
            foreach($expected in '第二个例子未保存','第一个例子未保存','第二个例子未保存','第三个例子未保存'){
                if($step++ -lt 2){Send-WindowKey 116}else{Send-WindowKey 117}
                Send-WindowKey 123
                $text=(Get-Content "$fixture/source.json" -Raw|ConvertFrom-Json).text
                if($text -ne "# $expected"){throw "Unexpected undo step $step $text"}
            }
        }
        }
    }
    if($Scene -eq 'mention' -and $Restore){
        Set-Content "$project/notes folder/lesson.txt" 'edited after selection'
        Send-WindowClick 1148 730
        Start-Sleep -Milliseconds 1300
        Save-Frame sent
        Send-WindowClick 484 662
        Send-ChatText 'follow up'
        Send-WindowClick 1148 730
        Start-Sleep -Milliseconds 1300
        Save-Frame followup
    }
    if($Scene -eq 'mention' -and !$Restore){
        Send-WindowClick 422 20
        Send-WindowClick 418 57
        Send-ChatText 'abc@lesson'
        Save-Frame mail
        Send-ChatText ' @LeSS'
        Start-Sleep -Milliseconds 450
        Save-Frame choices
        Send-WindowKey 40
        Save-Frame second
        Send-WindowKey 13
        Save-Frame file
        Send-ChatText '@"notes f'
        Save-Frame folder
        Send-WindowKey 9
        Save-Frame selected
        if($Probe -eq 'keys'){
            Send-WindowKey 120
            Send-WindowKey 8
            Save-Frame removed
            Send-WindowKey 116
            Save-Frame undo
            Send-WindowKey 117
            Save-Frame redo
            Send-WindowKey 116
            Save-Frame again
        }
        Send-WindowKey 35
        Send-ChatText '@exer'
        Send-WindowKey 27
        Save-Frame escaped
        Send-ChatText ' @lesson.m'
        Save-Frame mouse
        Send-WindowClick 362 622
        Save-Frame clicked
        Send-WindowClick 408 630
        Save-Frame links
        Send-WindowClick 403 590
        Send-WindowClick 769 507
        Save-Frame ready
    }
    if($Scene -eq 'ai' -and !$Restore){
        Send-WindowClick 422 20
        Save-Frame 'ai-menu'
        Send-WindowClick 418 57
        Send-ChatText 'explain'
        Save-Frame 'composed'
        if($Probe -eq 'resize'){
            function Find-ComposerEdge([string]$frame){
                $img=[Drawing.Bitmap]::new("$fixture/$frame.png")
                try{
                    $sample=[Drawing.Bitmap]::new("$fixture/composed.png")
                    try{$border=$sample.GetPixel([int](680*$scale),[int](644*$scale)).Name}finally{$sample.Dispose()}
                    foreach($y in 707..162){
                        if($img.GetPixel([int](680*$scale),[int]($y*$scale)).Name -eq $border){return $y}
                    }
                    throw "Editor edge missing in $frame"
                }finally{$img.Dispose()}
            }
            1..4|ForEach-Object{Send-WindowKey 13}
            Send-ChatText 'Z'
            Save-Frame overflowDraft
            if((Find-ComposerEdge overflowDraft) -ne 644){throw 'Typing grew the composer'}
            Send-Drag 680 647 680 513 taller
            if((Find-ComposerEdge taller) -ne 510){throw 'Expected a 134 DIP expansion'}
            Send-Drag 680 513 680 111 maximum
            $upper=Find-ComposerEdge maximum
            if($upper -lt 274 -or $upper -gt 290){throw "Editor limit mismatch $upper"}
            Send-Drag 680 ($upper+3) 680 731 minimum
            $lower=Find-ComposerEdge minimum
            if($lower -lt 654 -or $lower -gt 685){throw "Editor minimum mismatch $lower"}
            Send-Drag 680 ($lower+3) 680 ($lower+3-40) normal
            if((Find-ComposerEdge normal) -ne 644){throw 'Editor did not return to three rows'}
            1..5|ForEach-Object{Send-WindowKey 8}
            Save-Frame resumedDraft
        }
        if($Probe -eq 'answers'){
            if(Test-Path "$fixture/answers-build"){Remove-Item -LiteralPath "$fixture/answers-build"}
            Set-Content "$fixture/answers-test" 'answers'
            Set-Content "$state/form-only" 'answers'
            function Test-AnswerFocus([bool]$composer){
                Send-WindowKey 123
                $info=Get-Content "$fixture/answers.json" -Raw|ConvertFrom-Json
                if($null -eq $info.focus -or $info.composer -ne $composer -or $info.building){throw "Unexpected answer focus $($info|ConvertTo-Json)"}
                return ($info.pdf -join ',')
            }
            $beforePdf=Test-AnswerFocus $true
            Send-WindowKey 119
        }else{Send-WindowClick 1148 730}
        Start-Sleep -Milliseconds 450
        Save-Frame 'first'
        if($Probe -eq 'current'){
            for($toggle=0;$toggle -lt 22;$toggle++){
                Send-WindowClick 354 347
                Start-Sleep -Milliseconds 130
            }
        }
        Send-WindowClick 431 273
        Send-WindowClick 354 347
        Send-WindowClick 433 309
        Send-ChatText '3'
        if($Probe -eq 'answers'){
            if((Test-AnswerFocus $false) -ne $beforePdf){throw 'Unexpected change before answer'}
            Send-WindowKey 119
            Start-Sleep -Milliseconds 650
            if((Test-AnswerFocus $false) -ne $beforePdf -or (Test-Path "$fixture/answers-build")){throw 'Answer triggered compilation'}
        }
        Save-Frame 'valid'
        if(@(Get-Content "$state/sent.jsonl").Count -ne 2){throw 'Selection started a response'}
        Send-WindowClick 506 371
        Start-Sleep -Milliseconds 410
        Save-Frame 'second'
        Send-WindowClick 447 474
        Send-ChatText 'why'
        Save-Frame 'multi'
        Send-WindowClick 505 565
        Start-Sleep -Milliseconds 410
        Save-Frame 'exercise'
        Send-WindowClick 837 488
        Send-ChatText '42'
        Send-WindowClick 645 535
        Send-WindowClick 455 665
        if($Probe -ne 'answers'){Send-ChatText 'check'}
        Save-Frame 'filled'
        if(!$Probe){
            Send-Pointer 0x207 16 834 489
            Send-Pointer 0x208 0 834 489
            Save-Frame protectedAnswer
        }
        Send-WindowClick 1152 733
        Start-Sleep -Milliseconds 440
        Save-Frame 'submitted'
        Send-WindowClick 786 285
        Save-Frame 'unlock'
        Send-WindowKey 9
        Save-Frame 'unlockFocus'
        Send-WindowKey 27
        Save-Frame 'unlockDismissed'
        if($LightTheme){
            Send-WindowKey 9
            Save-Frame 'unlockAgain'
            Send-WindowKey 13
        }else{
            Send-WindowClick 645 332
            Save-Frame 'unlockCheck'
            Send-WindowClick 745 356
        }
        Save-Frame 'unlocked'
        Send-WindowClick 839 285
        Send-ChatText '1'
        Send-WindowClick 434 669
        Send-ChatText 'draft'
        Save-Frame 'retained'
    }
    if($Scene -eq 'measure'){
        for($i=0;$i -lt 22;$i++){
            Send-WindowClick 20 94
            if($i -eq 0){Save-Frame "$Probe-open"}
            if($i -eq 1){Save-Frame "$Probe-closed"}
        }
        # Allow the last callback to drain even under background frame throttling.
        Start-Sleep -Milliseconds 650
    }
    if($Scene -eq 'project'){
        Send-WindowClick 20 94
        Send-Pointer 0x204 2 105 270
        Send-Pointer 0x205 0 105 270
        Send-WindowClick 157 286
        Start-Sleep -Milliseconds 4400
        Save-Frame 'second'
        Send-WindowClick 100 91
        foreach($ch in 'PART'.ToCharArray()){[void][WindowCheck]::PostMessage($hwnd,0x102,[int]$ch,1)}
        Start-Sleep -Milliseconds 300
        Save-Frame 'filter'
        Send-WindowClick 130 214
        Save-Frame 'shared'
        Send-WindowClick 607 55
        Save-Frame 'eye-second'
        Send-WindowClick 100 91
        Send-WindowKey 27
        Send-WindowClick 113 214
        Save-Frame 'expanded'
        Send-WindowClick 130 270
        Save-Frame 'solo'
        Send-WindowClick 697 55
        Save-Frame 'eye-first'
        Send-Pointer 0x204 2 100 353
        Send-Pointer 0x205 0 100 353
        Save-Frame 'file-menu'
        Send-WindowClick 145 372
        Save-Frame 'rename'
        foreach($ch in 'edited'.ToCharArray()){[void][WindowCheck]::PostMessage($hwnd,0x102,[int]$ch,1)}
        Start-Sleep -Milliseconds 200
        Save-Frame 'typed'
        Send-WindowKey 13
        Start-Sleep -Milliseconds 450
        Save-Frame 'renamed'
        Send-Pointer 0x204 2 100 298
        Send-Pointer 0x205 0 100 298
        Send-WindowClick 145 345
        Save-Frame 'priority'
    }
    if($Scene -eq 'exports'){
        Send-WindowClick 60 20
        foreach($vk in 35,38,38,39){Send-WindowKey $vk}
        Save-Frame menu
        Send-WindowKey 123
        $info=Get-Content "$fixture/exports.json" -Raw|ConvertFrom-Json
        if($info.panel -ne 'Some(Export)' -or $info.active -ne 1 -or $info.labels.Count -ne 3){throw "Export menu state $($info|ConvertTo-Json -Depth 6)"}
        $want=@('a\main.tex（无 PDF）','main.tex（上次成功版本）…','z\main.tex（上次成功版本）…')
        foreach($i in 0..2){
            if($info.labels[$i][0] -cne $want[$i] -or $info.labels[$i][1] -ne ($i -gt 0)){throw "Wrong export labels $($info|ConvertTo-Json -Depth 6)"}
        }
        Send-WindowKey 40
        Send-WindowKey 123
        if((Get-Content "$fixture/exports.json" -Raw|ConvertFrom-Json).active -ne 2){throw "Could not select inactive preview"}
        Send-WindowKey 27
        Send-WindowKey 27
        Send-Pointer 0x204 2 788 55
        Send-Pointer 0x205 0 788 55
        Save-Frame tab
        Send-WindowKey 27
        Send-Pointer 0x204 2 985 335
        Send-Pointer 0x205 0 985 335
        Save-Frame body
        Send-WindowKey 27
    }
    if($Scene -eq 'corners' -and !$Restore){
        Send-Drag 788 55 8 48 northwest
        Send-Drag 788 55 1186 48 northeast
        Send-Drag 788 414 14 747 southwest
        Send-Drag 788 414 1186 747 southeast
        Send-Drag 470 414 901 236 together
        Send-Drag 967 55 14 747 apart
        Send-Drag 522 397 522 480 linked
        Send-WindowKey 40
        Save-Frame stepped
    }
    if($Scene -eq 'corners' -and $Restore){
        Send-Drag 358 55 945 245 releaseLeft
        Send-Drag 968 55 918 628 returnFirst
        Send-Drag 790 55 896 636 releaseRight
    }
    if($Scene -eq 'dock' -and !$Restore){
        Send-WindowClick 20 94
        Save-Frame 'files'
        Send-WindowClick 110 270
        Save-Frame 'source-only'
        Send-Pointer 0x204 2 110 270
        Send-Pointer 0x205 0 110 270
        Save-Frame 'entry-menu'
        Send-WindowClick 154 286
        Start-Sleep -Milliseconds 4000
        Save-Frame 'two'
        Send-Drag 320 56 603 56 cancel -Cancel
        Send-Drag 320 56 603 56 swap
        Send-Drag 930 56 510 110 upper
        Send-Drag 320 410 970 715 lower
        Send-Drag 740 300 785 300 resize
        Send-WindowClick 110 242
        Save-Frame 'markdown'
        Send-WindowClick 315 413
        Save-Frame 'four'
    }
    if($Scene -eq 'dock' -and $Restore){
        Send-Drag 320 56 970 210 merge
        Send-WindowClick 368 56
        Save-Frame 'eye'
        Send-Pointer 0x204 2 820 55
        Send-Pointer 0x205 0 820 55
        Save-Frame 'menu'
        Send-WindowKey 35
        Save-Frame 'menu-end'
        Send-WindowKey 27
        Send-Pointer 0x207 16 977 56
        Send-Pointer 0x208 0 977 56
        Save-Frame 'closed'
        Send-WindowClick 864 412
        Save-Frame 'reopened'
    }
    if($Scene -eq 'invert'){
        function Read-Colors{
            if(Test-Path "$fixture/invert.json"){Remove-Item -LiteralPath "$fixture/invert.json"}
            Send-WindowKey 123
            Get-Content "$fixture/invert.json" -Raw|ConvertFrom-Json
        }
        $paths=@("$state/renamed/main.pdf","$state/renamed/other.pdf","$state/settings.json")
        $hashes=(Get-FileHash -LiteralPath $paths).Hash -join ','
        Send-WindowClick 242 223
        $before=Read-Colors
        if($before.focused -ne 'main.tex'){throw 'Left preview lacks focus'}
        Send-WindowKey 112
        Send-WindowKey 113
        Start-Sleep -Milliseconds 950
        Save-Frame left
        $a=Read-Colors
        if(!($a.papers|Where-Object file -eq 'main.tex').inverted -or ($a.papers|Where-Object file -eq 'other.tex').inverted){throw "Repeat or wrong preview $($a|ConvertTo-Json -Depth 6)"}
        foreach($n in 0,1){
            if(($a.papers[$n].offset -join ',') -ne ($before.papers[$n].offset -join ',') -or $a.papers[$n].zoom -ne $before.papers[$n].zoom){throw 'Temporary colors moved a preview'}
        }
        Send-WindowClick 98 740
        Start-Sleep -Milliseconds 440
        Send-ChatText 2
        Send-WindowKey 13
        Start-Sleep -Milliseconds 750
        Save-Frame next
        Send-WindowClick 98 740
        Start-Sleep -Milliseconds 380
        Send-WindowKey 114
        $field=Read-Colors
        if(($field.papers|Where-Object file -eq 'main.tex').page -ne 2){throw 'Page change did not reach page two'}
        if($field.active -ne 'other.tex' -or $field.focused -ne 'main.tex'){throw "Wrong target $($field|ConvertTo-Json -Depth 5)"}
        Send-WindowKey 112
        Start-Sleep -Milliseconds 740
        Save-Frame returned
        $after=Read-Colors
        if(($after.papers|Where-Object file -eq 'main.tex').page -ne ($field.papers|Where-Object file -eq 'main.tex').page -or ($after.papers|Where-Object inverted)){throw 'Page field did not toggle its own preview'}
        Send-WindowClick 696 57
        Send-WindowKey 112
        Start-Sleep -Milliseconds 790
        Save-Frame right
        Send-WindowClick 96 56
        Send-WindowKey 112
        Save-Frame source
        $b=Read-Colors
        if($b.focused -or !($b.papers|Where-Object file -eq 'other.tex').inverted){throw 'Source key changed PDF'}
        if(((Get-FileHash -LiteralPath $paths).Hash -join ',') -ne $hashes){throw 'Temporary colors wrote settings or PDF'}
        Send-WindowKey 115
        Save-Frame refreshTheme
        if(!((Read-Colors).papers|Where-Object file -eq 'other.tex').inverted){throw 'Theme refresh reset the override'}
    }
    if($Scene -eq 'pages' -and !$Restore){
        if($Probe -eq 'track'){
            Send-WindowClick 1185 601
            Save-Frame trackDown
            Send-WindowClick 1185 90
            Send-Pointer 0x200 0 811 109
            Start-Sleep -Milliseconds 930
            Save-Frame trackTop
            Send-Pointer 0x200 0 1185 126
            Send-Pointer 0x201 1 1185 126
            Send-Pointer 0x200 1 1185 641
            Save-Frame trackMoving
            Send-Pointer 0x202 0 1185 641
            Send-Pointer 0x200 0 811 109
            Start-Sleep -Milliseconds 1100
            Save-Frame trackStop
            Send-WindowClick 893 229
            Send-WindowKey 36
            Start-Sleep -Milliseconds 960
            Save-Frame trackReturn
            Send-Pointer 0x200 0 1185 655
            Send-Pointer 0x201 1 1185 655
            Start-Sleep -Milliseconds 1720
            Save-Frame trackHeld
            Send-Pointer 0x202 0 1185 655
            Send-Pointer 0x200 0 811 109
            Send-WindowKey 36
            Start-Sleep -Milliseconds 790
            Save-Frame trackRelease
        }
        Send-WindowClick 787 739
        [void][WindowCheck]::PostMessage($hwnd,0x102,51,1)
        Start-Sleep -Milliseconds 220
        Save-Frame 'typed'
        Send-WindowKey 13
        Start-Sleep -Milliseconds 600
        Save-Frame 'jump'
        [void][WindowCheck]::PostMessage($hwnd,0x102,50,1)
        Start-Sleep -Milliseconds 200
        Send-WindowClick 477 135
        Start-Sleep -Milliseconds 350
        Save-Frame 'blur'
        Send-WindowClick 900 250
        Send-WindowKey 35
        Save-Frame 'end'
        Send-WindowKey 36
        Save-Frame 'home'
        $trace=Get-Content "$fixture/stdout.txt" -Raw
        if(!$trace -or !$trace.Contains('navigation end modified=false preview=true') -or !$trace.Contains('navigation home modified=false preview=true')){
            throw "PDF navigation did not receive both unmodified keys with preview focus. $trace"
        }
        Send-WindowClick 787 739
        [void][WindowCheck]::PostMessage($hwnd,0x102,50,1)
        Start-Sleep -Milliseconds 200
        Send-WindowKey 13
        Send-WindowClick 476 154
        Save-Frame 'before-close'
    }
    if($Scene -eq 'draft'){
        Send-WindowClick 20 94
        Send-WindowClick 357 84
        Send-WindowKey 36
        [void][WindowCheck]::PostMessage($hwnd,0x102,32,1)
        Start-Sleep -Milliseconds 510
        Save-Frame 'unsaved'
        Send-Pointer 0x207 16 315 56
        Send-Pointer 0x208 0 315 56
        Start-Sleep -Milliseconds 200
        Save-Frame 'hidden'
        Send-WindowClick 110 214
        Save-Frame 'returned'
        $early=(Get-Content $file -First 1).StartsWith(' ')
        Start-Sleep -Milliseconds 6100
        Save-Frame 'saved'
        if($early -or !(Get-Content $file -First 1).StartsWith(' ')){throw 'Expected a pending draft followed by live save'}
    }
    if($Scene -eq 'narrow' -and $Probe -eq 'levels'){
        Send-WindowClick 54 20
        Save-Frame root
        Send-WindowKey 37
        Save-Frame leftRoot
        Send-WindowKey 40
        Send-WindowKey 40
        Send-WindowKey 39
        Save-Frame view
        Send-WindowKey 40
        Save-Frame ordinary
        Send-WindowKey 39
        Save-Frame rightOrdinary
        Send-WindowKey 36
        Send-WindowKey 13
        Save-Frame first
        Send-WindowKey 35
        Save-Frame last
        Send-WindowClick 48 56
        Save-Frame hovered
        Send-Pointer 0x200 0 500 56
        Save-Frame returned
        Send-WindowKey 37
        Save-Frame up
        Send-WindowKey 27
        Save-Frame closed
        Send-WindowClick 54 20
        Send-WindowKey 13
        Save-Frame files
        $width=880
        Start-Sleep -Milliseconds 510
        [void](Get-TestBounds)
        Start-Sleep -Milliseconds 570
        Save-Frame expanded
        Send-WindowKey 27
        Save-Frame afterEscape
    }elseif($Scene -eq 'narrow' -and $Probe -eq 'recents'){
        $script:freeBounds=$true
        [void][WindowCheck]::SetWindowPos($hwnd,1,0,0,[int]($width*$scale),[int](480*$scale),18)
        Start-Sleep -Milliseconds 800
        Save-Frame first
        Save-TestFields before
        foreach($n in 1..22){
            Send-WindowKey 9
            Start-Sleep -Milliseconds 65
        }
        Send-WindowKey 32
        Save-Frame checked
        Save-TestFields active
        $pt=New-Object WindowCheck+Rect
        [void][WindowCheck]::ClientToScreen($hwnd,[ref]$pt)
        $xy=(([int](290*$scale)+$pt.Left) -band 0xffff) -bor (([int](228*$scale)+$pt.Top) -shl 16)
        Send-Pointer 0x200 0 290 228
        foreach($step in 1..6){
            [void][WindowCheck]::PostMessage($hwnd,0x20a,(120 -shl 16),$xy)
            Start-Sleep -Milliseconds 35
        }
        Start-Sleep -Milliseconds 650
        Save-Frame scrolledUp
        Send-WindowKey 9
        Save-Frame tenth
        foreach($step in 1..3){Send-WindowKey 9;Start-Sleep -Milliseconds 100}
        Send-WindowKey 13
        Start-Sleep -Milliseconds 580
        Save-Frame removed
        Save-TestFields after
    }elseif($Scene -eq 'narrow' -and $Probe -eq 'focus'){
        Save-Frame home
        foreach($id in 'open','new','ai','check'){
            Send-WindowKey 9
            Save-Frame $id
        }
        Send-WindowKey 32
        Save-Frame selected
        foreach($id in 'path','second','other','all','clear','delete','tutorial'){
            Send-WindowKey 9
            Save-Frame $id
        }
        Send-WindowKey 13
        Save-Frame tutorialPage
        Send-WindowKey 32
        Save-Frame returnPage
    }elseif($Scene -eq 'narrow'){
        Send-WindowClick 540 730
        Save-Frame next
        Send-WindowClick 54 20
        Save-Frame top
        Send-WindowClick 158 114
        Save-Frame view
        Send-WindowClick 156 86
        Save-Frame themes
        Send-WindowKey 27
        Save-Frame back
        Send-WindowClick 88 58
        Save-Frame parent
        Send-WindowKey 27
        Save-Frame closed
    }
    if($Scene -eq 'fullscreen'){
        $script:freeBounds=$true
        Send-WindowKey 122
        Start-Sleep -Milliseconds 820
        Save-Frame entered
        Start-Sleep -Milliseconds 2100
        Save-Frame hidden
        Send-Pointer 0x200 0 120 4
        Save-Frame below
        Send-Pointer 0x200 0 120 3
        Save-Frame edge
        Send-WindowKey 27
        Save-Frame dismissed
        Send-Pointer 0x200 0 200 1
        Save-Frame again
        $rect=Get-TestBounds
        Send-WindowClick ([int](($rect.Right-$rect.Left)/$scale)-51) 18
        Start-Sleep -Milliseconds 900
        Save-Frame restored
        if(((Get-TestBounds).Right-(Get-TestBounds).Left) -ne [int]($width*$scale)){throw "Fullscreen restore button failed"}
        $script:freeBounds=$false
    }
    if($Scene -eq 'alt'){
        Set-Content "$fixture/alt-test" 'keys'
        Send-WindowKey 113
        Save-Frame chord
        Send-WindowKey 112
        Save-Frame focused
        Send-WindowKey 40
        Save-Frame opened
        Send-WindowKey 112
        Save-Frame hidden
        Send-WindowKey 114
        Save-Frame view
        Send-WindowKey 39
        Save-Frame cascade
        Send-WindowKey 37
        Save-Frame parent
        Send-WindowClick 663 18
        Save-Frame dismissed
    }
    if($Scene -eq 'title' -and $Probe -eq 'themes' -and !$Restore){
        function Show-Themes{
            Send-WindowClick 207 20
            Send-Pointer 0x200 0 222 57
            Start-Sleep -Milliseconds 500
        }
        Show-Themes
        Save-Frame choices
        Send-WindowClick 504 115
        Save-Frame custom
        $prefs=Get-Content "$state/settings.json" -Raw | ConvertFrom-Json
        if($prefs.ThemeId -ne 'bamboo' -or !$prefs.InvertPdfColors){throw 'Custom dark theme not applied'}
        $lightThemeFile='{"id":"bamboo","name":"青竹","isDark":false,"colors":{"EditorBackground":"#FFF4DD","EditorForeground":"#113023","Ink":"#113023","PanelBackground":"#F9EDD8","SidebarBackground":"#E2EADB","Muted":"#396258","Accent":"#126549","ChatQuestionBackground":"#EAE8D8"}}'
        Set-Content $theme $lightThemeFile -Encoding utf8NoBOM
        Show-Themes
        Send-WindowClick 524 152
        Save-Frame reloaded
        Show-Themes
        Set-Content $theme '{"id":"bamboo","name":"失败","colors":{"Invalid":"#000000"}}' -Encoding utf8NoBOM
        Send-WindowClick 524 152
        Save-Frame rejected
        Set-Content $theme $lightThemeFile -Encoding utf8NoBOM
    }
    if($Scene -eq 'title' -and $Probe -ne 'themes' -and !$Restore){
        function Edit-Alias([string]$Name){
            $xy=([int](760*$scale))+([int](20*$scale) -shl 16)
            [void][WindowCheck]::PostMessage($hwnd,0x200,0,$xy)
            foreach($click in 1..2){
                [void][WindowCheck]::PostMessage($hwnd,0x201,1,$xy)
                [void][WindowCheck]::PostMessage($hwnd,0x202,0,$xy)
                Start-Sleep -Milliseconds 65
            }
            Start-Sleep -Milliseconds 540
            if($Name){Send-ChatText $Name}else{Send-WindowKey 8}
        }
        function Check-Alias([string]$Name){
            $data=Get-Content "$project/.texeed/project.json" -Raw|ConvertFrom-Json
            if($data.Name -ne $Name -or $data.Extra -ne 37){throw "Expected alias '$Name', found '$($data.Name)'"}
        }
        Edit-Alias '第一章'
        Save-Frame typing
        Send-WindowKey 13
        Save-Frame saved
        Check-Alias '第一章'
        Edit-Alias '撤回'
        Send-WindowKey 27
        Save-Frame cancel
        Check-Alias '第一章'
        Edit-Alias ''
        Send-WindowClick 480 123
        Save-Frame folder
        Check-Alias ''
        Send-WindowClick 207 20
        Save-Frame view
        Send-Pointer 0x200 0 222 57
        Start-Sleep -Milliseconds 450
        Save-Frame cascade
        foreach($x in 285,390,430,439,466,490){
            Send-Pointer 0x200 0 $x 57
            Start-Sleep -Milliseconds 70
        }
        Send-WindowClick 497 87
        Save-Frame chosen
    }
    if($Scene -eq 'keyboard' -and $Probe -eq 'hints'){
        Send-WindowClick 279 20
        Save-Frame typesetting
        Send-Pointer 0x200 0 319 178
        Start-Sleep -Milliseconds 1450
        Save-Frame liveHint
        Send-WindowKey 27
        Send-WindowClick 55 20
        Send-Pointer 0x200 0 101 141
        Start-Sleep -Milliseconds 460
        Save-Frame list
        Send-Pointer 0x200 0 369 143
        Start-Sleep -Milliseconds 1450
        Save-Frame pathHint
    }elseif($Scene -eq 'keyboard'){Send-WindowClick 207 20;Save-Frame 'view';Send-WindowKey 40;Send-WindowKey 13;Save-Frame 'theme';Send-WindowKey 40;Send-WindowKey 40;Send-WindowKey 13;Save-Frame 'changed'}
    if($Scene -eq 'light'){Send-WindowClick 55 668;Save-Frame 'selection';Send-WindowClick 198 672;Save-Frame 'removed'}
    if($Scene -eq 'editing'){[void][WindowCheck]::PostMessage($hwnd,0x102,37,1);Start-Sleep -Milliseconds 400;Save-Frame 'edited';Start-Sleep -Milliseconds 4000;Save-Frame 'failure';if(!(Get-Content -LiteralPath $file -First 1).StartsWith('%')){throw 'Live save missing'}}
    [pscustomobject]@{Scene=$Scene;Scale=$scale;FixtureForeground=$activation.Seen;FocusUnchanged=($foregroundBefore -eq [WindowCheck]::GetForegroundWindow());Memory=$proc.WorkingSet64;Cpu=$proc.TotalProcessorTime.TotalMilliseconds}
}finally{

    if($activation){$activation.Dispose()}
    if($frameRequest){$frameRequest.Dispose()}
    $env:TEXEED_GPUI_CAPTURE_ID=$previousCaptureId
    if($simulateCrash -and $proc -and !$proc.HasExited -and $proc.Path -eq $exe){$proc.Kill();$proc.WaitForExit()}
    if($gateway -and !$gateway.HasExited){$gateway.Kill();$gateway.WaitForExit()}
    $env:TEXEED_GPUI_TEST_MOTION,$env:TEXEED_GPUI_TEST_BACKGROUND,$env:TEXEED_GPUI_HOME,$env:RUST_BACKTRACE=$previousEnv
    if($proc -and !$proc.HasExited){
        if($Scene -in 'emphasis','spanselect','replace','sharedinput','caret','mixpaste','multi','source','command','reload','batch','flow','gaps','prose','manual','edges','fences','cells','celltools' -and !$sourceSaved){$proc.Kill()}else{[void]$proc.CloseMainWindow()}
        if(!$proc.WaitForExit(5000)){
            if($Scene -in 'code','table','host' -and $proc.Path -eq $exe){$proc.Kill();$proc.WaitForExit()}
            else{throw "Test window did not close. PID $($proc.Id)"}
        }
    }
    [void][WindowCheck]::SetThreadDpiAwarenessContext($old)
    Get-Content "$fixture/errors.txt" -Tail 16 -ErrorAction SilentlyContinue
}
if($simulateCrash){
    & $PSCommandPath -Scene stream -WaitMs 1500 -Restore $state -LightTheme:$LightTheme -Probe crash
    node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state crash
    if($LASTEXITCODE){throw 'Checkpoint recovery failed'}
    return
}
if($proc.ExitCode -ne 0){throw "TeXeed exited $($proc.ExitCode)"}
if($Scene -eq 'spanselect' -and !$Restore){
    & $PSCommandPath -Scene spanselect -WaitMs 1900 -LightTheme:$LightTheme -Restore $state
}
if($Scene -eq 'instant'){
    $actual=Get-Content $file -Raw
    foreach($expected in '今天开插入始**写作**','| 甲 | 170 |','| 乙改 | 第一行<br />第二行 |','结尾。继续','另起一段'){
        if(!$actual.Contains($expected)){throw "Missing Markdown edit $expected"}
    }
    if(!$actual.Replace([string][char]13,'').Contains("结尾。继续`n`n另起一段")){throw "Wrong paragraph separator"}
}
$settings=Get-Content "$state/settings.json" -Raw | ConvertFrom-Json
if($Scene -eq 'title' -and $Probe -ne 'themes' -and $settings.ThemeId -ne 'github-light-default'){throw 'Theme cascade did not change the theme'}
if($Scene -eq 'keyboard' -and $Probe -ne 'hints' -and $settings.ThemeId -ne 'github-light-default'){throw 'Theme did not change'}
if($Scene -eq 'light' -and $settings.RecentProjects.Count -ne 0){throw 'Recent items not removed'}

# Compare the actual PDF viewport rather than the page field or the scrollbar.
function Get-AnswerRows([string]$Name){
    $image=[Drawing.Bitmap]::new("$fixture/$Name.png")
    try{
        $last=0
        $scale=$image.Width/1200
        # At 760 DIP the body ends at y=614. The references divider and
        # attachment counts below it are compared as UI, not lines of prose.
        for($y=[int](176*$scale);$y -lt 614*$scale;$y++){
            for($x=[int](318*$scale);$x -lt 432*$scale;$x+=2){
                if($image.GetPixel($x,$y).G -gt 130){
                    if($y-$last -gt 3*$scale){$y/$scale}
                    $last=$y
                    break
                }
            }
        }
    }finally{$image.Dispose()}
}
function Compare-Region([string]$From,[string]$To,[double]$X,[double]$Y,[double]$W,[double]$H,[bool]$Equal=$true){
    $first=Get-PreviewPixels $From $X $Y $W $H
    $last=Get-PreviewPixels $To $X $Y $W $H
    if(($first -eq $last) -ne $Equal){throw "Unexpected region comparison $From -> $To at $X $Y, expected equal=$Equal"}
}
function Get-PreviewPixels([string]$Name,[double]$X=0.638,[double]$Y=0.12,[double]$W=0.337,[double]$H=0.82){
    $image=[Drawing.Bitmap]::new("$fixture/$Name.png")
    try{
        $left=[int]($image.Width*$X)
        $top=[int]($image.Height*$Y)
        $region=[Drawing.Rectangle]::new($left,$top,[int]($image.Width*$W),[int]($image.Height*$H))
        $crop=$image.Clone($region,$image.PixelFormat)
        $stream=[IO.MemoryStream]::new()
        try{
            $crop.Save($stream,[Drawing.Imaging.ImageFormat]::Png)
            [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($stream.ToArray()))
        }finally{$crop.Dispose();$stream.Dispose()}
    }finally{$image.Dispose()}
}
if($Scene -eq 'popupkeys'){
    foreach($entry in @(@('para',.362,.164),@('code',.362,.267),@('cell',.294,.151),@('source',.369,.241))){
        $n=$entry[0]
        Compare-Region $n "$n-93" $entry[1] $entry[2] .090 .20 $false
        Compare-Region "$n-93" "$n-119" $entry[1] $entry[2] .090 .20
    }
}
function Assert-Flag([string]$frame,[int]$left,[int]$top,[int]$width,[int]$height){
    $bitmap=[Drawing.Bitmap]::new("$fixture/$frame.png")
    try{
        $scale=$bitmap.Width/1200
        $red=0
        for($y=$top;$y -lt $top+$height;$y++){
            for($x=$left;$x -lt $left+$width;$x++){
                $c=$bitmap.GetPixel([int]($x*$scale),[int]($y*$scale))
                if($c.R -gt 160 -and $c.G -lt 85 -and $c.B -lt 85){$red++}
            }
        }
        if($red -lt 30){throw "Missing flag glyph in $frame near $left $top"}
    }finally{$bitmap.Dispose()}
}
if($Scene -eq 'caret' -and $Probe -eq 'emoji'){
    Assert-Flag emojis 373 78 40 29
    Compare-Region begin selected (361/1200) (80/760) (13/1200) (19/760) $false
    Compare-Region selected next (361/1200) (80/760) (13/1200) (19/760) $false
    Compare-Region begin removed (361/1200) (80/760) (13/1200) (19/760) $false
}
if($Scene -eq 'caret' -and $Probe -eq 'emoji-md'){
    Assert-Flag emojis 378 92 40 29
    Assert-Flag selectedCode 406 224 43 33
    Assert-Flag selectedCell 784 345 48 35
    Compare-Region emojis selectedCode (391/1200) (228/760) (11/1200) (17/760) $false
    Compare-Region emojis selectedCell (766/1200) (349/760) (17/1200) (20/760) $false
    Compare-Region begin selected (350/1200) (92/760) (11/1200) (17/760) $false
}
if($Scene -eq 'caret' -and $Probe -notin 'emoji','emoji-md'){
    # Each operation must change just the enabled entries and leave geometry stable.
    Compare-Region empty written .395 .253 .025 .023 $false
    Compare-Region empty written .395 .292 .025 .022
    Compare-Region empty afterUndo .395 .253 .025 .023
    Compare-Region empty afterUndo .395 .292 .025 .022 $false
    Compare-Region written afterRedo .395 .253 .025 .06
    Compare-Region empty afterUndo .294 .107 .029 .025
    Compare-Region empty written .294 .107 .029 .025 $false
    Compare-Region written afterRedo .294 .107 .029 .025
    Compare-Region focus1 written .258 .23 .028 .65 $false
    Compare-Region focus1 written .31 .23 .03 .65
}
if($Scene -eq 'keyboard' -and $Probe -eq 'hints'){
    Compare-Region typesetting liveHint 0.29 0.26 0.11 0.018 $false
    Compare-Region list pathHint 0.49 0.22 0.16 0.011 $false
}
if($Scene -eq 'fullscreen'){
    Compare-Region entered hidden 0.38 0.06 0.24 0.065 $false
    Compare-Region hidden below 0.01 0 0.3 0.045
    Compare-Region hidden edge 0.01 0 0.3 0.045 $false
    Compare-Region hidden dismissed 0.01 0 0.3 0.045
    Compare-Region edge again 0.01 0 0.06 0.045
    Compare-Region initial restored 0.01 0 0.3 0.045
}
if($Scene -eq 'alt'){
    Compare-Region initial chord 0.03 0 0.42 0.42
    Compare-Region initial focused 0.03 0 0.06 0.05 $false
    Compare-Region initial opened 0.04 0.06 0.17 0.25 $false
    Compare-Region initial hidden 0.03 0 0.42 0.42
    Compare-Region initial view 0.165 0.07 0.16 0.14 $false
    Compare-Region view cascade 0.39 0.06 0.15 0.17 $false
    Compare-Region view parent 0.16 0.06 0.18 0.15
    Compare-Region initial dismissed 0.03 0 0.42 0.42
}
if($Scene -eq 'narrow' -and $Probe -eq 'levels'){
    Compare-Region initial root .05 .08 .38 .15 $false
    Compare-Region root leftRoot .05 .08 .38 .15
    Compare-Region view ordinary .05 .10 .38 .08 $false
    Compare-Region ordinary rightOrdinary .05 .08 .38 .15
    Compare-Region first last .05 .063 .34 .026
    Compare-Region first last .05 .12 .38 .59 $false
    Compare-Region hovered returned .03 .061 .13 .029 $false
    Compare-Region hovered returned .03 .10 .58 .03
    Compare-Region view returned .05 .08 .38 .15
    Compare-Region root up .05 .06 .38 .12 $false
    Compare-Region initial closed .05 .08 .38 .15
    Compare-Region expanded afterEscape .05 .08 .38 .15
}elseif($Scene -eq 'narrow' -and $Probe -eq 'recents'){
    $expected=$config.RecentProjects[0..8]
    if(($settings.RecentProjects -join '|') -cne ($expected -join '|')){throw "Wrong selection after scrolling"}
    $before=Get-Content "$fixture/before.json" -Raw|ConvertFrom-Json
    $active=Get-Content "$fixture/active.json" -Raw|ConvertFrom-Json
    $after=Get-Content "$fixture/after.json" -Raw|ConvertFrom-Json
    foreach($frame in $before,$active,$after){
        $paths=if([object]::ReferenceEquals($frame,$after)){$expected}else{$config.RecentProjects}
        $toggles=@($frame|Where-Object Role -eq 'ControlType.CheckBox')
        $links=@($frame|Where-Object {$_.Role -eq 'ControlType.Button' -and $_.Name.StartsWith('打开项目：')})
        if($toggles.Count -ne $paths.Count -or $links.Count -ne $paths.Count){throw 'Missing recent project controls'}
        $hasSelection=[object]::ReferenceEquals($frame,$active)
        foreach($i in 0..($paths.Count-1)){
            $checked=if($hasSelection -and $i -eq 9){'On'}else{'Off'}
            if($toggles[$i].Name -cne "选择记录：$($paths[$i])" -or $links[$i].Name -cne "打开项目：$($paths[$i])" -or
               $toggles[$i].Checked -ne $checked){throw "Wrong accessible name or state at row $i"}
        }
        foreach($name in '打开文档','新建文档','AI 设置','全选','取消','删除'){
            $button=@($frame|Where-Object {$_.Name -eq $name -and $_.Role -eq 'ControlType.Button'})
            if($button.Count -ne 1 -or $button[0].Enabled -ne ($hasSelection -or $name -notin '取消','删除')){
                throw "Wrong welcome action state $name"
            }
        }
    }
    foreach($i in 1..10){
        if((Get-Content -LiteralPath $config.RecentProjects[$i-1] -Raw).Trim() -cne "# 样本 $i"){throw 'Recent document changed'}
    }
    Compare-Region first scrolledUp .036 .39 .025 .055
    Compare-Region first checked .039 .664 .022 .036 $false
    # The mouse still hovers over row two after scrolling. Compare the
    # thumb above that row and the check itself inside the focus area.
    Compare-Region first scrolledUp .941 .383 .018 .058
    Compare-Region first checked .941 .383 .018 .31 $false
    Compare-Region checked tenth .044 .675 .016 .020
    Compare-Region checked tenth .125 .66 .54 .042 $false
}elseif($Scene -eq 'narrow' -and $Probe -eq 'focus'){
    Compare-Region home open 0.022 0.072 0.136 0.05 $false
    Compare-Region open new 0.165 0.072 0.13 0.05 $false
    Compare-Region new ai 0.30 0.072 0.13 0.05 $false
    Compare-Region ai check 0.025 0.238 0.041 0.046 $false
    Compare-Region check selected 0.025 0.238 0.041 0.046 $false
    Compare-Region check selected 0.025 0.291 0.041 0.046
    Compare-Region selected path 0.09 0.24 0.50 0.035 $false
    Compare-Region path second 0.025 0.291 0.041 0.046 $false
    Compare-Region second other 0.09 0.295 0.50 0.035 $false
    Compare-Region other all 0.025 0.836 0.082 0.05 $false
    Compare-Region all clear 0.12 0.836 0.08 0.05 $false
    Compare-Region clear delete 0.22 0.836 0.08 0.05 $false
    Compare-Region delete tutorial 0.8 0.94 0.18 0.06 $false
    Compare-Region tutorial tutorialPage 0.06 0.18 0.84 0.62 $false
    Compare-Region tutorial returnPage 0 0.055 1 0.94
}elseif($Scene -eq 'narrow'){
    Compare-Region next top 0.04 0.08 0.4 0.16 $false
    Compare-Region top view 0.04 0.08 0.4 0.16 $false
    Compare-Region view themes 0.04 0.08 0.4 0.16 $false
    Compare-Region view back 0.06 0.18 0.43 0.057
    # The first enabled item has focus both on entry and after returning.
    Compare-Region view back 0.06 0.105 0.43 0.02
    Compare-Region top parent 0.06 0.18 0.43 0.08
    Compare-Region next closed 0.04 0.08 0.54 0.31
}
if($Scene -eq 'title' -and $Probe -eq 'themes'){
    if(!$settings.InvertPdfColors -or $settings.ThemeId -ne 'bamboo'){throw 'Reload changed PDF inversion or settings'}
    if(!$Restore){
        Compare-Region initial custom 0.51 0.28 0.22 0.21 $false
        Compare-Region custom reloaded 0.51 0.28 0.22 0.21 $false
        Compare-Region reloaded rejected 0.51 0.28 0.22 0.21
        & $PSCommandPath -Scene title -WaitMs 1500 -Probe themes -Restore $state
        Compare-Region reloaded restored 0.51 0.28 0.22 0.21
    }
}
if($Scene -eq 'corners' -and !$Restore){
    $layout=(Get-Content "$state/layouts/*.json" -Raw | ConvertFrom-Json).layout
    $layout|ConvertTo-Json -Depth 24|Set-Content "$fixture/grid.json"
    $columns=$layout.root.kind.Split.children
    if($layout.free -or $columns.Count -ne 2){throw "Expected two quarter-view columns"}
    $names='northwest','northeast','southwest','southeast'
    foreach($i in 0..3){
        $col=$columns[$i%2]
        $cells=$col.kind.Split.children
        $row=[int][math]::Floor($i/2)
        $active=$cells[$row].kind.Leaf.active.Preview
        if($cells.Count -ne 2 -or $null -eq $active -or $active -ne $i){throw "Wrong active PDF in cell $i"}
        $frame=[Drawing.Bitmap]::new("$fixture/$($names[$i])-cue.png")
        try{
            foreach($j in 0..3){
                $pt=$frame.GetPixel([int](@(542,919)[$j%2]*$frame.Width/1200),[int](@(202,620)[[math]::Floor($j/2)]*$frame.Height/760))
                $tinted=if($LightTheme){$pt.B-$pt.R -gt 24}else{$pt.R-$pt.B -gt 25}
                if($tinted -ne ($i -eq $j)){throw "Cue $i at cell $j has unexpected colour $pt"}
            }
        }finally{$frame.Dispose()}
    }
    if($columns[0].kind.Split.share -ne $columns[1].kind.Split.share -or $columns[0].kind.Split.share -lt .625){throw "Linked resize or Down key failed"}
    foreach($x in .35,.74){
        Compare-Region linked stepped $x .621 .16 .05 $false
        Compare-Region southeast apart $x .16 .16 .21
    }
    Compare-Region southeast together .70 .15 .19 .18 $false
    & $PSCommandPath -Scene corners -Restore $state -WaitMs 3000 -LightTheme:$LightTheme
    foreach($y in .10,.705){foreach($x in .30,.66){Compare-Region stepped restored $x $y .30 .19}}
    $final=(Get-Content "$state/layouts/*.json" -Raw | ConvertFrom-Json).layout.root.kind.Split.children
    if($final.Count -ne 2 -or !$final[0].kind.Leaf -or !$final[1].kind.Leaf -or $final[0].kind.Leaf.keys.Count -ne 2 -or $final[1].kind.Leaf.keys.Count -ne 3){throw "Corner collapse failed"}
    "Verified four corner targets, linked resize, keyboard step, restored pages, merge and collapse."
}
if($Scene -eq 'mention' -and !$Restore){
    Compare-Region mail choices 0.26 0.782 0.182 0.057 $false
    Compare-Region choices second 0.26 0.782 0.182 0.057 $false
    Compare-Region escaped mouse 0.26 0.81 0.182 0.026 $false
    if($Probe -eq 'keys'){
        Compare-Region removed redo 0.263 0.814 0.11 0.021
        Compare-Region selected undo 0.263 0.814 0.11 0.021
        Compare-Region removed undo 0.263 0.814 0.11 0.021 $false
    }
    node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state mention
    if($LASTEXITCODE){throw "Unexpected path selection"}
    & $PSCommandPath -Scene mention -WaitMs 1800 -LightTheme:$LightTheme -Probe $Probe -Restore $state
    node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state mention-sent
    if($LASTEXITCODE){throw "Unexpected path requests"}
}
if($Scene -eq 'legacy'){
    & "$PSScriptRoot/legacy-fixture.ps1" -State $state -Verify
    if(!$Restore -and $Probe -ne 'send'){
        & $PSCommandPath -Scene legacy -WaitMs 3500 -Restore $state -LightTheme:$LightTheme
    }
}
if($Scene -eq 'invert'){
    Compare-Region initial left .09 .19 .33 .46 $false
    Compare-Region initial left .55 .19 .39 .46
    Compare-Region left next .12 .17 .2 .2 $false
    Compare-Region left next .143 .967 .118 .024
    Compare-Region initial left .143 .967 .118 .024 $false
    Compare-Region initial returned .143 .967 .118 .024
    Compare-Region returned right .09 .19 .33 .46
    Compare-Region returned right .55 .19 .39 .46 $false
    Compare-Region right source .55 .19 .39 .46
    Compare-Region right refreshTheme .55 .19 .39 .46
    foreach($frame in 'initial','left','next','returned','right','source','refreshTheme'){
        $bitmap=[Drawing.Bitmap]::new("$fixture/$frame.png")
        try{
            foreach($x in 180,980){
                if($x -eq 180 -and $frame -in 'source','refreshTheme'){continue}
                $temporary=if($x -eq 180){$frame -in 'left','next'}else{$frame -in 'right','source','refreshTheme'}
                $paper=if($temporary -eq $LightTheme){'2C2525'}else{'FFFFFF'}
                $sample=$bitmap.GetPixel([int]($x*$scale),[int](127*$scale)).Name.Substring(2)
                if($sample -ne $paper){throw "$frame x=$x expected $paper, observed $sample"}
            }
        }finally{$bitmap.Dispose()}
    }
}
if($Scene -eq 'pages'){
    if($Probe -eq 'track'){
        Compare-Region initial trackTop .66 .12 .28 .75
        Compare-Region trackTop trackDown .66 .12 .28 .75 $false
        Compare-Region trackTop trackReturn .66 .12 .28 .75
        Compare-Region trackDown trackStop .66 .12 .28 .75 $false
        Compare-Region trackStop end .66 .12 .28 .75
        Compare-Region trackHeld end .66 .12 .28 .75
        Compare-Region trackRelease initial .66 .12 .28 .75
        Compare-Region trackMoving trackStop .986 .68 .006 .15 $false
        foreach($sample in @(@('trackTop',180),@('trackDown',410),@('trackMoving',612),@('trackStop',612),@('trackReturn',180))){
            $shot=[Drawing.Bitmap]::new("$fixture/$($sample[0]).png")
            try{
                $pixel=$shot.GetPixel([int]($shot.Width*1185/1200),[int]($shot.Height*$sample[1]/760))
                if([math]::Abs($pixel.R-$pixel.B) -lt 35){throw "Thumb disappeared in $($sample[0])"}
                if($sample[0] -eq 'trackMoving'){$lit=$pixel.R}
                if($sample[0] -eq 'trackStop' -and $lit-$pixel.R -lt 25){throw 'Thumb did not return to idle'}
            }finally{$shot.Dispose()}
        }
    }
    $frames=@('initial','jump','blur') | ForEach-Object { Get-PreviewPixels $_ }
    if(($frames | Sort-Object -Unique).Count -ne 3){throw 'Enter and blur did not reach three distinct PDF pages'}
}
if($Scene -eq 'editing' -and (Get-PreviewPixels 'initial') -ne (Get-PreviewPixels 'failure')){
    throw 'The last successfully rendered PDF changed after a compilation error'
}


if($Scene -eq 'budget'){
    node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state budget
    if($LASTEXITCODE){throw 'Summary did not match source context'}
    if(!$Restore){
        & $PSCommandPath -Scene budget -WaitMs 2200 -Restore $state -LightTheme:$LightTheme
        node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state budget-edit
        if($LASTEXITCODE){throw 'Isolated source revision failed'}
        & $PSCommandPath -Scene budget -WaitMs 2200 -Restore $state -Probe edit -LightTheme:$LightTheme
    }
}
if($Scene -eq 'proof'){
    node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state "proof-$Probe"
    if($LASTEXITCODE -or (Test-Path "$project/unexpected.tex")){throw 'Formula correction mismatch'}
    if(!$Restore -and $Probe -eq 'repair'){
        Compare-Region answered expanded 0.27 0.40 0.36 0.21 $false
        Compare-Region answered collapsed 0.27 0.40 0.36 0.21
    }
    if(!$Restore){ & $PSCommandPath -Scene proof -Restore $state -WaitMs 3200 -Probe $Probe -LightTheme:$LightTheme }
}
if($Scene -eq 'cache' -and !$Restore){
    $manifest=Get-ChildItem "$project/.texeed/preview" -Recurse -Filter 'preview.texeed-cache.json'|Select-Object -First 1
    if(!$manifest -or (Get-Content $manifest.FullName -Raw|ConvertFrom-Json).Version -ne 1){throw 'No reusable preview'}
    $time=$manifest.LastWriteTimeUtc
    $record=Get-ChildItem "$project/.texeed/build" -Recurse -Filter preview.fls|Select-Object -First 1
    if(!$record){throw 'Missing input recorder'}
    $config=Get-Content "$state/settings.json" -Raw|ConvertFrom-Json -AsHashtable
    foreach($mode in 'current','stale','failed','rebuilt'){
        if($mode -eq 'stale'){Set-Content "$project/body.tex" '\undefinedtexeedcommand'}
        if($mode -eq 'rebuilt'){Set-Content "$project/body.tex" 'Replaced after editing'}
        $config.LivePreview=$mode -ne 'stale'
        $config|ConvertTo-Json -Depth 20|Set-Content "$state/settings.json"
        & $PSCommandPath -Scene cache -WaitMs 4800 -Restore $state -Probe $mode -LightTheme:$LightTheme
        $changed=(Get-Item $manifest.FullName).LastWriteTimeUtc -ne $time
        if($changed -ne ($mode -eq 'rebuilt')){throw "Unexpected cache write in $mode"}
        Compare-Region initial $mode 0.65 0.135 0.31 0.67 (!$changed)
    }
    Compare-Region current stale 0.26 0.944 0.25 0.025 $false
    Compare-Region stale failed 0.26 0.944 0.25 0.025 $false
}
if($Scene -eq 'links'){
    Compare-Region initial footnote 0.36 0.256 0.13 0.08 $false
    Compare-Region initial dismissed 0.36 0.256 0.13 0.08
    foreach($case in @{name='title';match='## 速度的定义'},@{name='formula';match='$$v=2'},@{name='cross';match='## 平均 速度'},@{name='back';match='# 跳转测试'},@{name='again';match='## 平均 速度更新'}){
        $item=$results[$case.name]
        $idx=$item.text.IndexOf($case.match,[StringComparison]::Ordinal)
        if($idx -lt 0 -or $item.cursor -ne [Text.Encoding]::UTF8.GetByteCount($item.text.Substring(0,$idx))){throw "Link mismatch $case $item"}
    }
    if($results.unknown.status -ne '未找到标题或公式：missing' -or $results.unknown.cursor -ne $results.formula.cursor -or $changed.dirty){throw 'Unexpected missing link or undo state'}
}
if($Scene -eq 'media' -and $Probe -notin 'base','current'){
    $actual=(Get-Content $file -Raw).TrimEnd().Replace([char]13+'','')
    if($actual -cne ($text -join "`n").Replace('![速度]','![线图]')){throw "Unexpected image edit $actual"}
    Compare-Region initial edit 0.28 0.274 0.25 0.036 $false
    Compare-Region initial reading 0.53 0.30 0.15 0.10
    Compare-Region reading recolor 0.53 0.30 0.15 0.10 $false
    Compare-Region explorer enlarged .33 .49 .34 .13 $false
    Compare-Region explorer originalSize .33 .49 .34 .13
    if($Probe -eq 'keys'){
        Compare-Region zoom plus 0.36 0.42 0.04 0.13 $false
        Compare-Region initial closed 0.53 0.30 0.15 0.10
        if(!$raw.Contains('![示意 图](file:///')){throw "Source-mode drop failed $raw"}
        if($paste -notmatch '!\[图片\]\((assets/image-[a-z0-9]+\.png)\)' -or !(Test-Path -LiteralPath "$project/$($Matches[1])")){throw "Invalid bitmap $paste"}
        if(!$value.Contains('![示意 图](file:///') -or !$value.Contains('![logo](file:///') -or !$undo.Contains('![示意 图](file:///') -or $undo.Contains('![logo](file:///')){throw "Image drop or undo failed $value / $undo"}
    }
}
if($Scene -eq 'mdmath' -and !$Restore -and !$Probe){
    $actual=(Get-Content $file -Raw).TrimEnd().Replace([char]13+'','')
    if($actual -cne $text.Replace([char]13+'','').Replace('$s=v t$','$s=2vt$')){throw "Unexpected Markdown save $actual"}
    & $PSCommandPath -Scene mdmath -WaitMs 6600 -Restore $state -LightTheme:$LightTheme
    Compare-Region initial inline 0.46 0.247 0.07 0.034 $false
    Compare-Region initial rendered 0.46 0.21 0.07 0.04 $false
    Compare-Region rendered display 0.27 0.28 0.25 0.077 $false
    Compare-Region returned cell 0.28 0.561 0.32 0.04 $false
    Compare-Region rendered restored 0.28 0.20 0.58 0.15
}
if($Scene -eq 'diagnostics'){
    # Compare tab chrome, the first error message and the collapsed source area.
    Compare-Region issues transcript .255 .704 .096 .024 $false
    Compare-Region issues fixed .255 .704 .096 .024
    Compare-Region issues fixed .277 .75 .185 .03 $false
    # The output button and the editor leave the line-number gutter in
    # different focus states. Compare the log tab clear of that gutter.
    Compare-Region hidden closed-after-error .300 .704 .096 .024
    Compare-Region closed-after-error reopened .300 .704 .096 .024 $false
    Compare-Region issues reopened .255 .704 .096 .024
    Compare-Region issues reopened .277 .75 .185 .03 $false
}
if($Scene -eq 'outlinepdf'){
    Compare-Region only middle .35 .06 .10 .03
    Compare-Region only last .35 .06 .10 .03
    Compare-Region only middle (337/1200) (728/760) (27/1200) (22/760) $false
    Compare-Region last middle (337/1200) (728/760) (27/1200) (22/760) $false
    Compare-Region stale middle (709/1200) (302/760) (76/1200) (9/760) $false
    Compare-Region stale fallback .46 .06 .08 .03 $false
    Compare-Region first fallback .30 .11 .14 .09 $false
    Compare-Region initial first .301 .142 .07 .014
    Compare-Region fallback moved .30 .25 .121 .43 $false
    Compare-Region moved released .30 .25 .121 .43
    foreach($name in 'last','middle','fallback'){
        $bitmap=[Drawing.Bitmap]::new("$fixture/$name.png")
        try{
            $scale=$bitmap.Width/1200
            if($name -eq 'fallback'){
                # Only the section command is red. Verify the real source
                # around line 47, even on the first layout of a new tab.
                $red=0
                foreach($y in 391..409){
                    foreach($x in 354..411){
                        $c=$bitmap.GetPixel([int]($x*$scale),[int]($y*$scale))
                        if($c.R -gt 145 -and $c.G -lt $c.R-62 -and $c.B -lt $c.R-42){$red++}
                    }
                }
                if($red -lt 28){throw 'Missing centered source command'}
            }else{
                $gold=$bitmap.GetPixel([int](730*$scale),[int](305*$scale))
                if($gold.R -lt $gold.B+48 -or $gold.G -lt $gold.B+24){throw "Missing outline marker in $name"}
            }
        }finally{$bitmap.Dispose()}
    }
}
if($Scene -eq 'outline' -and !$Restore){
    # The title moves within the third row. Its siblings and the fixed leading markers do not.
    foreach($hand in 'right','left'){
        Compare-Region "$hand-held" "$hand-back" .12 .18 .105 .022 $false
        Compare-Region stationary "$hand-back" .12 .18 .105 .022
        Compare-Region stationary "$hand-back" .04 .329 .18 .08
        Compare-Region "$hand-held" "$hand-back" .046 .18 .039 .022
    }
    Compare-Region left-back folded .05 .329 .18 .08 $false
    Compare-Region folded short .05 .329 .18 .08 $false
    Compare-Region folded chevron .05 .329 .18 .08
}
if($Scene -eq 'index' -and !$Restore){
    Compare-Region initial collapsed 0.05 0.143 0.17 0.10 $false
    Compare-Region initial expanded 0.05 0.143 0.17 0.10
    Compare-Region blank results 0.05 0.15 0.17 0.06 $false
    Compare-Region results child 0.28 0.10 0.30 0.13 $false
    Compare-Region child labels 0.06 0.105 0.06 0.020
    Compare-Region labels todos 0.05 0.18 0.17 0.05 $false
    Compare-Region marks folded 0.05 0.18 0.17 0.08 $false
    Compare-Region marks matching 0.05 0.146 0.17 0.068
    Compare-Region marks matching 0.05 0.22 0.17 0.03 $false
    Compare-Region folded cleared 0.05 0.18 0.17 0.08
    Compare-Region marks opened 0.05 0.146 0.17 0.11
    Compare-Region opened jump 0.05 0.18 0.17 0.08 $false
    Compare-Region child entered 0.32 0.058 0.081 0.034
    Compare-Region opened entered 0.05 0.18 0.17 0.08
    Compare-Region again cancelled 0.215 0.13 0.076 0.40
    Compare-Region cancelled wide 0.215 0.13 0.076 0.40 $false
    Compare-Region wide hidden 0.215 0.13 0.076 0.40 $false
    Compare-Region wide shown 0.215 0.13 0.076 0.40
    $record=Get-Content "$state/layouts/*.json" -Raw|ConvertFrom-Json
    if([math]::Abs($record.sidebar_width-382) -gt 1){throw "Unexpected sidebar width $($record.sidebar_width)"}
    & $PSCommandPath -Scene index -Restore $state -WaitMs 1800 -LightTheme:$LightTheme
    # Compare up to the divider at 388 DIP. Focus moves from the search
    # field into the source gutter on reopen.
    Compare-Region shown restored (372/1200) .32 (16.5/1200) .32
    Compare-Region shown restored .38 .106 .118 .027
    Compare-Region opened jump 0.28 0.10 0.30 0.13 $false
    Compare-Region results again 0.05 0.15 0.17 0.06
}
if($Scene -eq 'help'){
    Compare-Region initial shortcuts 0.39 0.365 0.235 0.24 $false
    Compare-Region initial about 0.39 0.365 0.235 0.24 $false
    Compare-Region initial returned 0.39 0.365 0.235 0.24
    Compare-Region initial dismissed 0.39 0.365 0.235 0.24
}
if($Scene -eq 'print'){
    foreach($frame in 'previous','single','all','cancel-setup','cancel-advanced','returned','refreshed'){
        Compare-Region print $frame 0.539 0.14 0.316 0.62
    }
    foreach($frame in 'next','multiple','booklet','poster','region','large','closed'){
        Compare-Region print $frame 0.539 0.14 0.316 0.62 $false
    }
    Compare-Region actual wheel 0.539 0.14 0.316 0.62 $false
    Compare-Region wheel keep 0.539 0.14 0.316 0.62
    Compare-Region refreshed actual 0.34 0.433 0.015 0.023 $false
    Compare-Region actual wheel 0.34 0.433 0.015 0.023
    Compare-Region large zoomed 0.31 0.15 0.38 0.58 $false
    Compare-Region setup a3 0.06 0.11 0.33 0.40 $false
    Compare-Region print advanced 0.06 0.11 0.33 0.40 $false
}
if($Scene -eq 'options' -and !$Restore){
    Compare-Region initial cancelled 0.75 0.11 0.23 0.73
    Compare-Region initial saved 0.75 0.11 0.23 0.73 $false
    Compare-Region options preview 0.75 0.11 0.23 0.73 $false
    $record=Get-Content "$state/layouts/*.json" -Raw|ConvertFrom-Json
    if([math]::Abs($record.documents[0].manual_zoom-0.5827) -gt 0.001){throw 'Unexpected manual zoom'}
    & $PSCommandPath -Scene options -Restore $state -WaitMs 5500 -LightTheme:$LightTheme
    Compare-Region saved restored 0.75 0.11 0.23 0.73
    Compare-Region saved restored 0.51 0.01 0.20 0.03
    Compare-Region chosen reopened 0.377 0.799 0.185 0.021
    Compare-Region options family 0.377 0.799 0.185 0.021 $false
    Compare-Region chosen reopened 0.398 0.21 0.12 0.018
    Compare-Region chosen reopened 0.61 0.51 0.07 0.026
    Compare-Region detected options 0.273 0.334 0.27 0.026 $false
}
if($Scene -in 'dock','pages' -and !$Restore){
    $layout=Get-ChildItem "$state/layouts" -Filter '*.json' | Select-Object -First 1
    if(!$layout){throw "Layout missing"}
    Copy-Item $layout.FullName "$fixture/before-close.json" -Force
    $saved=Get-Content $layout.FullName -Raw | ConvertFrom-Json
    if($Scene -eq 'dock'){
        $split=$saved.layout.root.kind.Split
        if($split.rows -or $split.share -lt 0.54 -or $split.share -gt 0.56){throw "Splitter did not resize"}
        $a=$split.children[0].kind.Split
        $b=$split.children[1].kind.Split
        if(!$a.rows -or !$b.rows -or $a.children[0].kind.Leaf.active.Preview -ne 1 -or $b.children[0].kind.Leaf.active.Preview -ne 0 -or
           $a.children[1].kind.Leaf.active.Source -ne 0 -or $b.children[1].kind.Leaf.active.Source -ne 1){throw "Wrong pane contents"}
        Compare-Region files source-only 0.64 0.10 0.32 0.75
        Compare-Region source-only two 0.64 0.10 0.32 0.75 $false
        Compare-Region two cancel 0.26 0.056 0.19 0.034
        Compare-Region cancel swap 0.26 0.056 0.19 0.034 $false
        Compare-Region markdown four 0.27 0.59 0.28 0.3 $false
    }else{
        if($saved.documents[0].page -ne 2 -or $saved.documents[0].caret[0] -eq 0){throw 'Editor or PDF position missing'}
        Compare-Region initial home 0.66 0.12 0.28 0.75
        Compare-Region end home 0.66 0.12 0.28 0.75 $false
    }
    & $PSCommandPath -Scene $Scene -WaitMs 8000 -Restore $state -LightTheme:$LightTheme
    if($Scene -eq 'dock'){
        Compare-Region four restored 0.26 0.06 0.715 0.42
        Compare-Region four restored 0.26 0.53 0.715 0.042
        Compare-Region four restored 0.268 0.595 0.025 0.32
        Compare-Region four restored 0.68 0.595 0.27 0.32
        Compare-Region merge eye 0.69 0.13 0.27 0.31 $false
        Compare-Region eye menu 0.69 0.13 0.27 0.31 $false
        Compare-Region menu menu-end 0.69 0.13 0.14 0.15 $false
        Compare-Region closed reopened 0.69 0.13 0.27 0.31 $false
        $after=Get-Content $layout.FullName -Raw | ConvertFrom-Json
        $right=$after.layout.root.kind.Split.children[1].kind.Split.children[0].kind.Leaf
        if($right.keys.Count -ne 2 -or $after.documents[$right.active.Preview].file -ne 'other.tex'){throw 'Eye did not reopen second PDF'}
    }else{
        Compare-Region before-close restored 0.66 0.12 0.28 0.75
        $after=Get-Content $layout.FullName -Raw | ConvertFrom-Json
        if(($after.documents[0].caret -join '/') -ne ($saved.documents[0].caret -join '/')){throw 'Caret restoration failed'}
    }
}
if($Scene -eq 'draft'){
    Compare-Region initial unsaved 0.34 0.10 0.18 0.13 $false
    Compare-Region unsaved hidden 0.34 0.10 0.18 0.13 $false
    Compare-Region unsaved returned 0.34 0.10 0.18 0.13
}

if($Scene -eq 'project'){
    Compare-Region initial second 0.65 0.12 0.33 0.68 $false
    Compare-Region second eye-second 0.65 0.12 0.33 0.68
    Compare-Region initial eye-first 0.65 0.12 0.33 0.68
    Compare-Region filter expanded 0.04 0.16 0.18 0.21 $false
    Compare-Region shared solo 0.27 0.101 0.20 0.043 $false
    if((Test-Path "$project/todo.md") -or (Get-Content "$project/edited.md" -First 1) -ne '# Notes'){throw 'Rename did not preserve the Markdown file'}
    $layout=Get-ChildItem "$state/layouts" -Filter '*.json'|Select-Object -First 1
    $saved=Get-Content $layout.FullName -Raw|ConvertFrom-Json
    if($saved.active_entry -ne 0 -or @($saved.documents|Where-Object entry).Count -ne 2 -or $saved.priority[0] -ne 'edited.md'){throw 'Entry or priority selection failed'}
}
if($Scene -eq 'priority' -and !$Restore -and $Probe -eq 'keys'){
    & $PSCommandPath -Scene priority -WaitMs 1400 -Restore $state -LightTheme:$LightTheme -Probe keys
    Compare-Region selected restored 0.045 0.144 0.18 0.102
    Compare-Region restored activated 0.265 0.105 0.19 0.09 $false
}
if($Scene -eq 'host'){
    if($Probe -eq 'stop'){ Compare-Region locked stillLocked 0.85 0.969 0.09 0.029 }
    node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state "project-$Probe"
    if($LASTEXITCODE){throw "Project tool request mismatch"}
}
if($Scene -eq 'ai' -and !$Restore){
    if($Probe -eq 'resize'){
        $letters=Get-PreviewPixels taller (320/1200) (604/760) (22/1200) (17/760)
        if($letters -ne (Get-PreviewPixels minimum (320/1200) (676/760) (22/1200) (17/760)) -or
           $letters -ne (Get-PreviewPixels overflowDraft (320/1200) (698/760) (22/1200) (17/760))){
            throw 'Fifth line was clipped after a height change'
        }
        Compare-Region composed resumedDraft (320/1200) (657/760) (94/1200) (60/760)
    }
    node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state verify
    if($LASTEXITCODE){throw "AI request or database mismatch"}
    Compare-Region first valid 0.26 0.26 0.22 0.2 $false
    # Restrict comparison to the field interior. A focus ring can appear.
    if(!$Probe){Compare-Region filled protectedAnswer .538 .62 .03 .018}
    Compare-Region submitted unlock .537 .398 .123 .031 $false
    Compare-Region submitted unlockDismissed .537 .398 .123 .031
    Compare-Region submitted unlocked .282 .55 .37 .19
    if($LightTheme){Compare-Region unlockDismissed unlockAgain .537 .398 .123 .031 $false}
    else{Compare-Region unlockDismissed unlockCheck .537 .453 .123 .028 $false}
    Compare-Region submitted unlocked 0.528 0.345 0.13 0.11 $false
    if($Probe -eq 'current'){Copy-Item "$fixture/stdout.txt" "$fixture/probe.txt" -Force}
    & $PSCommandPath -Scene ai -WaitMs 1300 -Restore $state -Probe $Probe -LightTheme:$LightTheme
    # Status light on the chat tab is independent of the button in the composer.
    foreach($name in 'composed','first','second','exercise','submitted','restored'){
        $bitmap=[Drawing.Bitmap]::new("$fixture/$name.png")
        try{
            $green=0
            for($x=412;$x -lt 462;$x++){for($y=48;$y -lt 64;$y++){
                $pixel=$bitmap.GetPixel([int]($x*$bitmap.Width/1200),[int]($y*$bitmap.Height/760))
                if($pixel.G-$pixel.R -gt 12 -and $pixel.G-$pixel.B -gt 10){$green++}
            }}
            if(($green -ge 8) -ne ($name -in 'first','second')){throw "Unexpected conversation indicator for $name ($green pixels)"}
        }finally{$bitmap.Dispose()}
    }
    node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state verify
    if($LASTEXITCODE){throw "AI state changed on reopen"}
    Compare-Region retained restored 0.26 0.055 0.18 0.039
}
if($Scene -eq 'decision'){
    node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state $(if($Probe -eq 'stop'){'decision-stop'}else{'decision'})
    if($LASTEXITCODE){throw "Decision tool request mismatch"}
}
if($Scene -eq 'annotate'){
    if(!$Probe -and !$Restore){
        & $PSCommandPath -Scene annotate -Restore $state -WaitMs 2300 -LightTheme:$LightTheme
    }
    node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state "doc-$Probe"
    if($LASTEXITCODE){throw 'Document request differed from saved selection'}
    if(!$Probe -and $Restore){
        Compare-Region restored returned 0.29 0.12 0.18 0.26 $false
        Compare-Region conversation restored 0.26 0.819 0.05 0.022 $false
    }
    if(!$Restore -and $Probe -ne 'pdf'){
        $y=if($Probe -eq 'tex'){.19}else{.287}
        Compare-Region sent firstSnapshot .292 $y .06 .034 $false
        Compare-Region sent hiddenSnapshot .292 $y .06 .034
        if(!$Probe){
            Compare-Region firstSnapshot anotherSnapshot .292 $y .06 .034 $false
            Compare-Region sent escapedSnapshot .292 $y .06 .034
        }
    }
    if($Probe -eq 'pdf'){
        Compare-Region sent source-again 0.69 0.17 0.12 0.11 $false
        Compare-Region shotLoaded backToShot .674 .298 .18 .10
        Compare-Region shotLoaded secondShot .674 .298 .18 .10 $false
        Compare-Region sent shotDismissed .675 .2 .13 .11
        Compare-Region pendingOriginal originalPdf .29 .51 .25 .10
        Compare-Region originalPdf largerPdf .29 .51 .25 .10 $false
        foreach($vk in 13,32){Compare-Region originalPdf "keyImage$vk" .29 .51 .25 .10}
        foreach($name in 'originalPdf','largerPdf','shotLoaded'){
            $image=[Drawing.Bitmap]::new("$fixture/$name.png")
            try{
                $red=0
                $thumb=$name -eq 'shotLoaded'
                $left=if($thumb){.70}else{.23}
                $top=if($thumb){.315}else{.51}
                for($y=[int]($image.Height*$top);$y -lt [int]($image.Height*($top+.08));$y+=2){
                    for($x=[int]($image.Width*$left);$x -lt [int]($image.Width*($left+.28));$x+=2){
                        $ink=$image.GetPixel($x,$y)
                        if($ink.R -gt 205 -and $ink.G -lt 165 -and $ink.B -lt 165){$red++}
                    }
                }
                if($red -lt 10){throw "Missing red text in $name"}
            }finally{$image.Dispose()}
        }
        Compare-Region initial cancel 0.701 0.18 0.11 0.08
        Compare-Region initial box 0.701 0.18 0.11 0.08 $false
        $png=(Get-Content "$state/sent.jsonl" -Raw | ConvertFrom-Json).input[-1].content[1].image_url.Split(',')[1]
        $stream=[IO.MemoryStream]::new([Convert]::FromBase64String($png))
        $bitmap=[Drawing.Bitmap]::new($stream)
        try {
            $red=0
            for($y=0;$y -lt $bitmap.Height;$y+=2){
                for($x=0;$x -lt $bitmap.Width;$x+=2){
                    $p=$bitmap.GetPixel($x,$y)
                    if($p.R -gt 200 -and $p.G -lt 100 -and $p.B -lt 100){$red++}
                }
            }
            if($red -lt 10 -or $bitmap.GetPixel(0,0).G -lt 240){throw 'Expected red ink on white paper'}
            $bitmap.Save("$fixture/snapshot.png",[Drawing.Imaging.ImageFormat]::Png)
        }finally{$bitmap.Dispose();$stream.Dispose()}
    }
}
if($Scene -eq 'batch' -and $Probe -eq 'mixed'){
    Compare-Region documentFile previewFile .037 .063 .182 .33
    Compare-Region documentEdit previewEdit .103 .063 .116 .24
    Compare-Region previewEdit sourceActions .115 .128 .113 .11 $false
    # Compare stable glyphs to the left of the blinking insertion caret.
    Compare-Region note toggledSource .257 .121 .094 .042 $false
    Compare-Region note toggledInstant .257 .121 .094 .042
}
if($Scene -in 'unlock','fold','sections','paste','rewrite','revise','marks','branch','notes','math' -and !$Restore){
    $file=Get-ChildItem "$state/layouts/*.json"|Select-Object -First 1
    $id=$file.BaseName
    $layout=Get-Content $file -Raw|ConvertFrom-Json
    $layout.chats=@('c1')
    $layout.layout.root.kind.Leaf.keys+=@(@{Chat=0})
    $layout.layout.root.kind.Leaf.active=@{Chat=0}
    $layout.layout.focused=@{Chat=0}
    $layout|ConvertTo-Json -Depth 15|Set-Content $file -Encoding utf8NoBOM
    $turns=foreach($n in 1..7){
        $group=if($n -lt 3){'left'}elseif($n -in 4,5){'right'}
        @{Id="t$n";Question="问题 $n";Answer="第 $n 轮的答案。A0 中文 1024";SentAt='2026-12-01T12:00:00+08:00';AnsweredAt='2026-12-01T12:00:06+08:00';Collapsed=($null -ne $group);FoldGroup=$group}
    }
    if($Scene -eq 'sections'){
        $first=@"
# 分支与上文

根据前文的说明，先核对第一步。😀

## 检查条件

请填写 {{text:box}} 并保留草稿。

#### 跳过一级

这个小节随上级收起。

## 检查条件

同名标题可以分别展开。
"@
        $second=@"
# 下一步

第二个回答片段继续编号。
"@
        $turns=@(@{Id='t1';Question='检查证明';Answer=$first;SentAt='2026-12-01T12:00:00+08:00';AnsweredAt='2026-12-01T12:00:06+08:00';texeedFormProtocolVersion=1;Segments=@(@{Id='s1';Kind='final';Text=$first},@{Id='s2';Kind='final';Text=$second})})
    }
    if($Scene -eq 'math'){
        $first=@'
# 匀速运动与距离

在 $t>0$ 时，由公式 \eqref{speed} 得到速度 \(v=\frac{s}{t}\)，其中 $s$ 代表距离。

\[
v=\frac{s}{t}\label{speed}
\]

$$ \text{距离}=v t \tag{A} \label{distance} $$

代入 $v=3$ 和 $t=4$ 后，公式 \eqref{distance} 中的距离为 {{text:box}} 米。

## 两行公式

\begin{align}
f(x)&=x^2+1\\
f'(x)&=2x
\end{align}

保留源码 `$a$` 与无效记号 $\badcommand{x}$，继续显示 $\sqrt{2}$。

多项式在行末继续排版 $f(x)=a_1 x+a_2 x^2+a_3 x^3+a_4 x^4+a_5 x^5+a_6 x^6+a_7 x^7+a_8 x^8+\frac{1+x}{1-x}+(p+q)^2+a_9 x^9$，然后继续正文。
'@
        $turns=@(@{Id='t1';Question='怎样求出速度？';Answer=$first;SentAt='2026-12-01T12:00:00+08:00';AnsweredAt='2026-12-01T12:00:06+08:00';texeedFormProtocolVersion=1})
    }
    if($Scene -eq 'math'){
        $more=('请逐项检查公式中的量纲。' + [Environment]::NewLine*2)*14
        $turns+=@{Id='t2';Question='上一轮的结论';Answer=($more+'回顾公式 \eqref{1:speed} 和 \eqref{1:missing}。');SentAt='2026-12-01T12:01:00+08:00';AnsweredAt='2026-12-01T12:01:06+08:00'}
    }
    if($Scene -in 'paste','revise','marks','branch','notes'){
        $first="# 匀速运动`n`n导语。先检查前提。`n`n## 速度`n`n两次出现。第二次出现。再次核对。`n`n说明与例子。"
        if($Probe -eq 'objects'){
            $first=$first.Replace('再次核对。','请看 \eqref{a} 和 \ref{b} 还有 `code`。')
        }
        if($Probe -eq 'pictures'){
            Set-Content "$project/orbit plot.svg" '<svg xmlns="http://www.w3.org/2000/svg" width="384" height="124"><rect width="384" height="124" rx="8" fill="#182c43"/><ellipse cx="192" cy="62" rx="120" ry="44" stroke-width="3" stroke="#3cbbc8" fill="none"/><circle cx="90" cy="62" r="14" fill="#ffc251"/></svg>'
            $first=@"
观察轨道。

![轨道示意图](orbit%20plot.svg)

焦点在左侧。

![不可用](../outside.png)
"@
        }
        if($Probe -eq 'emoji'){
            $first="第一行 A👩🏽‍💻B🇨🇳C1️⃣D🙂E👨‍👩‍👧‍👦F`n`n| 例子 | 作答 |`n| --- | --- |`n| 组合 👩🏽‍💻 🇨🇳 | {{text:answer}} |`n`n第二行 ⚠️ ❤️ 🌗 ✅"
        }
        $turns=@(@{Id='t1';Question='怎样比较两个物体？';Answer=$first;SentAt='2026-12-01T12:00:00+08:00';AnsweredAt='2026-12-01T12:00:06+08:00';Segments=@(@{Id='s1';Kind='final';Text=$first})})
    }
    if($Scene -eq 'unlock'){
        $answer=@"
| 题 | 输入 |
|---|---|
| 1 | {{text:answer}} |

{{textarea:reason}}

{{radio:choice:yes:是}}

{{checkbox:check:选择}}

{{file:file:上传资料}}
"@
        $values=@{'text:answer'='42';'textarea:reason'='原来的解答';'radio:choice'='yes';'checkbox:check'='true'}
        if($Probe -in 'wide','keys'){
            if($Probe -eq 'keys'){Set-Content "$fixture/form-test" 'keys'}
            $answer=@"
| 编号 | 判断依据 | 第一项 | 第二项 | 第三项 | 第四项 | 第五项 | 第六项 | 第七项 |
|---|---|---|---|---|---|---|---|---|
| 1 | 观察填空 | {{text:answer}} | {{text:b}} | {{text:c}} | {{text:d}} | {{text:e}} | {{text:f}} | {{textarea:g}} |

请依次填写各列。
"@
            $values=@{'text:answer'='42';'text:b'='2';'text:c'='3';'text:d'='4';'text:e'='5';'text:f'='6';'textarea:g'='70'}
        }
        $turns=@(@{Id='t1';Question='题目';Answer=$answer;texeedFormProtocolVersion=1},
            @{Id='t2';Question='提交填写的答案';Answer='收到。';texeedFormSubmissionsV1=@(@{TurnId='t1';Values=$values})})
        if($Probe -eq 'conflict'){
            $turns[0].Answer=@"
| 步骤 | 结果 |
|---|---|
| 代入 | {{text:q}} |
| 复核 | {{checkbox:q:已复核}} |
"@
            $turns[1].texeedFormSubmissionsV1[0].Values=@{q='旧答案'}
        }
        if($Probe -eq 'rich'){
            $turns=@(@{Id='t1';Question='题目';Answer=@"
| **步骤** | 对象 | 结果 |
|:---|:---:|---:|
| **比较** 零点 | ``a + b`` | {{text:result}} |
| 判断 `$v_1`$ | `$v_1 < v_2`$ | {{checkbox:detail:已复核}} |

**结论** 代入 ``t`` 后是 {{text:extra}} 秒。

| 第一组实验结果 | 第二组实验结果 | 第三组实验结果 | 第四组实验结果 | 第五组实验结果 | 第六组实验结果 | 第七组实验结果 |
|---|---|---|---|---|---|---|
| 甲组第一轮的结果 | 乙组第一轮的结果 | 丙组第一轮的结果 | 丁组第一轮的结果 | 戊组第一轮的结果 | 己组第一轮的结果 | **庚组**第一轮的结果 |

最后一段保持原位。
"@;texeedFormProtocolVersion=1})
        }
        if($Probe -eq 'aliases'){
            $turns=@(@{Id='t1';Question='同名字段';Answer=@"
单行 {{text:same}} 同步 {{text:same}}

{{textarea:same}}

{{radio:same:a:甲}} {{radio:same:b:乙}} {{radio:same:a:甲重复}}

{{checkbox:same:多选甲}} {{checkbox:same:多选重复}}
"@;texeedFormProtocolVersion=1;texeedFormDraftV1=@{'radio:same'='a'}})
        }
        if($Probe -in 'base','current'){
            $turns=@(@{Id='t1';Question='题目';Answer=@"
| 步骤 | 结果 |
|---|---|
| 代入 | {{text:result}} |
| 复核 | {{checkbox:detail:已复核}} |
"@;texeedFormProtocolVersion=1})
        }
    }
    $chat=@{Id='c1';Title='分组';Draft='未发送';Turns=$turns}
    if($Scene -eq 'unlock' -and $Probe -eq 'graded-fields'){
        $values=@{'text:item'='甲';'textarea:item'='乙';'radio:item'='a';'checkbox:item'='true'}
        $files=@{item=@('实验记录.txt')}
        $record=@{ReplyId='r2';SubmissionId='r2';Values=$values;Attachments=$files;Fields=@{
            'text:item'=@{Result='correct';Comment='两处同步'}
            'textarea:item'=@{Result='incorrect';Comment='补充依据'}
            'radio:item'=@{Result='correct';Comment='方向正确'}
            'checkbox:item'=@{Result='uncertain';Comment='核实条件'}
            'file:item'=@{Result='incorrect';Comment='检查单位'}
        }}
        $chat.Turns=@(@{Id='t1';Question='判题';Answer=@"
一 {{text:item}} 二 {{text:item}}

{{textarea:item}}

{{radio:item:a:向东}} {{radio:item:b:向西}} {{checkbox:item:条件}}

{{file:item:资料}}
"@;texeedFormProtocolVersion=1;texeedFormDraftV1=$values
         texeedFormGradingV1=@{Version=1;Reopened=$true;Invalidated=@();Records=@($record)}
        },@{Id='r2';Question='请批改';Answer='请核对。';texeedFormSubmissionsV1=@(@{TurnId='t1';Values=$values;Attachments=$files})})
    }
    if($Scene -eq 'unlock' -and $Probe -in 'ownline','numbers'){
        $chat.Turns=@(@{Id='t1';Question='材料';Answer=@"
前文保留
{{text:soft}}
中间保留
{{textarea:softmulti}}
结尾保留

硬换行前$([string]'  ')
{{text:hard}}$([string]'  ')
硬换行后

前缀 {{text:withbefore}}
{{text:withafter}} 后缀
**强调** {{text:withstrong}}

| 独占单元格 | 同行有文字 |
|---|---|
| {{text:alone}} | 前缀 {{text:shared}} |
"@;texeedFormProtocolVersion=1})
        if($Probe -eq 'numbers'){
            $chat.Turns[0].Answer="前文保留`n{{textarea:softmulti}}`n后文保留"
            $chat.Turns[0].texeedFormDraftV1=@{'textarea:softmulti'=((1..200|ForEach-Object {"第 $_ 行"}) -join "`n")}
        }
    }
    if($Scene -eq 'unlock' -and $Probe -eq 'uploads'){
        $chat.Turns=@(@{Id='t1';Question='题目';Answer='{{file:source:核对资料}}';texeedFormProtocolVersion=1})
        $chat.__texeed_followups_v1=@{Version=1;Paused=$true;PauseReason='待核对';Items=@(@{Id='old';Kind='queue';State='pending';Prompt='待发';Entries=@()})}
    }
    if($Probe -eq 'emoji'){
        $chat.Draft='A👩🏽‍💻B🇨🇳C1️⃣D🙂E👨‍👩‍👧‍👦F'
        $turns[0].texeedFormProtocolVersion=1
        $turns[0].texeedFormDraftV1=@{'text:answer'=$chat.Draft}
    }
    if($Scene -eq 'paste' -and $Probe -eq 'photo'){$chat.Draft=''}
    if($Scene -eq 'rewrite'){
        $chat.Title='改稿验证'
        $chat.Permission=if($Probe -in 'allow','deny'){1}elseif($Probe -eq 'readonly'){2}else{0}
        $chat.Draft=if($Probe -eq 'discuss'){'改写第1轮会影响分叉吗？'}else{"请改写第1轮：优化例子。$Probe"}
        $chat.Turns=@(
            @{Id='t1';Question="rewrite-$Probe";Answer='匀速的例子。';SentAt='2026-12-01T12:00:00+08:00';AnsweredAt='2026-12-01T12:00:06+08:00'}
            @{Id='t2';Question='哪一个例子？';Answer='第 1 轮的例子。';SentAt='2026-12-01T12:01:00+08:00';AnsweredAt='2026-12-01T12:01:06+08:00'}
        )
    }
    if($Scene -eq 'branch'){
        $chat.SelectedModelId='fixture'
        $chat.SelectedReasoningEffort='high'
        $chat.Turns[0].UserRevisionDraft=@{Text='未完成的整理'}
        $chat.Turns+=@(@{Id='t2';Question='后续不继承';Answer='后续不继承'})
        $chat.InheritedTurns=@(@{Id='t0';Question='祖先问题';Answer='祖先回答'})
    }
    New-Item -ItemType Directory "$state/ai/projects" -Force|Out-Null
    if($Scene -eq 'notes' -and $Probe -eq 'targets'){
        $chat.Title='同名前五字甲'
        $chats=@($chat)
        foreach($k in 1..3){
            $name="c$($k+1)"
            $layout.chats+=$name
            $layout.layout.root.kind.Leaf.keys+=@(@{Chat=$k})
            $chats+=@(@{Id=$name;Title=('同名前五字'+('乙丙丁'[$k-1]));Draft="草稿$k";Turns=@()})
        }
        $layout|ConvertTo-Json -Depth 15|Set-Content $file -Encoding utf8NoBOM
        @{ActiveConversationId='c1';Conversations=$chats}|ConvertTo-Json -Depth 9|Set-Content "$state/ai/projects/$id.json" -Encoding utf8NoBOM
        & $PSCommandPath -Scene notes -WaitMs 3500 -Restore $state -LightTheme:$LightTheme -Probe targets
        node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state targets
        if($LASTEXITCODE){throw 'Wrong destination or draft'}
        Compare-Region destinations overflow 0.517 0.412 0.085 0.03 $false
        return
    }
    $seed=@($chat)
    if($Scene -eq 'revise' -and $Probe -eq 'empty'){
        $seed+=@(
            @{Id='h1';Title='前问';ParentConversationId='c1';BranchAnchor=@{TurnId='t1';SegmentId='s1';Quote='速度'};Turns=@()}
            @{Id='h2';Title='后问';ParentConversationId='c1';BranchAnchor=@{TurnId='t1';SegmentId='s1';Quote='再次核对。'};Turns=@()}
        )
    }
    @{ActiveConversationId='c1';Conversations=$seed}|ConvertTo-Json -Depth 9|Set-Content "$state/ai/projects/$id.json" -Encoding utf8NoBOM
    if($Scene -eq 'paste'){
        if($Probe -eq 'photo'){
            foreach($mode in 'photo','photo-reopen'){
                & $PSCommandPath -Scene paste -WaitMs 2300 -Restore $state -Probe $mode -LightTheme:$LightTheme
                node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state photo
                if($LASTEXITCODE){throw "Image-only request or saved turn missing after $mode"}
            }
            return
        }
        & $PSCommandPath -Scene paste -WaitMs 1800 -Restore $state -LightTheme:$LightTheme
        node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state paste
        if($LASTEXITCODE){throw 'Pasted images or paths missing from draft'}
        & $PSCommandPath -Scene paste -WaitMs 1800 -Restore $state -Probe send -LightTheme:$LightTheme
        node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state paste-send
        if($LASTEXITCODE){throw 'Pasted images or paths differ from sent snapshot'}
        Compare-Region second removed 0.425 0.62 0.19 0.07 $false
        Compare-Region files restoredPaste 0.28 0.76 0.10 0.06
        Compare-Region attached dismissed 0.38 0.61 0.18 0.13 $false
        Compare-Region trayEdited traySaved 0.29 0.49 0.18 0.18 $false
        return
    }
    if($Scene -eq 'rewrite'){
        if($Probe -in 'manual','annotation','stale'){
            node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state "seed-$Probe"
        }
        & $PSCommandPath -Scene rewrite -WaitMs 2000 -Restore $state -LightTheme:$LightTheme -Probe $Probe
        node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state "rewrite-$Probe"
        if($LASTEXITCODE){throw "Revision verification failed for $Probe"}
        return
    }
    if($Scene -eq 'revise'){
        & $PSCommandPath -Scene revise -WaitMs 2500 -Restore $state -LightTheme:$LightTheme -Probe $Probe
        if($Probe -eq 'repair'){
            node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state revision-repair
            if($LASTEXITCODE){throw 'Unexpected formula repair'}
            return
        }
        if($Probe -eq 'invalid'){
            node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state revision-invalid
            if($LASTEXITCODE){throw 'Formula error lost revision draft'}
            Compare-Region invalid edit 0.28 0.50 0.52 0.10 $false
            return
        }
        if($Probe -eq 'currency'){
            node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state revision-currency
            if($LASTEXITCODE){throw 'Unexpected currency conversion'}
            return
        }
        if($Probe -eq 'empty'){
            foreach($when in 'saved','reopened'){
                if($when -eq 'reopened'){& $PSCommandPath -Scene revise -WaitMs 2500 -Restore $state -LightTheme:$LightTheme -Probe reopen-empty}
                node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state revision-empty
                if($LASTEXITCODE){throw "Merged links at $when"}
            }
            Compare-Region linkedSaved resuming (407/1200) (249/760) (183/1200) (23/760)
            Compare-Region linked undoClear .29 .35 .16 .018
            Compare-Region cleared redoClear .29 .35 .16 .018
            Compare-Region linked cleared .29 .35 .16 .018 $false
            & $PSCommandPath -Scene revise -WaitMs 2500 -Restore $state -LightTheme:$LightTheme -Probe open-first
            node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state first-child
            if($LASTEXITCODE){throw 'First visible link opened wrong conversation'}
            return
        }
        if($Probe -eq 'objects'){
            node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state revision-objects
            if($LASTEXITCODE){throw 'Revision replacement damaged a protected object'}
            return
        }
        if($Probe -eq 'arrows'){
            Compare-Region priorHeading nextText .29 .34 .04 .025 $false
            Compare-Region nextText backToTitle .29 .34 .04 .025 $false
            Compare-Region backToTitle downToText .29 .34 .04 .025 $false
            Compare-Region downToText backAgain .29 .34 .04 .025 $false
            Compare-Region priorHeading backAgain .29 .34 .02 .025
            node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state revision-arrows
            if($LASTEXITCODE){throw 'Heading navigation failed'}
            return
        }
        if($Probe -eq 'rows'){
            Compare-Region unlevelled numbered .291 .29 .05 .02 $false
            Compare-Region numbered levelThree .291 .29 .05 .02 $false
            Compare-Region unlevelled cancelledPick .291 .284 .1 .038
            Compare-Region picked cancelledPick .31 .29 .035 .015 $false
            Compare-Region picked cancelledPick .31 .34 .035 .015 $false
            Compare-Region removed returned .29 .29 .20 .032 $false
            Compare-Region removed redone .29 .29 .20 .032
            node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state revision-rows
            if($LASTEXITCODE){throw 'Paragraph selection or undo failed'}
            return
        }
        node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state revision-draft
        if($LASTEXITCODE){throw 'Revision draft was not saved'}
        $resume=if($Probe -eq 'keys'){'save-keys'}else{'resume'}
        if($Probe -eq 'keys'){
            Compare-Region merged redone 0.27 0.39 0.18 0.129
            Compare-Region merged undone 0.27 0.39 0.18 0.129 $false
        }
        & $PSCommandPath -Scene revise -WaitMs 2500 -Restore $state -LightTheme:$LightTheme -Probe $resume
        node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state revision-saved
        if($LASTEXITCODE){throw 'Unexpected revision history'}
        & $PSCommandPath -Scene revise -WaitMs 2500 -Restore $state -LightTheme:$LightTheme -Probe review
        node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state revision-review
        if($LASTEXITCODE){throw 'AI revision request should only update the composer'}
        Compare-Region before resuming 0.275 0.365 0.22 0.165
        Compare-Region committed persisted 0.275 0.365 0.22 0.165
        Compare-Region committed before 0.275 0.365 0.22 0.165 $false
        Compare-Region versions persisted 0.33 0.28 0.14 0.25 $false
        return
    }
    if($Scene -eq 'notes'){
        & $PSCommandPath -Scene notes -WaitMs 3500 -Restore $state -LightTheme:$LightTheme -Probe $Probe
        node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state notes
        if($LASTEXITCODE){throw 'Note or main draft changed'}
        Compare-Region typed saved 0.429 0.481 0.186 0.14 $false
        Compare-Region saved closed 0.429 0.481 0.186 0.14
        & $PSCommandPath -Scene notes -WaitMs 3500 -Restore $state -LightTheme:$LightTheme -Probe reopen
        node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state edited-note
        if($LASTEXITCODE){throw 'Reopened answer annotation mismatch'}
        Compare-Region retained closed 0.81 0.383 0.116 0.054
        Compare-Region resumed confirm 0.691 0.65 0.09 0.026 $false
        Compare-Region removed answer 0.81 0.383 0.116 0.054
        Compare-Region exited cleared 0.27 0.765 0.19 0.025 $false
        & $PSCommandPath -Scene notes -WaitMs 3500 -Restore $state -LightTheme:$LightTheme -Probe post
        node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state posted-note
        if($LASTEXITCODE){throw 'Sent answer annotation mismatch'}
        return
    }
    if($Scene -eq 'branch'){
        & $PSCommandPath -Scene branch -WaitMs 3500 -Restore $state -LightTheme:$LightTheme
        node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state branch
        if($LASTEXITCODE){throw 'Branch request mismatch'}
        Compare-Region branch again 0.27 0.11 0.17 0.11
        Compare-Region graph chosen 0.325 0.11 0.202 0.067 $false
        Compare-Region parent back 0.289 0.375 0.3 0.04
        Compare-Region sent inline 0.27 0.12 0.2 0.185
        Compare-Region parent cited 0.289 0.375 0.3 0.04
        & $PSCommandPath -Scene branch -WaitMs 3500 -Restore $state -LightTheme:$LightTheme -Probe reopen
        Compare-Region parent reopened 0.289 0.375 0.3 0.04
        Compare-Region sent reread 0.27 0.12 0.2 0.185
        Compare-Region parent upstream 0.289 0.375 0.3 0.04
        node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state branch
        if($LASTEXITCODE){throw 'Branch changed after reopening'}
        return
    }
    if($Scene -eq 'marks'){
        & $PSCommandPath -Scene marks -WaitMs 3500 -Restore $state -LightTheme:$LightTheme -Probe $Probe
        if($Probe -eq 'emoji'){
            Assert-Flag emojiChat 439 177 29 28
            Assert-Flag emojiChat 712 264 28 30
            Assert-Flag emojiChat 388 644 42 38
            Assert-Flag editSegment 440 180 40 35
            Compare-Region emojiChat editSegment .875 .36 .078 .047 $false
            return
        }
        if($Probe -eq 'pictures'){
            Compare-Region photos dismissed .29 .28 .25 .16
            Compare-Region photos opened .29 .28 .25 .16 $false
            Compare-Region opened magnified .34 .41 .31 .15 $false
            Compare-Region manualSmall fitSmall .17 .19 .1 .07 $false
            Compare-Region opened fitLarge .32 .4 .34 .26
            Compare-Region maxZoom atMax .40 .075 .052 .029
            Compare-Region maxZoom opened .40 .075 .052 .029 $false
            Compare-Region opened natural .32 .40 .34 .26
            Compare-Region minZoom atMin .40 .075 .052 .029
            Compare-Region minZoom opened .40 .075 .052 .029 $false
            Compare-Region dismissed tagged .281 .31 .007 .125 $false
            node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state picture-anchor
            if($LASTEXITCODE){throw 'Lost image annotation'}
            & $PSCommandPath -Scene marks -WaitMs 3500 -Restore $state -LightTheme:$LightTheme -Probe restoredPhoto
            node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state picture-anchor
            if($LASTEXITCODE){throw 'Lost image anchor after reopening'}
            Compare-Region persistedPhoto photoList .656 .595 .195 .068 $false
            Compare-Region persistedPhoto jumpedPhoto .656 .595 .195 .068
            Compare-Region savedPhoto persistedPhoto .29 .285 .25 .146
            return
        }
        node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state marks
        if($LASTEXITCODE){throw 'Bookmark or draft not saved'}
        Compare-Region answer folded 0.289 0.38 0.14 0.07 $false
        Compare-Region answer jumped 0.289 0.38 0.14 0.07
        Compare-Region list found 0.651 0.614 0.12 0.034 $false
        Compare-Region filter filled 0.673 0.533 0.024 0.024 $false
        & $PSCommandPath -Scene marks -WaitMs 3500 -Restore $state -LightTheme:$LightTheme -Probe reopen
        node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state deleted
        if($LASTEXITCODE){throw 'Bookmark deletion or sort failed'}
        Compare-Region relocated restored 0.551 0.43 0.13 0.028
        Compare-Region restored removed 0.551 0.43 0.13 0.028 $false
        return
    }
    if($Scene -eq 'math'){
        & $PSCommandPath -Scene math -WaitMs 11000 -Restore $state -LightTheme:$LightTheme
        Compare-Region typeset preview 0.41 0.332 0.08 0.06 $false
        Compare-Region typeset closed 0.31 0.27 0.46 0.24
        Compare-Region typeset cjk 0.465 0.51 0.118 0.037 $false
        Compare-Region typeset hidden 0.302 0.56 0.23 0.132 $false
        Compare-Region typeset shown 0.302 0.56 0.23 0.132
        Compare-Region bottom missing 0.44 0.749 0.124 0.04 $false
        Compare-Region bottom cross 0.37 0.749 0.08 0.052 $false
        Compare-Region typeset jumped 0.264 0.18 0.70 0.46
        if($env:TEXEED_GPUI_CAPTURE -eq 'd3d'){
            $lines=Get-Content "$fixture/stdout.txt"
            if(@($lines -match "math glyphs display=true ok=true").Count -ne 3 -or
                @($lines -match "math glyphs display=false ok=true").Count -ne 7 -or
                @($lines -match "math glyphs display=false ok=false").Count -ne 1){throw "Unexpected math jobs $lines"}
        }
        return
    }
    if($Scene -eq 'unlock'){
        & $PSCommandPath -Scene unlock -WaitMs 1950 -Restore $state -LightTheme:$LightTheme -Probe $Probe
        if($Probe -in 'ownline','numbers'){
            node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state $Probe
            if($LASTEXITCODE){throw "Wrong form data for $Probe"}
            & $PSCommandPath -Scene unlock -WaitMs 1950 -Restore $state -LightTheme:$LightTheme -Probe field-return
            if($Probe -eq 'numbers'){
                foreach($frame in 'wheel12','wheel82','typed','expanded'){
                    Compare-Region first $frame .286 .23 .075 .034
                    Compare-Region first $frame .286 .557 .075 .034
                }
                Compare-Region first wheel12 .292 .285 .03 .24 $false
                Compare-Region wheel12 wheel82 .292 .285 .03 .24 $false
                Compare-Region wheel82 typed .375 .500 .031 .024 $false
                Compare-Region lastLine expanded .289 .29 .56 .219
                Compare-Region first restored .31 .292 .11 .204
            }else{
                Compare-Region first wideAnswers .29 .28 .051 .025 $false
                Compare-Region first wideAnswers .32 .421 .067 .045 $false
                Compare-Region bottom cellsAnswered .331 .56 .06 .021 $false
                Compare-Region bottom cellsAnswered .301 .68 .044 .024 $false
                Compare-Region bottom cellsAnswered .648 .68 .044 .024 $false
                Compare-Region cellsAnswered expanded .297 .54 .343 .187
            }
            node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state $Probe
            if($LASTEXITCODE){throw "Fields changed after reopening $Probe"}
            return
        }
        if($Probe -eq 'graded-fields'){
            $fields=Get-Content "$fixture/info.json" -Raw|ConvertFrom-Json
            foreach($check in @(
                @('Edit',2,'^item，AI 判定为正确\s+两处同步$'),
                @('Edit',1,'^item，AI 判定为错误\s+补充依据$'),
                @('RadioButton',2,'^向[东西]，本题上次作答，AI 判定为正确\s+方向正确$'),
                @('CheckBox',1,'^条件，AI 判定为待核实\s+核实条件$'),
                @('Button',1,'^资料 .*上次提交 1 项，AI 判定为错误\s+检查单位$')
            )){
                $found=@($fields|Where-Object {$_.Role -eq "ControlType.$($check[0])" -and $_.Name -match $check[2]})
                if($found.Count -ne $check[1]){throw "Unexpected grade metadata for $check"}
            }
            return
        }
        if($Probe -eq 'uploads'){
            & $PSCommandPath -Scene unlock -WaitMs 1950 -Restore $state -LightTheme:$LightTheme -Probe upload-return
            return
        }
        if($Probe -eq 'aliases'){
            & $PSCommandPath -Scene unlock -WaitMs 1950 -Restore $state -LightTheme:$LightTheme -Probe alias-return
            foreach($x in .288,.330,.368){
                Compare-Region aliasStart otherValue $x .414 .012 .017 $false
                Compare-Region aliasStart sharedValue $x .414 .012 .017
            }
            foreach($x in .288,.350){
                Compare-Region aliasStart sharedValue $x .452 .012 .017 $false
            }
            foreach($x in .330,.49){
                Compare-Region sharedValue syncedFields $x .241 .065 .023 $false
            }
            Compare-Region syncedFields restored .285 .227 .33 .247
            node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state form-aliases
            if($LASTEXITCODE){throw 'Shared form values changed on reload'}
            return
        }
        if($Probe -in 'base','current','reread'){return}
        if($Probe -eq 'rich'){
            Compare-Region rich columns .31 .50 .47 .09 $false
            Compare-Region rich columns .31 .25 .58 .208
            Compare-Region rich columns .30 .62 .60 .032
            Compare-Region columns answers .69 .303 .045 .035 $false
            Compare-Region columns answers .41 .435 .040 .034 $false
            Compare-Region columns answers .915 .363 .035 .035 $false
            & $PSCommandPath -Scene unlock -WaitMs 2000 -Restore $state -LightTheme:$LightTheme -Probe reread
            Compare-Region answers savedFields .29 .236 .66 .237
            Compare-Region savedFields richSelected .295 .30 .071 .033 $false
            node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state rich-form
            if($LASTEXITCODE){throw 'Unexpected visible or saved values in the mixed form'}
            return
        }
        if($Probe -eq 'conflict'){
            Compare-Region restored sharedKey .61 .357 .18 .068 $false
            Compare-Region editable secondKey .56 .41 .19 .071 $false
            Compare-Region editable assigned .534 .302 .036 .096 $false
            & $PSCommandPath -Scene unlock -WaitMs 2050 -Restore $state -LightTheme:$LightTheme -Probe 'recheck'
            Compare-Region assigned restored .534 .302 .034 .089
            Compare-Region assigned restored .26 .78 .4 .025 $false
            node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state old-field
            if($LASTEXITCODE){throw 'Missing old value or typed draft'}
            return
        }
        if($Probe -eq 'keys'){
            Compare-Region tabStart tabEnd .31 .239 .57 .042 $false
            Compare-Region tabBack tabEnd .31 .239 .57 .042 $false
            Compare-Region tabBack tabStart .29 .375 .29 .042
            node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state wide-form
            if($LASTEXITCODE){throw 'Keyboard entry went to a different field'}
            return
        }
        if($Probe -eq 'wide'){
            Compare-Region restored slide .299 .235 .36 .10 $false
            Compare-Region slide last .861 .352 .11 .031 $false
            Compare-Region slide wideReopened .33 .243 .6 .04
            Compare-Region wideReopened wideEdited .865 .305 .031 .022 $false
            foreach($frame in 'slide','last','wideReopened','wideEdited'){
                Compare-Region restored $frame .29 .377 .29 .042
            }
            node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state wide-form
            if($LASTEXITCODE){throw 'Column edit was lost or changed another answer'}
            return
        }
        foreach($target in @(@('text',645,267),@('reason',356,363),@('radio',356,394),@('check',356,425),@('file',356,460))){
            $name,$x,$y=$target
            Compare-Region $name "$name-closed" ($x/1200) ($y/760) 0.119 0.034 $false
            Compare-Region restored "$name-closed" ($x/1200) ($y/760) 0.119 0.034
            Compare-Region restored $name .282 .68 .45 .042
        }
        Compare-Region file-closed action 0.297 0.606 0.115 0.034 $false
        Compare-Region restored reopened 0.283 0.68 0.45 0.042
        Compare-Region restored reopened 0.286 0.49 0.08 0.066 $false
        return
    }
    if($Scene -eq 'sections'){
        & $PSCommandPath -Scene sections -WaitMs 1800 -Restore $state -LightTheme:$LightTheme
        node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state sections
        if($LASTEXITCODE){throw 'Lost heading state or field value'}
        & $PSCommandPath -Scene sections -WaitMs 1800 -Restore $state -LightTheme:$LightTheme -Probe reopen
        Compare-Region answer inner 0.263 0.365 0.36 0.26 $false
        Compare-Region outer inner 0.263 0.286 0.36 0.26 $false
        Compare-Region inner returned 0.263 0.226 0.36 0.49
        Compare-Region inner persisted 0.263 0.226 0.36 0.49
        Compare-Region answer exposed 0.263 0.366 0.36 0.29
        return
    }
    & $PSCommandPath -Scene fold -WaitMs 1650 -Restore $state -LightTheme:$LightTheme
    if($env:TEXEED_GPUI_CAPTURE -eq 'd3d'){
        $fontProbe=Get-Content "$fixture/stdout.txt" -Raw
        if($fontProbe -notmatch 'reading font .* ss04 matched=true'){throw "Unexpected font selection $fontProbe"}
        if($env:TEXEED_REQUIRE_HIRAGINO -eq '1' -and $fontProbe -notmatch 'reading font Hiragino Sans GB ss04 matched=true'){throw 'Missing local Hiragino W3'}
    }
    Compare-Region separate single 0.27 0.15 0.53 0.49
    Compare-Region separate joined 0.27 0.15 0.53 0.49 $false
    Compare-Region joined expanded 0.27 0.15 0.53 0.49 $false
    Compare-Region joined grouped 0.27 0.15 0.53 0.49
    & $PSCommandPath -Scene fold -WaitMs 1650 -Restore $state -LightTheme:$LightTheme -Probe reopen
    Compare-Region grouped restored 0.26 0.114 0.6 0.68
}
if($Scene -eq 'reading' -and !$Restore){
    $file=(Get-ChildItem "$state/layouts/*.json"|Select-Object -First 1)
    $id=$file.BaseName
    if(!$id){throw 'No project'}
    $layout=Get-Content $file -Raw|ConvertFrom-Json
    $layout.chats=@('c1','c2')
    $layout.layout.root.kind.Leaf.keys+=@(@{Chat=0},@{Chat=1})
    $layout.layout.root.kind.Leaf.active=@{Chat=0}
    $layout.layout.focused=@{Chat=0}
    $layout|ConvertTo-Json -Depth 15|Set-Content $file -Encoding utf8NoBOM
    $chats=foreach($c in 1..3){
        $turns=foreach($n in 1..100){
            $rows=foreach($k in 1..10){"会话$c 第$n 轮 第$k 段 "+('请从这一行接着阅读。'*10)}
            @{Id="t$c-$n";Question="问题 $n";Answer=($rows -join "`n`n");SentAt='2026-12-01T12:00:00Z'}
        }
        @{Id="c$c";Title="会话$c";Draft="草稿 $c";Turns=$turns;ReadingTurnId="t$c-88";ReadingTurnOffset=125}
    }
    New-Item -ItemType Directory "$state/ai/projects" -Force|Out-Null
    @{ActiveConversationId='c1';Conversations=$chats}|ConvertTo-Json -Depth 9|Set-Content "$state/ai/projects/$id.json" -Encoding utf8NoBOM
    if($Probe -eq 'find'){
        $chats[0].Turns[1].Question='问题 2 needle'
        $chats[0].Turns[4].Answer='NEEDLE 出现在回答中。'+$chats[0].Turns[4].Answer
        foreach($n in 0..2){$chats[0].Turns[$n].Collapsed=$true;$chats[0].Turns[$n].FoldGroup='demo'}
        @{ActiveConversationId='c1';Conversations=$chats}|ConvertTo-Json -Depth 9|Set-Content "$state/ai/projects/$id.json" -Encoding utf8NoBOM
        & $PSCommandPath -Scene reading -WaitMs 1900 -Restore $state -LightTheme:$LightTheme -Probe find
        Compare-Region foundQuestion foundAnswer 0.30 0.16 0.46 0.30 $false
        Compare-Region foundQuestion wrapped 0.30 0.16 0.46 0.30
        Compare-Region foundAnswer previous 0.30 0.16 0.46 0.30
        node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state find
        if($LASTEXITCODE){throw 'Unexpected search state'}
        return
    }
    if($Probe -eq 'reflow'){
        foreach($p in 'import','resize-read','narrow-read'){
            & $PSCommandPath -Scene reading -WaitMs 2200 -Restore $state -LightTheme:$LightTheme -Probe $p
            if($p -eq 'import'){continue}
            $v=Get-ChildItem "$state/ai/projects/*.position"|ForEach-Object{Get-Content $_.FullName -Raw | ConvertFrom-Json}|Where-Object TurnId -eq 't1-88'
            if(!$v.gpuiLine.revision -or $v.gpuiLine.byte -lt 1000 -or $v.gpuiLine.width -le 0){throw 'No answer text saved in turn 88'}
            if($p -eq 'resize-read'){$narrow=$v}else{$wide=$v}
        }
        if([Math]::Abs($wide.gpuiLine.width-$narrow.gpuiLine.width-300) -gt 1 -or $narrow.TurnOffset -le $wide.TurnOffset){throw 'Resize did not track the wrapped text'}
        Compare-Region savedRead wideRead 0.29 0.12 0.635 0.61
        Compare-Region resizedRead narrowRead 0.38 0.12 0.52 0.61
        Write-Output "Reflow preserved both views of turn 88 at $($wide.TurnOffset) and $($narrow.TurnOffset) DIP."
        return
    }
    if($Probe -eq 'measure'){
        foreach($c in $chats){$c.ReadingTurnId="t$($c.Id.Substring(1))-1"; $c.ReadingTurnOffset=0}
        @{ActiveConversationId='c1';Conversations=$chats}|ConvertTo-Json -Depth 9|Set-Content "$state/ai/projects/$id.json" -Encoding utf8NoBOM
        & $PSCommandPath -Scene reading -WaitMs 2200 -Restore $state -LightTheme:$LightTheme -Probe import
        foreach($variant in 'base','current'){
            & $PSCommandPath -Scene reading -WaitMs 3400 -Restore $state -LightTheme:$LightTheme -Probe $variant
            Copy-Item "$fixture/stdout.txt" "$fixture/$variant.txt" -Force
            Compare-Region "$variant-first" "$variant-second" 0.30 0.17 0.58 0.44 $false
            Compare-Region "$variant-first" "$variant-return" 0.30 0.17 0.58 0.44
        }
        if($CompareTypography){
            $before=@(Get-AnswerRows base-first)
            $after=@(Get-AnswerRows current-first)
            if($before.Count -ne 14 -or $after.Count -ne 14){throw "Expected 14 answer lines in each build. $before / $after"}
            Compare-Region base-first current-first .30 .81 .58 .026
            foreach($j in 0..13){
                if([Math]::Abs($before[$j]-$after[$j]) -gt 2.5){throw "Line $j moved. $before / $after"}
            }
        }else{
            Compare-Region base-first current-first 0.30 0.24 0.58 0.37
        }
        return
    }
    & $PSCommandPath -Scene reading -WaitMs 1900 -Restore $state -LightTheme:$LightTheme -Probe import
    & $PSCommandPath -Scene reading -WaitMs 2200 -Restore $state -LightTheme:$LightTheme -Probe cold
    Compare-Region cold move-1 0.29 0.16 0.66 0.46 $false
    Compare-Region move-3 move-5 0.29 0.16 0.66 0.46
    Compare-Region move-5 still 0.29 0.16 0.66 0.46
    Compare-Region still page-up 0.29 0.16 0.66 0.46 $false
    Compare-Region still page-down 0.29 0.16 0.66 0.46
    Compare-Region still wheel-1 0.29 0.16 0.66 0.46 $false
    Compare-Region still wheel--1 0.29 0.16 0.66 0.46
    $position=Get-ChildItem "$state/ai/projects/*.position"
    Compare-Region still back 0.29 0.16 0.66 0.46
    $anchor=@($position|ForEach-Object {Get-Content $_.FullName -Raw|ConvertFrom-Json})
    if($anchor.Count -ne 2 -or 't1-87' -notin $anchor.TurnId -or 't2-88' -notin $anchor.TurnId){throw "Wrong visible turns $($anchor.TurnId)"}
    & $PSCommandPath -Scene reading -WaitMs 2200 -Restore $state -LightTheme:$LightTheme -Probe return
    Compare-Region still restored 0.27 0.105 0.70 0.60
    Compare-Region other-chat restored-other 0.27 0.105 0.70 0.60
}
if($Scene -eq 'menumap' -and !$Restore){
    if($Probe -eq 'tex'){
        $id=(Get-ChildItem "$state/layouts" -Filter '*.json'|Select-Object -First 1).BaseName
        if(!$id){throw "Test layout missing"}
        $chats=1..7|ForEach-Object {
            $label=if($_ -eq 7){'12345678901234👩🏽‍💻title'}else{"会话 $_"}
            @{Id="c$_";Title=$label;Turns=@(@{Id="t$_";Question="问题 $_";Answer="回答 $_";SentAt=('2026-12-{0:00}T12:00:00Z' -f $_)})}
        }
        $chats+=@{Id='pending';Title='未发送';Draft='草稿';Turns=@()}
        New-Item -ItemType Directory "$state/ai/projects" -Force|Out-Null
        @{ActiveConversationId='c7';Conversations=$chats}|ConvertTo-Json -Depth 9|Set-Content "$state/ai/projects/$id.json" -Encoding utf8NoBOM
        & $PSCommandPath -Scene menumap -Probe tex -WaitMs 2100 -Restore $state -LightTheme:$LightTheme
    }
    node "$PSScriptRoot/menu-probe.js" $fixture $Probe $config.ThemeId
    if($LASTEXITCODE){throw "Main menu state mismatch"}
}
if($Scene -eq 'history' -and !$Restore){
    $id=(Get-ChildItem "$state/layouts" -Filter '*.json'|Select-Object -First 1).BaseName
    if(!$id){throw "Test layout missing"}
    $chats=1..25|ForEach-Object {
        $title="会话 $_"
        $body=if($_ -eq 14){"The needle lives here"}else{"答案 $_"}
        @{Id="c$_";Title=$title;Draft="draft $_";Turns=@(@{Id="t$_";Question="问题 $_";Answer=$body;SentAt=('2026-12-{0:00}T12:00:00Z' -f $_)})}
    }
    New-Item -ItemType Directory "$state/ai/projects" -Force|Out-Null
    @{ActiveConversationId='c25';Conversations=$chats}|ConvertTo-Json -Depth 9|Set-Content "$state/ai/projects/$id.json" -Encoding utf8NoBOM
    & $PSCommandPath -Scene history -WaitMs 900 -Restore $state -LightTheme:$LightTheme
    Compare-Region menu recentHint 0.42 0.19 0.13 0.038 $false
    Compare-Region library next 0.29 0.21 0.18 0.51 $false
    Compare-Region next search 0.29 0.21 0.18 0.51 $false
    Compare-Region search opened 0.29 0.12 0.44 0.12 $false
    Compare-Region selected deleted 0.25 0.21 0.20 0.50 $false
    node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state history
    if($LASTEXITCODE){throw "Conversation history mismatch"}
    if((Get-Content "$state/ai/projects/$id.json" -Raw|ConvertFrom-Json).Conversations.Count -ne 25){throw "Legacy file changed"}
    $layout=Get-Content "$state/layouts/$id.json" -Raw|ConvertFrom-Json
    $groups=$layout.layout.root.kind.Split.children
    if($groups[1].kind.Leaf.active -ne 'Settings' -or $layout.chats[$groups[0].kind.Leaf.active.Chat] -ne 'c14'){throw 'AI tabs landed in the wrong columns'}
    & $PSCommandPath -Scene history -WaitMs 1200 -Restore $state -LightTheme:$LightTheme -Probe reopen
    Compare-Region project-settings restored 0.26 0.06 0.715 0.26
    Compare-Region project-settings restored 0.275 0.86 0.1 0.07
}
if($Scene -eq 'attachments' -and !$Restore){
    node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state seed
    if($LASTEXITCODE){throw 'No test attachment data'}
    & $PSCommandPath -Scene attachments -WaitMs 700 -Restore $state -LightTheme:$LightTheme
    node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state attachments
    if($LASTEXITCODE){throw 'Attachment request mismatch'}
    Compare-Region question controls 0.27 0.36 0.08 0.065 $false
    Compare-Region empty waiting 0.37 0.33 0.054 0.021 $false
    Compare-Region empty waiting 0.96 0.96 0.024 0.016
    Compare-Region waiting confirmed 0.96 0.96 0.024 0.016 $false
    & $PSCommandPath -Scene attachments -WaitMs 700 -Restore $state -LightTheme:$LightTheme -Probe reopen
    Compare-Region received restored 0.27 0.101 0.44 0.52
    Compare-Region received restored 0.26 0.792 0.33 0.04
}
if($Scene -eq 'models' -and !$Restore){
    node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state models
    if($LASTEXITCODE){throw 'Model request or stored selection mismatch'}
    & $PSCommandPath -Scene models -WaitMs 900 -Restore $state -LightTheme:$LightTheme
    Compare-Region fresh restored 0.26 0.946 0.66 0.04
    Compare-Region asked second 0.82 0.946 0.12 0.04 $false
}
if($Scene -eq 'grade' -and !$Restore){
    node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state grade
    if($LASTEXITCODE){throw 'Grading did not match the submission'}
    $first=Get-Content "$fixture/initialGrade.json" -Raw|ConvertFrom-Json
    $changed=Get-Content "$fixture/changedGrade.json" -Raw|ConvertFrom-Json
    if(!($first.Name -match '^sum，AI 判定为错误\s+试着把两对物品放在一起。$') -or
        !($changed.Name -contains 'sum') -or ($changed.Name -match '试着把两对物品放在一起')){
        throw 'Text answer feedback missing or stale in Windows UI Automation'
    }
    foreach($items in $first,$changed){
        if(!($items.Name -match '^3 是奇数，AI 判定为正确\s+3 是奇数。$')){throw 'Independent checkbox feedback lost'}
    }
    Compare-Region graded comment .485 .320 .115 .049 $false
    Compare-Region graded revised 0.459 0.272 0.016 0.03 $false
    Compare-Region graded revised 0.357 0.32 0.015 0.026
    & $PSCommandPath -Scene grade -WaitMs 950 -Restore $state -LightTheme:$LightTheme
    node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state grade
    if($LASTEXITCODE){throw 'Grading changed on reopen'}
}
if($Scene -eq 'queue' -and !$Restore){
    node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state queue
    if($LASTEXITCODE){throw 'Wrong order or lost message'}
    & $PSCommandPath -Scene queue -WaitMs 950 -Restore $state -LightTheme:$LightTheme
    node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state queue
    if($LASTEXITCODE){throw 'Queue changed on reopening'}
}
if($Scene -eq 'live' -and !$Restore){
    node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state live
    if($LASTEXITCODE){throw 'Unexpected live answer'}
    if($scale -eq 2 -and $env:TEXEED_GPUI_CAPTURE -eq 'd3d'){
        # The proof report and divider move the body 83 device pixels. The heading,
        # inline TeX box, mixed Chinese/Latin and list must advance together.
        $pixels=Get-PreviewPixels 'active-0' (340/1200) (186/760) (405/1200) (138/760)
        if((Get-PreviewPixels 'completed' (340/1200) (227.5/760) (405/1200) (138/760)) -ne $pixels){
            throw "Body geometry changed during completion"
        }
        $levels=foreach($index in 0..5){
            $image=[Drawing.Bitmap]::new("$fixture/active-$index.png")
            try{
                $image.GetPixel(878,680).R
                if($index -eq 0){
                    $bg=$image.GetPixel(610,648).ToArgb()
                    $axis=foreach($range in @(@(692,850),@(862,900))){
                        $rows=foreach($y in 649..711){
                            for($x=$range[0];$x -lt $range[1];$x+=2){
                                if($image.GetPixel($x,$y).ToArgb() -ne $bg){$y;break}
                            }
                        }
                        if($rows.Count -lt 20){throw 'Missing status or lamp'}
                        ($rows[0]+$rows[-1])/2
                    }
                    if([Math]::Abs($axis[0]-$axis[1]) -gt 1){throw "Status centers differ: $axis"}
                }
            }finally{$image.Dispose()}
        }
        $count=($levels|Sort-Object -Unique).Count
        if(($LightTheme -and $count -ne 2) -or (!$LightTheme -and $count -lt 3)){throw "Status lamp samples: $levels"}
        Write-Output "Matched body, status centers $axis and lamp samples $levels"
    }
}
if($Scene -eq 'stream' -and !$Restore){
    node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state stream
    if($LASTEXITCODE){throw 'Unexpected retry or interrupted draft'}
    Compare-Region disconnect service 0.285 0.282 0.16 0.028 $false
    Compare-Region service partial 0.285 0.28 0.21 0.07 $false
    Compare-Region partial complete 0.27 0.30 0.24 0.09 $false
    Compare-Region auth-failure held 0.469 0.692 0.052 0.05 $false
    & $PSCommandPath -Scene stream -WaitMs 900 -Restore $state -LightTheme:$LightTheme
    node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state stream
    if($LASTEXITCODE){throw 'State changed on reopen'}
}
if($Scene -eq 'recovery' -and !$Restore){
    node --no-warnings "$PSScriptRoot/ai-fixture.mjs" $state recovery
    if($LASTEXITCODE){throw 'Input resumption lost its original turn or draft'}
    Compare-Region overload aborted 0.265 0.35 0.18 0.105 $false
    Compare-Region aborted recovered 0.265 0.35 0.18 0.105 $false
    & $PSCommandPath -Scene recovery -WaitMs 900 -Restore $state -LightTheme:$LightTheme
    Compare-Region recovered restored 0.266 0.11 0.42 0.28
}
if($Scene -eq 'rail' -and !$Restore){
    Compare-Region initial cancelled 0.008 0.06 0.03 0.28
    Compare-Region initial outside 0.008 0.06 0.03 0.28 $false
    Compare-Region initial returned 0.008 0.06 0.03 0.28
    Compare-Region initial reordered 0.008 0.06 0.03 0.09 $false
    foreach($entryName in 'other','note'){
        & $PSCommandPath -Scene rail -WaitMs 4500 -Restore $state -LightTheme:$LightTheme -Probe $entryName
        Compare-Region reordered "entry-$entryName" 0.008 0.06 0.03 0.28
        Compare-Region reordered "outline-$entryName" 0.008 0.06 0.03 0.28
        Compare-Region "files-$entryName" "outline-$entryName" 0.047 0.06 0.17 0.19 $false
    }
}
if($Scene -eq 'sync'){
    if($Probe -eq 'keys'){
        Compare-Region main control 0.317 0.117 0.15 0.11 $false
        Compare-Region part control 0.317 0.117 0.15 0.11
    }
    Compare-Region initial second 0.67 0.16 0.28 0.26 $false
    Compare-Region initial part 0.275 0.055 0.20 0.14 $false
    Compare-Region part home 0.67 0.16 0.28 0.26 $false
    Compare-Region home jump 0.67 0.16 0.28 0.26 $false
    Compare-Region highlight jump 0.708 0.385 0.18 0.035 $false
    Compare-Region highlight jump 0.65 0.145 0.32 0.199
    Compare-Region jump stale 0.04 0.947 0.16 0.034 $false
    Compare-Region stale margin 0.65 0.41 0.14 0.062 $false
}
if($Scene -eq 'pan' -and $Probe -eq 'wide'){
    Compare-Region initial scrolled 0.38 0.24 0.45 0.056 $false
    Compare-Region initial scrolled 0.27 0.35 0.23 0.24
}elseif($Scene -eq 'pan'){
    $x=if($Probe -eq 'chat'){0.28}else{0.67}
    Compare-Region "$Probe-forward" "$Probe-forward-idle" $x 0.14 0.27 0.50
    Compare-Region "$Probe-return" "$Probe-return-idle" $x 0.14 0.27 0.50
    Compare-Region "$Probe-forward-idle" "$Probe-return-idle" $x 0.14 0.27 0.50 $false
}
if($Scene -eq 'pan'){
    $wide=$Probe -eq 'wide'
    $cx=if($wide){542}elseif($Probe -eq 'pdf'){937}else{630}
    $cy=if($wide){202}else{293}
    $x=if($wide){.5}elseif($Probe -eq 'pdf'){.658}else{.287}
    $y=if($wide){.233}else{.142}
    $width=if($wide){.31}elseif($Probe -eq 'pdf'){.112}else{.188}
    # Compare the entire text row above the thumb. The track at y=223 DIP
    # fades after the last input even when the text has stopped.
    $height=if($wide){.05}else{.55}
    Compare-Region "$Probe-beforeMiddle" "$Probe-latched" (($cx-19)/1200) (($cy-19)/760) .031 .049 $false
    Compare-Region "$Probe-latched" "$Probe-still" $x $y $width $height
    Compare-Region "$Probe-still" "$Probe-moving" $x $y $width $height $false
    Compare-Region "$Probe-stopped" "$Probe-idle" $x $y $width $height
    Compare-Region "$Probe-idle" "$Probe-released" $x $y $width $height $false
    Compare-Region "$Probe-released" "$Probe-released-idle" $x $y $width $height
    Compare-Region "$Probe-released-idle" "$Probe-again" (($cx-19)/1200) (($cy-19)/760) .031 .049 $false
    Compare-Region "$Probe-released-idle" "$Probe-clicked" (($cx-19)/1200) (($cy-19)/760) .031 .049
    if($Probe -eq 'pdf'){
        Compare-Region pdf-clicked edge .637 .107 .021 .032 $false
        Compare-Region pdf-clicked wheeled .637 .107 .021 .032
    }
}
if($Scene -eq 'ink' -and $Probe -eq 'keys'){
    # Compare the same token after a tab and after four ASCII spaces.
    $top=Get-PreviewPixels initial (413/1200) (127/760) (24/1200) (16/760)
    $below=Get-PreviewPixels initial (413/1200) (150/760) (24/1200) (16/760)
    if($top -ne $below){throw 'Tab stop differs from four spaces'}
    Compare-Region initial plain (413/1200) (127/760) (24/1200) (16/760) $false
    Compare-Region initial restored (420/1200) (127/760) (93/1200) (16/760)
    Compare-Region initial space (413/1200) (127/760) (100/1200) (16/760) $false
    Compare-Region initial plain 0.32 0.36 0.24 0.45
}
if($Scene -eq 'manual'){
    Compare-Region before paired 0.275 0.331 0.22 0.234
    Compare-Region before reopened 0.285 0.223 0.15 0.03
}
if($Scene -eq 'fences'){
    Compare-Region wide home 0.34 0.231 0.08 0.029 $false
    Compare-Region wide afterDrag 0.34 0.231 0.08 0.029
    Compare-Region draft undo 0.31 0.34 0.25 0.17
}
if($Scene -eq 'code'){
    if((Get-Content $file|Select-String 'row_28 = 28;typed' -SimpleMatch).Count -ne 1){throw "Edited the wrong visible code line"}
    Compare-Region initial pan 0.29 0.30 0.11 0.25 $false
    Compare-Region pan idle 0.29 0.30 0.11 0.25
    Compare-Region initial at-top 0.29 0.30 0.11 0.25
    Compare-Region middle point 0.284 0.45 0.129 0.146
    Compare-Region point typed 0.284 0.45 0.129 0.146
    Compare-Region middle last 0.284 0.45 0.129 0.146 $false
}
if($Scene -eq 'zoom' -and !$Restore){
    Compare-Region fit smaller 0.65 0.15 0.316 0.55 $false
    Compare-Region fit larger 0.65 0.15 0.316 0.55 $false
    & $PSCommandPath -Scene zoom -Restore $state -WaitMs 5500 -LightTheme:$LightTheme
}

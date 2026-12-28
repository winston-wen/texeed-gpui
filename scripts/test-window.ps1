param([ValidateSet('welcome','document','light','narrow','keyboard','editing','pages','markdown')] [string]$Scene='welcome',[int]$WaitMs=1600)
$ErrorActionPreference='Stop'
$root=Split-Path $PSScriptRoot
$exe=Join-Path $root "target/debug/texeed-gpui.exe"
$fixture=Join-Path $root "artifacts/checks/$Scene"
New-Item $fixture -ItemType Directory -Force | Out-Null
Add-Type -AssemblyName System.Drawing.Common
if (-not ('WindowCheck' -as [type])) {
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class WindowCheck{
    [StructLayout(LayoutKind.Sequential)] public struct Rect {public int Left,Top,Right,Bottom;}
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h,IntPtr dc,uint flags);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h,out Rect r);
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h,IntPtr after,int x,int y,int w,int height,uint flags);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h,int msg,int w,int l);
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
    [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
}
"@
}
function Save-Frame([string]$Name){
    $rect=[WindowCheck+Rect]::new()
    if(![WindowCheck]::GetWindowRect($hwnd,[ref]$rect)){throw "Window unavailable"}
    $bmp=[Drawing.Bitmap]::new($rect.Right-$rect.Left,$rect.Bottom-$rect.Top)
    $gfx=[Drawing.Graphics]::FromImage($bmp)
    $dc=$gfx.GetHdc()
    try{
        if(![WindowCheck]::PrintWindow($hwnd,$dc,2)){throw "PrintWindow failed"}
    }finally{$gfx.ReleaseHdc($dc);$gfx.Dispose()}
    try{$bmp.Save("$fixture/$Name.png",[Drawing.Imaging.ImageFormat]::Png)}finally{$bmp.Dispose()}
}
function Send-WindowClick([int]$X,[int]$Y){
    $xy=([int]($X*$scale))+([int]($Y*$scale) -shl 16)
    [void][WindowCheck]::PostMessage($hwnd,0x200,0,$xy)
    [void][WindowCheck]::PostMessage($hwnd,0x201,1,$xy)
    [void][WindowCheck]::PostMessage($hwnd,0x202,0,$xy)
    Start-Sleep -Milliseconds 320
}
function Send-WindowKey([int]$Key){
    [void][WindowCheck]::PostMessage($hwnd,0x100,$Key,1)
    [void][WindowCheck]::PostMessage($hwnd,0x101,$Key,-1073741823)
    Start-Sleep -Milliseconds 200
}
$before=[WindowCheck]::GetForegroundWindow()
$old=[WindowCheck]::SetThreadDpiAwarenessContext(-4)
$config=@{ThemeId=if($Scene -eq 'light'){'github-light-default'}else{'ristretto'};RecentProjects=@()}
$startArgs=@{}
if($Scene -in @('document','editing','pages','markdown')){
    $file=Join-Path $fixture 'main.tex'
    Copy-Item "$root/windows/assets/new.tex" $file -Force
    if($Scene -eq 'pages'){
        (Get-Content $file -Raw).Replace('\end{document}','\newpage Second Page \newpage Third Page \end{document}') | Set-Content $file
    }
    if($Scene -eq 'markdown'){$file=Join-Path $fixture 'note.md';Set-Content $file @('# 文件标题','','今天开始写作。') -Encoding utf8NoBOM}
    $startArgs.ArgumentList='"'+$file+'"'
}elseif($Scene -ne 'welcome'){
    $config.RecentProjects=@("$fixture/main.tex","$fixture/notes/note.md")
}
$config | ConvertTo-Json | Set-Content "$fixture/settings.json" -Encoding utf8NoBOM
$previousEnv=@($env:TEXEED_GPUI_TEST_BACKGROUND,$env:TEXEED_GPUI_HOME,$env:RUST_BACKTRACE)
$env:TEXEED_GPUI_TEST_BACKGROUND='1'
$env:TEXEED_GPUI_HOME=$fixture
$env:RUST_BACKTRACE='1'
try{
    $proc=Start-Process -FilePath $exe -WorkingDirectory $fixture -WindowStyle Hidden -PassThru -RedirectStandardError "$fixture/errors.txt" -RedirectStandardOutput "$fixture/stdout.txt" @startArgs
    for($i=0;$i -lt 100;$i++){
        $proc.Refresh()
        if($proc.HasExited){Get-Content "$fixture/errors.txt" -Tail 36;throw "TeXeed exited $($proc.ExitCode)"}
        $hwnd=$proc.MainWindowHandle
        if($hwnd -ne 0){break}
        Start-Sleep -Milliseconds 100
    }
    if($hwnd -eq 0){throw 'No window handle'}
    $scale=[WindowCheck]::GetDpiForWindow($hwnd)/96
    $width=if($Scene -eq 'narrow'){620}else{1200}
    [void][WindowCheck]::SetWindowPos($hwnd,1,0,0,[int]($width*$scale),[int](760*$scale),18)
    Start-Sleep -Milliseconds $WaitMs
    Save-Frame 'initial'
    if($Scene -eq 'pages'){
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
    }
    if($Scene -eq 'narrow'){Send-WindowClick 540 730;Save-Frame 'next'}
    if($Scene -eq 'keyboard'){Send-WindowClick 207 20;Save-Frame 'view';Send-WindowKey 40;Send-WindowKey 13;Save-Frame 'theme';Send-WindowKey 40;Send-WindowKey 40;Send-WindowKey 13;Save-Frame 'changed'}
    if($Scene -eq 'light'){Send-WindowClick 55 668;Save-Frame 'selection';Send-WindowClick 198 672;Save-Frame 'removed'}
    if($Scene -eq 'editing'){[void][WindowCheck]::PostMessage($hwnd,0x102,37,1);Start-Sleep -Milliseconds 400;Save-Frame 'edited';Start-Sleep -Milliseconds 4000;Save-Frame 'failure';if(!(Get-Content -LiteralPath $file -First 1).StartsWith('%')){throw 'Live save missing'}}
    [pscustomobject]@{Scene=$Scene;Scale=$scale;FocusUnchanged=($before -eq [WindowCheck]::GetForegroundWindow());Memory=$proc.WorkingSet64;Cpu=$proc.TotalProcessorTime.TotalMilliseconds}
}finally{
    $env:TEXEED_GPUI_TEST_BACKGROUND,$env:TEXEED_GPUI_HOME,$env:RUST_BACKTRACE=$previousEnv
    if($proc -and !$proc.HasExited){
        [void]$proc.CloseMainWindow()
        if(!$proc.WaitForExit(5000)){throw "Test window did not close. PID $($proc.Id)"}
    }
    [void][WindowCheck]::SetThreadDpiAwarenessContext($old)
    Get-Content "$fixture/errors.txt" -Tail 16 -ErrorAction SilentlyContinue
}
if($proc.ExitCode -ne 0){throw "TeXeed exited $($proc.ExitCode)"}
$settings=Get-Content "$fixture/settings.json" -Raw | ConvertFrom-Json
if($Scene -eq 'keyboard' -and $settings.ThemeId -ne 'github-light-default'){throw 'Theme did not change'}
if($Scene -eq 'light' -and $settings.RecentProjects.Count -ne 0){throw 'Recent items not removed'}

# Compare the actual PDF viewport rather than the page field or the scrollbar.
function Get-PreviewPixels([string]$Name){
    $image=[Drawing.Bitmap]::new("$fixture/$Name.png")
    try{
        $left=[int]($image.Width*0.638)
        $top=[int]($image.Height*0.12)
        $region=[Drawing.Rectangle]::new($left,$top,[int]($image.Width*0.337),[int]($image.Height*0.82))
        $crop=$image.Clone($region,$image.PixelFormat)
        $stream=[IO.MemoryStream]::new()
        try{
            $crop.Save($stream,[Drawing.Imaging.ImageFormat]::Png)
            [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($stream.ToArray()))
        }finally{$crop.Dispose();$stream.Dispose()}
    }finally{$image.Dispose()}
}
if($Scene -eq 'pages'){
    $frames=@('initial','jump','blur') | ForEach-Object { Get-PreviewPixels $_ }
    if(($frames | Sort-Object -Unique).Count -ne 3){throw 'Enter and blur did not reach three distinct PDF pages'}
}
if($Scene -eq 'editing' -and (Get-PreviewPixels 'initial') -ne (Get-PreviewPixels 'failure')){
    throw 'The last successfully rendered PDF changed after a compilation error'
}

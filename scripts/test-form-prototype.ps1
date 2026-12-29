# Only run the fixture against a disposable offline copy and profile.
$ErrorActionPreference='Stop'
$root=Split-Path $PSScriptRoot
$from=Join-Path $root 'prototypes/ai-chat-v02'
$dir=(New-Item -ItemType Directory "$root/artifacts/checks/answers-prototype/$([guid]::NewGuid().ToString('N'))" -Force).FullName
foreach($name in 'reading.js','scenarios.js','currency.js'){Copy-Item "$from/$name" $dir}
$source=Get-Content "$from/index.html" -Raw
$test=Get-Content "$PSScriptRoot/answer-probe.js" -Raw
$source.Replace('</script></html>',[Environment]::NewLine+$test+[Environment]::NewLine+'</script></html>')|Set-Content "$dir/index.html" -Encoding utf8NoBOM
$edge="C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe"
$url=([Uri]"$dir\index.html").AbsoluteUri
$p=Start-Process -FilePath $edge -WindowStyle Hidden -ArgumentList @('--headless=new','--disable-gpu','--no-first-run','--disable-background-networking','--window-size=940,810',('"--user-data-dir='+$dir+'\profile"'),('--screenshot="'+$dir+'\result.png"'),$url) -PassThru
if(!$p.WaitForExit(20000)){throw 'Prototype capture did not finish'}
Add-Type -AssemblyName System.Drawing
# Edge can hand off to the new profile's process before the image is flushed.
$pic=$null
for($i=0;$i -lt 90;$i++){
    try{$pic=[Drawing.Bitmap]::new("$dir/result.png");break}catch{Start-Sleep -Milliseconds 150}
}
if(!$pic){throw "Missing screenshot in $dir"}
try{
    if($pic.GetPixel(1,$pic.Height-2).ToArgb() -ne [Drawing.Color]::FromArgb(44,167,95).ToArgb()){throw "Prototype check failed in $dir"}
}finally{$pic.Dispose()}
"Verified confirmations, keyboard routing and answer-only submission in $dir"

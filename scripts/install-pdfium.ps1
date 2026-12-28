# Use the same native engine as the Windows reference, without a .NET runtime.
$ErrorActionPreference='Stop'
$version='155.0.8057'
$package='bblanchon.pdfium.win32'
$cache=if($env:NUGET_PACKAGES){$env:NUGET_PACKAGES}else{Join-Path $HOME '.nuget/packages'}
$folder=Join-Path $cache "$package/$version"
$native='runtimes/win-x64/native/pdfium.dll'
$source=Join-Path $folder $native
$dest=Join-Path $env:LOCALAPPDATA "TeXeed-GPUI/runtime/pdfium/$version"
$bin=Join-Path $dest 'pdfium.dll'
$expected='55E7EBEF29A1EC9523D1ADB8B260A73E7DFB0F64D3F0285121D20ECD6148EF18'
if((Test-Path -LiteralPath $bin) -and (Get-FileHash -LiteralPath $bin).Hash -eq $expected){return}
New-Item -ItemType Directory -Path $dest -Force |Out-Null
if(!(Test-Path -LiteralPath $source)){
    $zip=Join-Path $dest "$package.$version.zip"
    Invoke-WebRequest "https://api.nuget.org/v3-flatcontainer/$package/$version/$package.$version.nupkg" -OutFile $zip
    if((Get-FileHash $zip).Hash -ne '2041640574532DDD97B534E33F3207FCC63BA03B7BEC9C6E82557C92E2F7D95D'){throw 'PDFium package checksum mismatch'}
    Expand-Archive -LiteralPath $zip -DestinationPath "$dest/package" -Force
    $source=Join-Path "$dest/package" $native
}
if((Get-FileHash -LiteralPath $source).Hash -ne $expected){throw 'PDFium binary checksum mismatch'}
Copy-Item -LiteralPath $source -Destination $bin -Force
if((Get-FileHash -LiteralPath $bin).Hash -ne $expected){throw 'PDFium installation checksum mismatch'}
Write-Output $bin

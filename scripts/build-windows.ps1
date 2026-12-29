# Keep existing sample edits intact, even when the same build is packaged twice.
$ErrorActionPreference='Stop'
$PSNativeCommandUseErrorActionPreference=$true
$root=Split-Path $PSScriptRoot
Push-Location $root
try{
    & "$PSScriptRoot/install-pdfium.ps1"
    cargo build --release --locked
    $target=(cargo metadata --format-version 1 --locked --no-deps|ConvertFrom-Json).target_directory
    $src=Get-Item -LiteralPath "$target/release/texeed-gpui.exe"
    $hash=(Get-FileHash -LiteralPath $src.FullName).Hash
    $name='TeXeed-GPUI-'+(Get-Date -Format yyyyMMdd)
    $folder="$root/artifacts/release/$($hash.Substring(0,12))/$name"
    New-Item -ItemType Directory -Force -Path $folder|Out-Null
    $exe=Join-Path $folder "$name.exe"
    if(!(Test-Path -LiteralPath $exe)){[IO.File]::Copy($src.FullName,$exe)}
    if((Get-FileHash -LiteralPath $exe).Hash -ne $hash){throw "Existing executable differs at $exe"}
    if(!(Test-Path -LiteralPath "$folder/sample")){
        Copy-Item -LiteralPath "$root/examples/sample" -Destination "$folder/sample" -Recurse
    }
    Write-Output $exe
}finally{Pop-Location}

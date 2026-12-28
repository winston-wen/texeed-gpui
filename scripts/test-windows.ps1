param([switch]$Windows)
$ErrorActionPreference='Stop'
$PSNativeCommandUseErrorActionPreference=$true
Push-Location (Split-Path $PSScriptRoot)
try {
    foreach($exe in 'cargo','rustc','xelatex','synctex'){
        Get-Command $exe | Select-Object Name,Source | Format-Table
    }
    & "$PSScriptRoot/install-pdfium.ps1"
    cargo fmt --check
    cargo clippy --locked --all-targets -- -D warnings
    cargo build --locked
    cargo test --locked -- --include-ignored
    if($Windows){
        foreach($scene in 'welcome','light','narrow','keyboard','profiles','document','pages','editing','markdown','dock','draft','project','rail','native','sync','options','ai','decision','history','attachments','models','stream','grade','queue','recovery'){
            $wait=if($scene -in 'document','pages','editing','dock','draft','project','rail','native','sync','options'){5500}else{1500}
            & "$PSScriptRoot/test-window.ps1" -Scene $scene -WaitMs $wait | Format-List
        }
        & "$PSScriptRoot/test-source.ps1" | Format-List
    }
} finally {Pop-Location}

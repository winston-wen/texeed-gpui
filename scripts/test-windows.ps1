param([switch]$Windows)
$ErrorActionPreference='Stop'
$PSNativeCommandUseErrorActionPreference=$true
Push-Location (Split-Path $PSScriptRoot)
try {
    foreach($exe in 'cargo','rustc','xelatex','pdftocairo'){
        Get-Command $exe | Select-Object Name,Source
    }
    cargo fmt --check
    cargo clippy --locked --all-targets -- -D warnings
    cargo build --locked
    cargo test --locked -- --include-ignored
    if($Windows){
        foreach($scene in 'welcome','light','narrow','keyboard','document','pages','editing','markdown'){
            $wait=if($scene -in 'document','pages','editing'){5500}else{1500}
            & "$PSScriptRoot/test-window.ps1" -Scene $scene -WaitMs $wait
        }
    }
} finally {Pop-Location}

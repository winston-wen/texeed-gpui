param([switch]$Windows)
$ErrorActionPreference='Stop'
$PSNativeCommandUseErrorActionPreference=$true
Push-Location (Split-Path $PSScriptRoot)
try {
    foreach($exe in 'cargo','rustc','xelatex','pdftocairo'){
        Get-Command $exe | Select-Object Name,Source | Format-Table
    }
    cargo fmt --check
    cargo clippy --locked --all-targets -- -D warnings
    cargo build --locked
    cargo test --locked -- --include-ignored
    if($Windows){
        foreach($scene in 'welcome','light','narrow','keyboard','profiles','document','pages','editing','markdown','dock','draft','project','rail','ai','decision','history','attachments','models','stream','recovery'){
            $wait=if($scene -in 'document','pages','editing','dock','draft','project','rail'){5500}else{1500}
            & "$PSScriptRoot/test-window.ps1" -Scene $scene -WaitMs $wait | Format-List
        }
    }
} finally {Pop-Location}

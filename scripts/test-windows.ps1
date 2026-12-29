param([switch]$Windows,[switch]$Direct3D)
$oldCapture=$env:TEXEED_GPUI_CAPTURE
$ErrorActionPreference='Stop'
$PSNativeCommandUseErrorActionPreference=$true
Push-Location (Split-Path $PSScriptRoot)
try {
    foreach($exe in 'cargo','rustc','latex','xelatex','dvisvgm','synctex'){
        Get-Command $exe | Select-Object Name,Source | Format-Table
    }
    & "$PSScriptRoot/install-pdfium.ps1"
    cargo fmt --check
    cargo clippy --locked --all-targets -- -D warnings
    cargo build --locked
    cargo test --locked -- --include-ignored --skip virtual_pdf_roundtrip
    if($Windows){
        & "$PSScriptRoot/test-dialogs.ps1"
        & "$PSScriptRoot/test-dialogs.ps1" -PlacementOnly
        & "$PSScriptRoot/test-dialogs.ps1" -ExportOnly
        if($Direct3D){
            $env:TEXEED_GPUI_CAPTURE='d3d'
            cargo build --locked --features window-capture
            & "$PSScriptRoot/test-dialogs.ps1" -CaretOnly
        }else{$env:TEXEED_GPUI_CAPTURE=$null}
        foreach($scene in 'welcome','light','narrow','keyboard','fullscreen','title','help','profiles','document','pages','print','editing','caret','diagnostics','markdown','instant','cells','celltools','mdmath','media','dock','draft','project','priority','index','outline','rail','native','sync','options','ai','decision','history','reading','fold','sections','marks','branch','notes','revise','math','mention','attachments','models','stream','grade','queue','recovery'){
            $wait=if($scene -in 'document','pages','print','editing','caret','diagnostics','mdmath','media','dock','draft','project','priority','index','outline','rail','native','sync','options'){5500}else{1500}
            & "$PSScriptRoot/test-window.ps1" -Scene $scene -WaitMs $wait | Format-List
        }
        & "$PSScriptRoot/test-window.ps1" -Scene decision -WaitMs 1850 -LightTheme | Format-List
        & "$PSScriptRoot/test-window.ps1" -Scene decision -WaitMs 1850 -Probe stop | Format-List
        & "$PSScriptRoot/test-window.ps1" -Scene keyboard -WaitMs 1800 -Probe hints | Format-List
        & "$PSScriptRoot/test-window.ps1" -Scene title -WaitMs 1800 -Probe themes | Format-List
        foreach($light in $false,$true){
            & "$PSScriptRoot/test-window.ps1" -Scene outlinepdf -WaitMs 6600 -LightTheme:$light | Format-List
            & "$PSScriptRoot/test-window.ps1" -Scene ai -Probe resize -WaitMs 1850 -LightTheme:$light | Format-List
            & "$PSScriptRoot/test-window.ps1" -Scene pages -Probe track -WaitMs 5500 -LightTheme:$light | Format-List
            & "$PSScriptRoot/test-window.ps1" -Scene unlock -WaitMs 1750 -LightTheme:$light | Format-List
            & "$PSScriptRoot/test-window.ps1" -Scene unlock -WaitMs 1750 -LightTheme:$light -Probe conflict | Format-List
            foreach($probe in 'aliases','numbers','ownline','graded-fields'){
                & "$PSScriptRoot/test-window.ps1" -Scene unlock -WaitMs 1900 -LightTheme:$light -Probe $probe | Format-List
            }
            & "$PSScriptRoot/test-window.ps1" -Scene unlock -WaitMs 1750 -LightTheme:$light -Probe rich | Format-List
            & "$PSScriptRoot/test-window.ps1" -Scene marks -WaitMs 2000 -LightTheme:$light -Probe pictures | Format-List
            & "$PSScriptRoot/test-window.ps1" -Scene unlock -WaitMs 1750 -LightTheme:$light -Probe wide | Format-List
            & "$PSScriptRoot/test-window.ps1" -Scene narrow -Probe levels -WaitMs 1800 -LightTheme:$light | Format-List
            foreach($case in 'focus','recents'){
                & "$PSScriptRoot/test-window.ps1" -Scene narrow -Probe $case -WaitMs 1600 -LightTheme:$light | Format-List
            }
            & "$PSScriptRoot/test-window.ps1" -Scene corners -WaitMs 2200 -LightTheme:$light |Format-List
            & "$PSScriptRoot/test-window.ps1" -Scene stream -Probe crash -WaitMs 1800 -LightTheme:$light | Format-List
            & "$PSScriptRoot/test-window.ps1" -Scene live -WaitMs 1800 -LightTheme:$light | Format-List
        }
        & "$PSScriptRoot/test-window.ps1" -Scene caret -LightTheme -WaitMs 3500 | Format-List
        & "$PSScriptRoot/test-window.ps1" -Scene reading -Probe reflow -WaitMs 1700 | Format-List
        & "$PSScriptRoot/test-window.ps1" -Scene budget -WaitMs 1800 | Format-List
        & "$PSScriptRoot/test-window.ps1" -Scene legacy -WaitMs 3500 | Format-List
        & "$PSScriptRoot/test-window.ps1" -Scene legacy -WaitMs 3500 -LightTheme -Probe send | Format-List
        & "$PSScriptRoot/test-window.ps1" -Scene cache -WaitMs 5500 | Format-List
        foreach($p in 'repair','limit','tool'){
            & "$PSScriptRoot/test-window.ps1" -Scene proof -WaitMs 1800 -Probe $p -LightTheme:($p -ne 'repair') | Format-List
        }
        foreach($p in 'md','tex','consent','readonly'){
            & "$PSScriptRoot/test-window.ps1" -Scene host -WaitMs 5500 -Probe $p -LightTheme:($p -eq 'consent') | Format-List
        }
        & "$PSScriptRoot/test-window.ps1" -Scene revise -WaitMs 1800 -Probe currency | Format-List
        & "$PSScriptRoot/test-window.ps1" -Scene revise -WaitMs 1800 -Probe invalid | Format-List
        & "$PSScriptRoot/test-window.ps1" -Scene revise -WaitMs 1800 -Probe repair | Format-List
        foreach($mode in 'related','allow','deny','readonly','discuss','clarify','manual','annotation','stale'){
            & "$PSScriptRoot/test-window.ps1" -Scene rewrite -WaitMs 1800 -Probe $mode -LightTheme:($mode -in 'allow','deny','readonly') | Format-List
        }
        & "$PSScriptRoot/test-window.ps1" -Scene annotate -WaitMs 1800 | Format-List
        & "$PSScriptRoot/test-window.ps1" -Scene annotate -WaitMs 1800 -Probe tex-currency -LightTheme | Format-List
        & "$PSScriptRoot/test-window.ps1" -Scene annotate -WaitMs 5500 -Probe pdf | Format-List
        & "$PSScriptRoot/test-window.ps1" -Scene notes -Probe targets -WaitMs 1800 | Format-List
        foreach($probe in 'wide','pdf','chat'){
            $wait=if($probe -eq 'pdf'){5500}else{1500}
            & "$PSScriptRoot/test-window.ps1" -Scene pan -Probe $probe -WaitMs $wait|Format-List
        }
        & "$PSScriptRoot/test-source.ps1" | Format-List
    }
} finally {$env:TEXEED_GPUI_CAPTURE=$oldCapture; Pop-Location}

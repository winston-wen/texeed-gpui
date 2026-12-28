$ErrorActionPreference='Stop'
$PSNativeCommandUseErrorActionPreference=$true
$old=$env:TEXEED_GPUI_TEST_VIRTUAL_PRINT
Push-Location (Split-Path $PSScriptRoot)
try {
    & "$PSScriptRoot/install-pdfium.ps1"
    $printer=Get-Printer -Name 'Microsoft Print to PDF'
    if($printer.PortName -ne 'PORTPROMPT:' -or $printer.DriverName -ne 'Microsoft Print To PDF'){
        throw 'Microsoft Print to PDF must use the Windows PDF driver and PORTPROMPT:'
    }
    $env:TEXEED_GPUI_TEST_VIRTUAL_PRINT='1'
    cargo test --locked -- printing::device::tests::virtual_pdf_roundtrip --exact --ignored --nocapture
} finally {
    $env:TEXEED_GPUI_TEST_VIRTUAL_PRINT=$old
    Pop-Location
}

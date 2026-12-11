param([Parameter(Mandatory)][string]$Installer)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$inspection = Join-Path ([IO.Path]::GetTempPath()) ('PDFree-installer-' + [guid]::NewGuid().ToString('N'))
$null = New-Item -ItemType Directory -Force -Path $inspection
try {
    $innounp = Get-Command innounp -ErrorAction SilentlyContinue
    if (!$innounp) {
        winget install --id pesale.InnoUnpacker --exact --silent --accept-package-agreements --accept-source-agreements
        $innounp = Get-Command innounp -ErrorAction Stop
    }
    & $innounp.Source -x "-d$inspection" $Installer install_script.iss
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    $manifest = Join-Path $inspection 'install_script.iss'
    if (!(Test-Path -LiteralPath $manifest)) { throw 'Installer manifest was not extracted.' }
    if (!(Select-String -LiteralPath $manifest -Pattern 'Source: ".*pdfree\.exe"' -Quiet)) { throw 'Installer did not include pdfree.exe.' }
    if (!(Select-String -LiteralPath $manifest -Pattern 'Software\\Classes\\PDFree\.PDF' -Quiet)) { throw 'Installer did not register the PDF ProgID.' }
    Write-Host 'Installer includes the executable and PDFree PDF registration.'
} finally {
    Remove-Item -Recurse -Force -LiteralPath $inspection -ErrorAction SilentlyContinue
}

param(
    [string]$Package = 'dist/PDFree',
    [string]$Output = 'dist/PDFree-setup.exe',
    [string]$Iscc = ''
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location -LiteralPath $root

$packagePath = [IO.Path]::GetFullPath((Join-Path $root $Package))
$script = [IO.Path]::GetFullPath((Join-Path $root 'installer\pdfree.iss'))
if (!(Test-Path -LiteralPath (Join-Path $packagePath 'pdfree.exe'))) {
    throw 'Run scripts/build.ps1 -Release and scripts/package.ps1 first.'
}
if (!$Iscc) {
    $Iscc = @(
        "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe",
        "$env:ProgramFiles\Inno Setup 6\ISCC.exe",
        "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe"
    ) | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
}
if (!(Test-Path -LiteralPath $Iscc)) { throw "Inno Setup compiler not found: $Iscc" }

& $Iscc "/DPackageSource=$packagePath" "/O$([IO.Path]::GetDirectoryName($Output))" "/F$([IO.Path]::GetFileNameWithoutExtension($Output))" $script
exit $LASTEXITCODE

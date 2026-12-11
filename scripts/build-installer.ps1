param(
    [string]$Package = 'dist/PDFree',
    [string]$Output = 'dist/PDFree-setup.exe',
    [string]$Iscc = ''
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location -LiteralPath $root

$packagePath = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Package)
$outputPath = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Output)
$script = Join-Path $root 'installer\pdfree.iss'
if (!(Test-Path -LiteralPath (Join-Path $packagePath 'pdfree.exe'))) {
    throw 'Run scripts/build.ps1 -Release and scripts/package.ps1 first.'
}
if (!$Iscc) {
    $Iscc = @(
        "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe",
        "$env:ProgramFiles\Inno Setup 6\ISCC.exe",
        "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe"
    ) | Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } | Select-Object -First 1
}
if (!$Iscc -or !(Test-Path -LiteralPath $Iscc -PathType Leaf)) {
    throw 'Inno Setup compiler not found. Install Inno Setup 6 or pass -Iscc with the path to ISCC.exe.'
}

$metadata = cargo metadata --locked --no-deps --format-version 1
if ($LASTEXITCODE -ne 0) { throw "cargo metadata failed with exit code $LASTEXITCODE." }
$version = (($metadata | ConvertFrom-Json).packages | Where-Object { $_.name -eq 'pdfree' }).version
if ($version -notmatch '^(\d+\.\d+\.\d+)(?:[-+].*)?$') { throw "Invalid PDFree workspace version: $version" }
$numericVersion = $Matches[1]

& $Iscc "/DPackageSource=$packagePath" "/DPDFreeVersion=$version" "/DPDFreeNumericVersion=$numericVersion" `
    "/O$([IO.Path]::GetDirectoryName($outputPath))" "/F$([IO.Path]::GetFileNameWithoutExtension($outputPath))" $script
if ($LASTEXITCODE -ne 0) { throw "ISCC failed with exit code $LASTEXITCODE." }

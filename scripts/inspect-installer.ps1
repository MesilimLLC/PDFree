param([Parameter(Mandatory)][string]$Installer)
$ErrorActionPreference = 'Stop'
$Installer = (Get-Item -LiteralPath $Installer).FullName
$tempRoot = Get-Item -LiteralPath ([IO.Path]::GetTempPath())
$inspection = New-Item -ItemType Directory -Path (Join-Path $tempRoot.FullName ('PDFree-installer-' + [guid]::NewGuid().ToString('N')))
try {
    $innounp = (Get-Command innounp.exe -CommandType Application -ErrorAction SilentlyContinue).Source
    if (!$innounp) {
        # InnoUnpacker Windows GUI upstream bundle, innounp 2.72.0.
        $url = 'https://raw.githubusercontent.com/jrathlev/InnoUnpacker-Windows-GUI/4bfd070ee6610ba5ed746379b307bf79132c304a/innounp-2/bin/innounp-2.zip'
        $archive = Join-Path $inspection.FullName 'innounp.zip'
        Invoke-WebRequest -Uri $url -OutFile $archive
        if ((Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash -ne 'D987918FA192BD05C775492BE3F49B73CBA526D74102C6BF7D81839C6CA445FA') {
            throw 'The innounp archive did not match its pinned SHA-256.'
        }
        $tools = Join-Path $inspection.FullName 'tools'
        Expand-Archive -LiteralPath $archive -DestinationPath $tools
        $innounp = Join-Path $tools 'innounp.exe'
        if (!(Test-Path -LiteralPath $innounp -PathType Leaf)) { throw 'innounp.exe was not found in the pinned archive.' }
    }
    $payload = Join-Path $inspection.FullName 'payload'
    & $innounp -x "-d$payload" $Installer pdfree.exe pdfree-cli.exe install_script.iss
    if ($LASTEXITCODE -ne 0) { throw "innounp failed with exit code $LASTEXITCODE." }
    $manifest = Join-Path $payload 'install_script.iss'
    if (!(Test-Path -LiteralPath $manifest -PathType Leaf)) { throw 'Installer manifest was not extracted.' }
    foreach ($binary in @('pdfree.exe', 'pdfree-cli.exe')) {
        if (!(Test-Path -LiteralPath (Join-Path $payload "{app}\$binary") -PathType Leaf)) { throw "Installer did not include $binary." }
    }
    if (!(Select-String -LiteralPath $manifest -SimpleMatch 'Subkey: "Software\Classes\PDFree.Installed.PDF\shell\open\command"' -Quiet)) {
        throw 'Installer did not register the installed PDF ProgID.'
    }
    Write-Host 'Installer includes both executables and PDFree PDF registration.'
} finally {
    if ($inspection.Parent.FullName -eq $tempRoot.FullName) {
        Remove-Item -Recurse -Force -LiteralPath $inspection.FullName -ErrorAction SilentlyContinue
    }
}

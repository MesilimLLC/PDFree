# Checks that a built PDFree window can be read by a local agent. It only reads:
# nothing is saved, printed, signed or deleted.
#
#   ./scripts/validate-agent-gui.ps1 [-Executable path\to\pdfree.exe]
param(
    [string]$Executable,
    [int]$McpPort = 12777
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if (!$Executable) {
    $Executable = 'release', 'debug' |
        ForEach-Object { Join-Path $root "target\$_\pdfree.exe" } |
        Where-Object { Test-Path -LiteralPath $_ } |
        Select-Object -First 1
}
if (!$Executable) { throw 'Build PDFree first: cargo build --release -p pdfree' }

$document = Join-Path $root 'tests\corpus\office.pdf'
$token = [guid]::NewGuid().ToString('N')
$socket = "pdfree-validate-$PID"
$log = Join-Path ([IO.Path]::GetTempPath()) "$socket.log"
$saved = @{}
foreach ($name in 'PDFREE_AGENT_TOKEN', 'PDFREE_AGENT_SOCKET', 'SLINT_MCP_PORT') {
    $saved[$name] = [Environment]::GetEnvironmentVariable($name)
}
$app = $null
$pipe = $null
try {
    $env:PDFREE_AGENT_TOKEN = $token
    $env:PDFREE_AGENT_SOCKET = $socket
    $env:SLINT_MCP_PORT = "$McpPort"
    $app = Start-Process -FilePath $Executable -ArgumentList '--agent-ipc=read', "`"$document`"" `
        -PassThru -RedirectStandardError $log

    # Send the token only after PDFree says it owns the name.
    $deadline = (Get-Date).AddSeconds(30)
    while (!(Select-String -LiteralPath $log -SimpleMatch "listening on $socket" -Quiet -ErrorAction SilentlyContinue)) {
        if ($app.HasExited -or (Get-Date) -gt $deadline) {
            throw "PDFree did not report that it is listening. $(Get-Content -LiteralPath $log -Raw)"
        }
        Start-Sleep -Milliseconds 200
    }

    $pipe = [IO.Pipes.NamedPipeClientStream]::new('.', $socket, [IO.Pipes.PipeDirection]::InOut)
    $pipe.Connect(10000)
    $writer = [IO.StreamWriter]::new($pipe)
    $writer.AutoFlush = $true
    $writer.NewLine = "`n"
    $reader = [IO.StreamReader]::new($pipe)
    function Send-Request($request) {
        $writer.WriteLine(($request | ConvertTo-Json -Compress))
        $line = $reader.ReadLineAsync()
        if (!$line.Wait(10000) -or !$line.Result) { throw "No answer to $($request.method)." }
        $line.Result | ConvertFrom-Json
    }

    $hello = Send-Request @{ jsonrpc = '2.0'; id = 1; method = 'system.hello'
        params = @{ protocol_version = '1'; token = $token } }
    if (!$hello.result.ok) { throw 'system.hello was refused.' }
    $state = Send-Request @{ jsonrpc = '2.0'; id = 2; method = 'gui.state' }
    if ($state.error) { throw "gui.state failed: $($state.error.message)" }
    "IPC: signed in and read the state of $($state.result.document_name)."

    @"

Check by hand while the window is open:
  1. Connect an MCP client to http://127.0.0.1:$McpPort/mcp (Slint MCP, no authentication).
     The element tree should contain source IDs such as open-btn and find-input.
  2. In an accessibility inspector, toolbar buttons should have readable names.
  3. Closing your MCP client should leave the window responsive.

Press Enter to close PDFree.
"@
    $null = [Console]::ReadLine()
}
finally {
    if ($pipe) { $pipe.Dispose() }
    if ($app -and !$app.HasExited) { Stop-Process -Id $app.Id -Confirm:$false }
    foreach ($name in $saved.Keys) { [Environment]::SetEnvironmentVariable($name, $saved[$name]) }
    Remove-Item -LiteralPath $log -ErrorAction SilentlyContinue
}

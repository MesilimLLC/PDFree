#!/usr/bin/env bash
# Checks that a built PDFree window can be read by a local agent. It only reads:
# nothing is saved, printed, signed or deleted.
#
#   bash scripts/validate-agent-gui.sh [path/to/pdfree]
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
executable=${1:-$root/target/release/pdfree}
[ -x "$executable" ] || executable=${1:-$root/target/debug/pdfree}
[ -x "$executable" ] || { echo "Build PDFree first: cargo build --release -p pdfree" >&2; exit 1; }

port=${SLINT_MCP_PORT:-12777}
socket="pdfree-validate-$$"
token=$(od -An -N16 -tx1 /dev/urandom | tr -d ' \n')
log=$(mktemp)
app=
cleanup() {
    [ -z "$app" ] || kill "$app" 2>/dev/null || true
    rm -f "$log"
}
trap cleanup EXIT

SLINT_MCP_PORT=$port PDFREE_AGENT_SOCKET=$socket PDFREE_AGENT_TOKEN=$token \
    "$executable" --agent-ipc=read "$root/tests/corpus/office.pdf" 2>"$log" &
app=$!

# Send the token only after PDFree says it owns the name.
for _ in $(seq 150); do
    grep -qF "listening on $socket" "$log" && break
    kill -0 "$app" 2>/dev/null || break
    sleep 0.2
done
grep -qF "listening on $socket" "$log" || { cat "$log" >&2; echo "PDFree is not listening." >&2; exit 1; }

PDFREE_AGENT_SOCKET=$socket PDFREE_AGENT_TOKEN=$token python3 - <<'PY'
import json, os, socket

client = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
client.settimeout(10)
client.connect("\0" + os.environ["PDFREE_AGENT_SOCKET"])
lines = client.makefile("rw", encoding="utf-8", newline="\n")


def send(request_id, method, params=None):
    request = {"jsonrpc": "2.0", "id": request_id, "method": method, "params": params or {}}
    lines.write(json.dumps(request) + "\n")
    lines.flush()
    response = json.loads(lines.readline())
    if "error" in response:
        raise SystemExit(f"{method} failed: {response['error']['message']}")
    return response["result"]


send(1, "system.hello", {"protocol_version": "1", "token": os.environ["PDFREE_AGENT_TOKEN"]})
state = send(2, "gui.state")
print(f"IPC: signed in and read the state of {state['document_name']}.")
PY

cat <<EOF

Check by hand while the window is open:
  1. Connect an MCP client to http://127.0.0.1:$port/mcp (Slint MCP, no authentication).
     The element tree should contain source IDs such as open-btn and find-input.
  2. In an accessibility inspector, toolbar buttons should have readable names.
  3. Closing your MCP client should leave the window responsive.

Press Enter to close PDFree.
EOF
read -r _

# Driving the live PDFree window

PDFree has two ways for a local agent to work with a window that is already open. Both are off until you turn them on.

| Surface | Use it for | Turned on by |
|---|---|---|
| Slint MCP | Screenshots, the element tree, clicking and typing | `SLINT_MCP_PORT` |
| Local control socket (IPC) | Reading state and driving the window through a limited, token-protected interface | `--agent-ipc` |

To read or change PDF files without a window, use [`pdfree-cli`](cli.md) or its [MCP server](mcp.md) instead.

## Slint MCP

Slint, the toolkit PDFree is built with, contains a small MCP server for looking at and operating the interface. It starts only when `SLINT_MCP_PORT` is set.

Windows:

```powershell
$env:SLINT_MCP_PORT='12777'
./target/release/pdfree.exe ./tests/corpus/office.pdf
```

Linux:

```bash
SLINT_MCP_PORT=12777 ./target/release/pdfree ./tests/corpus/office.pdf
```

The endpoint is `http://127.0.0.1:12777/mcp`.

This is not the document MCP server. That one speaks over standard input and output and works on PDF files as transactions. This one speaks HTTP and works on whatever is on the screen.

### Before you turn it on

- **It has no authentication.** It is a Slint debug feature, and PDFree adds nothing in front of it. Every program running on this computer, under any user account, can connect to the port.
- **It has full control of the window.** A connected client can press every button, including Save, Print and Delete pages, and can type into every field. The limits described for other PDFree surfaces do not apply to it.
- **It can see what you see.** Screenshots and element text include the open document, notes and form values.
- It listens on `127.0.0.1` only, so other computers cannot reach it directly.

Use it in a session you trust, with documents you are willing to show the agent, and unset the variable afterwards.

## Finding controls

Controls can be recognized in three ways:

- **Source ID**, such as `open-btn` or `find-input`. Slint MCP reports it with the element's type, label and position.
- **`accessible-id`**, such as `pdfree.toolbar.open` or `pdfree.search.input`. Slint passes it to the operating system's accessibility layer as an AccessKit author ID. Whether an accessibility client can read it depends on the platform and the client. The element data from Slint MCP 1.18.1 does not include it.
- **Visible or accessible label**, such as "Open PDF". Use this when neither ID is available. Some labels change with the state of the window or its language.

The names follow `pdfree.<surface>.<control>`. Repeated rows, such as thumbnails, bookmarks and form fields, share one source ID. Tell them apart by their label, row order or position.

## Local control socket (IPC)

A small JSON-RPC interface that reads the window's state and drives it without screenshots. Unlike Slint MCP it requires a token, limits what a client may do, and never returns typed or document text.

### Turning it on

```powershell
./target/release/pdfree.exe --agent-ipc=read ./tests/corpus/office.pdf
```

| Setting | Meaning |
|---|---|
| `--agent-ipc=read` | State and capabilities only |
| `--agent-ipc=control` (or `--agent-ipc`) | Also open, navigate, search and the safe actions |
| `--agent-ipc=full` | Also every other action |
| `--agent-ipc=off` | Do not listen, whatever is saved |
| `PDFREE_AGENT_IPC` | `off`, `read`, `control` or `full`; the command-line option wins |
| `PDFREE_AGENT_SOCKET` | Socket name; letters, digits, `.`, `-` and `_`, at most 100 |
| `PDFREE_AGENT_TOKEN` | Token to require, 16 to 1024 characters |

To have PDFree listen without an option, open **Settings** with the gear button and, under Agent control, pick Off, Read only, Control or Full. The choice is off until you change it, is saved in the file `agent-control` beside the settings as soon as you choose it, and takes effect the next time PDFree starts, including turning it off. The option and the environment variable override it. Agent control over IPC cannot open Settings; Slint MCP, which can click anything, can.

An unknown mode stops PDFree before a window appears. If the socket or token cannot be set up, PDFree says why on standard error and starts without IPC.

**Token.** Without `PDFREE_AGENT_TOKEN`, PDFree uses the file `agent-token` beside its settings (`%LOCALAPPDATA%\PDFree\` on Windows, `~/.config/pdfree/` or `$XDG_CONFIG_HOME/pdfree/` on Linux). It creates the file with 64 random hexadecimal characters, readable only by you on Linux. A file that is not valid is reported, not replaced; delete it to get a new token.

**Socket.** The default name is `pdfree-agent-<user>`: the named pipe `\\.\pipe\pdfree-agent-<user>` on Windows, and the abstract local socket of that name on Linux. When it is listening, PDFree prints `Agent control is listening on <name> in <mode> mode.` to standard error. Release builds on Windows have no console, so redirect standard error to see it.

Another program could take the same name first and receive your token. Send the token only after PDFree has reported that it is listening, and use a fresh `PDFREE_AGENT_SOCKET` name if that matters to you.

### Protocol

JSON-RPC 2.0, one object per line, at most 64 KiB per line. No batches. Up to eight connections at once. The first request must be `system.hello` within ten seconds; a wrong or missing token closes the connection with no answer.

```json
{"jsonrpc":"2.0","id":1,"method":"system.hello","params":{"protocol_version":"1","token":"<token>"}}
{"jsonrpc":"2.0","id":2,"method":"gui.state"}
{"jsonrpc":"2.0","id":3,"method":"gui.navigate","params":{"page":2}}
```

| Method | Params | Needs |
|---|---|---|
| `system.hello` | `protocol_version`, `token` | any mode |
| `gui.capabilities` | none | any mode |
| `gui.state` | none | any mode |
| `gui.open` | `path`: absolute path of an existing PDF | `control` |
| `gui.navigate` | `page`: from 1 | `control` |
| `gui.search` | `query`: at most 512 bytes | `control` |
| `gui.invoke_action` | `action`: a name from `gui.capabilities` | `control`; `full` for `full_only` actions |

What `result` holds depends on the method. `gui.state` returns the state itself; `system.hello` and `gui.capabilities` return their own details. `gui.open`, `gui.navigate`, `gui.search` and `gui.invoke_action` return `{"accepted":true,"state":{...}}`. **Accepted does not mean finished.** Opening, searching and saving continue in the background, and some actions only show a question or a native file dialog. Check `gui.state` until it shows what you expect. Native dialogs cannot be operated through IPC.

| Code | Meaning |
|---|---|
| -32700 | Not valid JSON or UTF-8 |
| -32600 | Not a valid request, or too long |
| -32601 | No such method |
| -32602 | Invalid params |
| -32001 | Not signed in |
| -32002 | The mode does not allow this |
| -32003 | The window cannot do this right now |
| -32004 | No such action |

### Which actions are safe

`gui.capabilities` lists every action the mode allows, with its risk: `safe` or `full_only`. Safe actions change only what is shown, or cancel something: page movement, zoom, view mode, most panels, find, help, and closing or cancelling dialogs. `thumbnails` and `bookmarks` are `full_only` because PDFree saves those choices. Everything that can change a document, a file or a setting, print, or open a native dialog is `full_only`, including `save`, `print`, `undo`, `open`, `close-document`, `pending-discard` and `motion-settings`. `form-next`, `form-previous`, `form-first` and `form-close` are `full_only` too, because they apply a typed field value. While the motion settings panel is open, invoking `motion-settings` again closes it.

In `control` mode, requests that would apply an unfinished field edit are refused. `password-cancel` is refused unless a password is being asked for. `gui.open` answers `-32003` when the selected form field holds a value that is not valid; its message says so, without repeating the value. `full` mode does not skip the window's own questions, such as the one about unsaved changes.

### What IPC does not reveal

`gui.state` has no passwords, note text, form values, search text, copied text or page text. It does include the document's file name, the status line and counts. Screenshots and Slint MCP are different: they show whatever is on screen.

## Troubleshooting

| Problem | What to check |
|---|---|
| Slint MCP does not answer | `SLINT_MCP_PORT` must be set before launch, and the port must be free |
| IPC does not answer | Start with `--agent-ipc`; read standard error for the reason |
| The token file is rejected | Delete `agent-token` and start again |
| `-32003` | A dialog, a background save or an unfinished field edit is in the way; read `gui.state` |
| Nothing seems to happen | A native file dialog may be waiting for a person |

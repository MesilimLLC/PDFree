# Driving the live PDFree window

PDFree has two ways for a local agent to work with a window that is already open. Both are off until you turn them on.

| Surface | Use it for | Turned on by |
|---|---|---|
| Slint MCP | Screenshots, the element tree, clicking and typing | `SLINT_MCP_PORT` |

To read or change PDF files without a window, use the document automation surfaces described in [README.md](README.md) instead.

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

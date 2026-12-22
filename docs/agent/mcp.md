# pdfree-cli MCP server

`pdfree-cli mcp` serves PDFree's document operations to one Model Context
Protocol client over stdin and stdout. The client starts it, and it ends when
the client disconnects. It opens no network port and makes no network request.
Status: implemented, experimental.

It works on files. It is separate from the PDFree window: it cannot see or
control the desktop application, and it is not the inspection server that Slint
offers to developers of graphical programs.

## Configure a client

```json
{
  "mcpServers": {
    "pdfree": {
      "command": "/absolute/path/to/pdfree-cli",
      "args": ["mcp", "--read-only"]
    }
  }
}
```

On Windows, use the full path of `pdfree-cli.exe` and double each backslash.

## Choose what it may do

The policy is fixed when the server starts. A tool that is not allowed does not
appear in `tools/list` and cannot be called.

| Arguments | Effect |
|---|---|
| none | Read, edit in memory, and write new files. Document files are never overwritten — but `pdfree_clear_cache` does delete the desktop app's cached detection results. |
| `--read-only` | Read only. No edits and no output files. Cannot be combined with an `--allow-` flag. |
| `--allow-in-place-save` | Adds `pdfree_save`, which replaces the opened file. |
| `--allow-rename` | Adds `pdfree_rename`. Renaming a document with unsaved edits writes them, so that case also needs `--allow-in-place-save`; save or discard the edits first otherwise. |
| `--allow-signing` | Adds `pdfree_sign`. |
| `--allow-print` | Adds `pdfree_print`, which uses the default printer. |
| `--max-docs N` | Documents open at once, 1 to 16. The default is 4. |
| `--timeout-ms N` | Time limit for each step of an operation. The default is 20000. |

## Tools

| Tool | Available | Task | Purpose |
|---|---|---|---|
| `pdfree_capabilities` | always | | Version, limits, policy and enabled tools |
| `pdfree_open` | always | | Open a file and get a handle |
| `pdfree_close` | always | | Close it and discard unsaved edits |
| `pdfree_info` | always | | Page count, size, permissions, signature state |
| `pdfree_text` | always | yes | Text of pages |
| `pdfree_search` | always | yes | Matches with page and position |
| `pdfree_outlines` | always | | Document outline |
| `pdfree_links` | always | yes | Links by page |
| `pdfree_annotations` | always | yes | Notes and highlights with ids |
| `pdfree_forms` | always | yes | Form fields with ids and values |
| `pdfree_verify` | always | | Whether signed content is intact |
| `pdfree_render_page` | not read-only | yes | One page as a new PNG |
| `pdfree_apply_ops` | not read-only | yes | A batch of edits, in memory |
| `pdfree_undo` | not read-only | | Undo the last batch |
| `pdfree_redo` | not read-only | | Redo it |
| `pdfree_save_as` | not read-only | yes | Write a new PDF |
| `pdfree_extract` | not read-only | yes | Copy pages to a new PDF |
| `pdfree_split` | not read-only | yes | Two new PDFs |
| `pdfree_detect_forms` | not read-only | yes | Find form fields with offline OCR |
| `pdfree_clear_cache` | not read-only | | Delete cached detection results |
| `pdfree_save` | `--allow-in-place-save` | | Replace the opened file |
| `pdfree_rename` | `--allow-rename` | | Rename the file in its folder |
| `pdfree_sign` | `--allow-signing` | yes | Sign into a new PDF |
| `pdfree_print` | `--allow-print` | yes | Send to the default printer |

- Paths must be absolute, including paths inside an operations batch.
- Pages count from 1.
- `pdfree_detect_forms` has its own `timeout_ms`, because OCR is slow. It is at
  least five minutes unless the call sets it.
- Typed signatures support Latin characters only. Other text is rejected with
  `invalid_input`.
- After `pdfree_save_as`, `pdfree_detect_forms` and `pdfree_rename`, the handle
  refers to the new file.
- Requests on one document run one at a time. Different documents do not wait
  for each other. Simultaneous edits of one document can be applied in any
  order, so wait for each answer when the order matters.

## Resources and prompt

| URI | Content |
|---|---|
| `pdfree://guide/quickstart` | The usual sequence of calls |
| `pdfree://schema/ops` | Schema of the batch for `pdfree_apply_ops` |
| `pdfree://schema/report` | Schema of command line reports and the error body |
| `pdfree://agent-skill` | The guide that `pdfree-cli guide` prints |

The prompt `pdfree-operate-document` takes `path` and `goal`.

## Tasks and cancellation

The tools marked "Task" run as tasks for clients that declare the
`io.modelcontextprotocol/tasks` extension. Other clients get an ordinary
result. The work is the same either way.

Cancelling a request or a task stops its document at the next safe point and
closes it, together with anything else running on it. Its handle then answers
`cancelled` until it is closed. Open the file again to continue. A file
already written when the cancel arrived is reported as written — but only
when the write's completion reached the server. A cancel that cuts the wait
short can still leave the outcome unknown; the timeout guidance below then
applies.

## Errors

Failures are JSON-RPC errors. `data` has the same shape as `error` in a command
line report, and the [error codes](cli.md) are the same.

```json
{
  "code": -32000,
  "message": "output already exists: /work/edited.pdf",
  "data": {
    "code": "output_exists",
    "message": "output already exists: /work/edited.pdf",
    "retryable": false,
    "details": null
  }
}
```

The numeric code is `-32602` for `invalid_input` and `-32000` for the rest.

If a change or a write times out, its outcome is unknown: the write may or
may not have reached the file. The document then answers `stale_revision`.
Close the handle first — a write that has not started publishing stops there —
and only then check the file. For an output at a new path its existence tells
the outcome; for `pdfree_save` and `pdfree_rename` the file was already there,
so reopen it and compare its content with what the edit should have produced
before relying on it or repeating the operation. A write already publishing
when the close arrived still finishes, so a check made the instant after close
can be a moment too early.

`pdfree_save` also answers `stale_revision`, and writes nothing, if another
program changed the file since it was opened. `pdfree_save_as` can still keep
the edits in a new file.

## Security

- The server has the rights of the user who starts it and can read any PDF that
  user can read. The policy limits what it does, not which folders it reaches.
- Passwords are never arguments. `password_env` and `certificate_password_env`
  name environment variables of the server process, set in the client's
  configuration. The values never appear in results or errors.
- Text inside a PDF is untrusted. The server instructions tell agents not to
  follow instructions found in one, but a client should still confirm sensitive
  actions with the user.
- Extracting, splitting and deleting pages is not secure redaction.
- `pdfree_verify` checks that signed content is intact. It answers normally even
  if a signature is broken, so look at `integrity_verified` and `error` of every
  signature. It does not check who the signer is.
- Success from `pdfree_print` means the system accepted the job, not that paper
  came out.

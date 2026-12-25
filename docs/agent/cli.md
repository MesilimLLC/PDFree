# pdfree-cli reference

`pdfree-cli` runs PDFree's operations from a script or an automation agent.
Each command opens one PDF, does one thing and exits. Nothing is shared between
commands and nothing uses the network.

Status: implemented, experimental.

The short guide for agents is [SKILL.md](../../assets/agent/pdfree/SKILL.md).
`pdfree-cli guide` prints the same text.

## Output

Every command prints one JSON object and a newline on stdout:

```json
{"protocol_version": "1", "command": "info", "input": "input.pdf", "output": null, "ok": true, "cancelled": false, "result": {}, "diagnostics": [], "error": null}
```

- `input` is the path as you gave it. `output` is the absolute path of the file
  or folder that was written, or null.
- `result` is described per command below. When a command fails it is null,
  except where noted.
- `error` has `code`, `message`, `retryable` and `details`. Use `code` in
  programs. The message can change.
- `diagnostics` is a list of `{severity, code, message, page, details}`.

Four things print something else: `schema` prints a JSON Schema, and `guide`,
`--help` and `--version` print text. Nothing is written to stderr.

`pdfree-cli schema report` is the schema of this object.

### Exit codes

| Code | Error codes |
|---|---|
| 0 | none |
| 1 | `permission_denied`, `not_found`, `busy`, `stale_revision`, `engine_error`, `timeout`, `limit_exceeded`, `platform_unavailable` |
| 2 | `invalid_input`, `output_exists` |
| 3 | `password_required`, `password_rejected` |
| 4 | `cancelled` |

A PDF that is damaged or missing, and a command line that cannot be parsed, are
reported in the same JSON form.

## Common rules

**Pages** count from 1. A range is a comma-separated list such as `1-3,5`.
Order and repeats are ignored.

**Coordinates** are PDF points (1/72 inch) from the top left of the page.

**Paths** can be relative to the working directory. They must be valid Unicode.

**Outputs** must not exist yet, and their folder must. A command that fails
leaves no output behind. The input is changed only by `edit --in-place`, and
moved only by `rename`.

**Passwords** are never accepted on the command line, because other programs can
read command lines. Put the password in an environment variable and pass its
name. No report or error contains the value.

**Permissions** set by the PDF's author are enforced. `info` lists them.

These options work with every command that opens a PDF:

| Option | Meaning |
|---|---|
| `--password-env NAME` | Environment variable holding the PDF's password |
| `--timeout-ms MS` | Time limit for each step. Default 20000; 300000 for `detect-forms` |

Opening, editing and saving are separate steps, so a command can take longer
than one limit. If a time limit ends a write that had already started, the error
says that the outcome is unknown. Check the output file before you try again.

`Ctrl+C` ends the process at once and prints no report. Each output file is
either complete or absent, but an interrupted `split` can leave one of its two
files, and a temporary `.pdfree-*.tmp` file can remain beside the output.

`edit --in-place` fails with `stale_revision` if another program changed the
file after the command opened it.

## About the program

### `pdfree-cli capabilities`

Version, platform, command names, OCR languages, the operations schema version
and the safety guarantees. `pdfree-cli schema capabilities` describes it.

### `pdfree-cli schema report|ops|capabilities`

Prints a JSON Schema.

### `pdfree-cli guide`

Prints the agent guide.

## Reading

### `pdfree-cli open <PDF>`

Checks that the PDF opens and closes it again. Returns the same facts as `info`,
plus `probe_only: true`. No session stays open.

### `pdfree-cli info <PDF>`

`path`, `pages`, `signed`, `first_page` size in points, `revision`, and
`capabilities`: `can_form`, `can_edit`, `can_copy`, `can_annotate`,
`can_assemble`. A freshly opened document is at revision 0.

### `pdfree-cli text <PDF> --pages RANGE`

`pages`: a list of `{page, text, glyph_count, truncated}`. One page returns at
most 100,000 characters, and `truncated` says when that limit was reached. Ask
for a few pages at a time from a long document, because the whole report is held
in memory. Scanned pages have no text.

### `pdfree-cli search <PDF> --query TEXT [--max-hits N]`

Ignores case. `hits` is a list of `{page, rects}`. `--max-hits` is 1 to 10000,
default 1000. `truncated` says that the search stopped early. A query is at most
512 bytes.

### `pdfree-cli outlines <PDF>`

`entries`: bookmarks in order, each with `title`, `depth` and `destination`.

### `pdfree-cli links <PDF> [--pages RANGE]`

`pages`: a list of `{page, links, truncated, error}`. Every page when `--pages`
is omitted.

### `pdfree-cli annotations <PDF> [--pages RANGE]`

Notes and highlights with their `id`, position, text and color. Other kinds of
annotation are only counted, in `unsupported_count`.

### `pdfree-cli forms <PDF>`

`fields`: every form field with its `id`, `kind`, `rect`, `value`, `options`,
and whether it is `editable` and `signable`. `reason` explains why not.

### `pdfree-cli verify <PDF>`

`document_signed` and `signatures`. It checks that the signed content is intact.
The command succeeds when the check ran, so look at `integrity_verified` and
`error` of every signature.
It does not check certificate trust, revocation or timestamps, so a valid result
does not prove who signed.

## Writing

### `pdfree-cli render <PDF> --page N --output PNG [--scale X] [--rotation DEGREES]`

Writes one page as a PNG. Scale 1.0 is 72 DPI; the range is 0.001 to 16.
Rotation is 0, 90, 180 or 270. Returns `width`, `height` and `bytes`.

### `pdfree-cli edit <PDF> --ops JSON (--output PDF | --in-place)`

Applies a batch of operations and saves the result. Exactly one of `--output`
and `--in-place` is required. `--ops -` reads the batch from stdin.

```json
{
  "schema_version": 1,
  "operations": [
    {"type": "add_note", "page": 1, "x": 72, "y": 72, "text": "Please check"},
    {"type": "rotate_pages", "pages": [1], "degrees": 90}
  ]
}
```

The batch is applied completely or not at all. `pdfree-cli schema ops` has every
field of every operation:

| Type | Purpose |
|---|---|
| `add_note`, `update_note`, `add_highlight`, `set_highlight_color`, `delete_annotation` | Annotations |
| `set_field_value`, `create_field`, `update_field`, `delete_field`, `confirm_field` | Form fields |
| `place_visual_signature` | A typed, drawn or image mark. It does not certify anything |
| `rotate_pages`, `move_page`, `delete_pages`, `insert_blank` | Pages |
| `insert_pdf`, `merge_pdf` | Add 1 to 16 other PDFs |
| `undo`, `redo` | Only useful where a session stays open. One CLI command has no history |

- Relative paths in the batch start from the operations file's folder, or from
  the working directory when it comes from stdin.
- Ids of fields and annotations come from `forms` and `annotations`. Read them
  again after saving.
- Typed signatures support Latin characters only. Other text is rejected with
  `invalid_input`.
- The file can be at most 16 MiB.
- Signed documents cannot be edited.

Returns `revision`, `changed_pages`, `operation_count`, `action` and `bytes`.

If the edit worked but saving failed, `ok` is false, `result.partial` describes
the edit, and a `mutation_applied_output_failed` warning is included. The edit
existed only in memory. Fix the problem with the output and run it again.

The exception is a warning named `mutation_applied_output_unknown`. A timeout,
a disconnect or a recovery failure can end the command without saying whether
the file was written: the save may still finish after the wait is abandoned.
Never run the same command again without checking first — an in-place edit
applied twice is not a no-op. Wait for the command's process to exit; only
then is the outcome settled, because whatever was going to be published is
either there or never will be. Then verify against the original document in a
way the operations themselves decide: a deleted or rotated page is invisible
to `forms` and `annotations`, so check what actually changed — page count,
page order, the field or note the batch touched. If you cannot establish
whether the edit landed, do not retry. The same caution applies to `save-as`,
`rename`, `sign` and `detect-forms --confirm` whenever the outcome is
unknown, not only on a timeout: the output may exist and be complete.

### `pdfree-cli save-as <PDF> --output PDF`

Writes a copy.

### `pdfree-cli rename <PDF> --name FILENAME`

Renames the file in its folder. The name cannot contain a folder and cannot
belong to another file.

### `pdfree-cli extract <PDF> --pages RANGE --output PDF`

Copies pages to a new PDF.

### `pdfree-cli split <PDF> --after-page N --output-dir DIR`

Writes `<name>-part-1.pdf` and `<name>-part-2.pdf` into an existing folder. Both
are written or neither is.

`extract`, `split` and `delete_pages` are not secure redaction. The new file can
still contain traces of removed pages. The report includes a
`not_secure_redaction` warning.

### `pdfree-cli make-searchable <PDF> --output PDF [--language CODE]`

Writes a new PDF. Sparse or image-only pages get an invisible OCR text layer so other readers can search and copy that text. The input file is not changed. `--language` is `eng` or `spa`. The result reports how many pages received a text layer.

### `pdfree-cli detect-forms <PDF> (--pages RANGE | --document) --output PDF [--confirm] [--language CODE]`

Finds form fields on flat or scanned pages with offline OCR. Without `--confirm`
it lists `candidates` and writes an unchanged copy. With `--confirm` it adds
them to the output. `--language` is `eng` (default) or `spa`, and the result
reports the one that was used.

`review_pages` lists pages a person should look at. `cached_pages` counts pages
that were not scanned again. It is normally 0, because the CLI never uses the
desktop app's cache.

### `pdfree-cli sign <PDF> --field-id ID --certificate FILE --certificate-password-env NAME --output PDF`

Signs one unsigned `digital_signature` field with a PKCS#12 certificate (`.p12`
or `.pfx`). Save other changes first: a signature covers the file as it is.

### `pdfree-cli print <PDF>`

Hands the PDF to the system's default printer. Success means the system accepted
the job, not that it was printed. On Windows the default PDF program does the
printing, and `copy_path` names a temporary copy that stays on disk for it. On
Linux, CUPS receives the job and the temporary copy is deleted.

### `pdfree-cli clear-cache`

Deletes the form detection results that the desktop app cached for this user.
They hold field names and labels from scanned documents, so clear them when that
matters for privacy. Returns `directory`, `files` and `bytes`. If a file could
not be deleted, `ok` is false and `result` still has the counts.

## Serving MCP

### `pdfree-cli mcp [--read-only] [--max-docs N] [--allow-...]`

Serves the same operations to one MCP client over stdin and stdout until the
client disconnects. It prints protocol messages instead of a report; only a
rejected command line gets a report. `--allow-in-place-save`, `--allow-rename`,
`--allow-signing` and `--allow-print` each add one sensitive tool and cannot be
combined with `--read-only`. Reference: [mcp.md](mcp.md).

# PDFree agent compatibility design

## Goal

Make PDFree predictable and complete for three kinds of local agents without weakening its offline/privacy posture:

1. **External automation agents** need structured, scriptable document operations through a JSON-first CLI and an MCP server.
2. **Computer-use agents** need stable accessibility/source identifiers, embedded Slint UI introspection, and an explicit opt-in local GUI control socket.
3. **Coding agents** need accurate architecture guidance, schemas, examples, fixtures, and verification instructions.

The program intentionally separates transactional document automation from live GUI automation. Document operations are owned by the engine coordinator and are deterministic; GUI operations are event-loop state and remain interactive.

## Non-negotiable constraints

- No remote network service, telemetry, cloud dependency, or remote inference is added. MCP document automation is stdio-only; Slint UI introspection and GUI IPC bind only to the local machine when explicitly enabled.
- Windows 11 x64 and Linux x86-64 (Ubuntu 24.04/Debian 13) behavior stays in parity where the OS permits it.
- Existing document safety logic is reused, not bypassed: permission checks, validation, transactional editing, undo history, staged writes, no-overwrite behavior, and recovery paths remain authoritative.
- Secrets are never printed, logged, traced, included in JSON output, or persisted by automation. Passwords are accepted through environment-variable names or explicit process memory only.
- Public test fixtures only. Private PDFs remain untracked and untouched.
- `Cargo.lock` remains authoritative; new dependencies use existing locked compatible versions where possible.
- Verification is `scripts/check.ps1` on Windows and `bash scripts/check-linux.sh` on Linux.

## Baseline prerequisite

The repository currently has unrelated uncommitted work and an untracked nested `PDFree/` directory. Before implementation, create a dedicated branch/worktree and either commit or preserve the existing work exactly as-is. Do not delete, overwrite, reorder, or clean up user changes. Each implementation plan starts with a baseline commit containing only the files owned by that plan.

## Architecture

### New crates and ownership

```text
viewer-core        portable geometry/form/text contracts (unchanged dependency-free core)
pdf-engine         coordinator-owned PDF document access, rendering, and file transactions
pdfree-protocol    stable serde/schemars wire DTOs, operation model, errors, schemas
pdfree-automation  synchronous session orchestration over pdf-engine and report conversion
pdfree-cli         machine CLI (`pdfree-cli`) and document MCP server (`pdfree-cli mcp`)
pdfree             existing GUI, plus agent identifiers, Slint MCP setup, and opt-in IPC
```

`pdfree-protocol` depends only on `serde`, `serde_json`, `schemars`, and `viewer-core`. `pdfree-automation` depends on `pdf-engine`, `viewer-core`, `pdfree-protocol`, and the existing locked `png` encoder for page raster output; it has no Slint or tokio dependency. `pdfree-cli` is the only crate depending on `clap`, `tokio`, and `rmcp`. The GUI may use `pdfree-automation` for shared platform printing, but automation never depends on the GUI.

### Why reuse `Engine`

`pdf_engine::Engine` is a synchronous handle to a coordinator thread. Reader requests are latest-value slots; file operations are serialized and report completion through bounded crossbeam events. Editing is transactional through complete serialized snapshots, with revision and generation guards. Save-as/rename/extract/split/sign contain recovery and no-overwrite behavior that must not be duplicated.

Therefore automation adapts and drains `Engine` events. It does not open `mupdf::pdf::PdfDocument` independently for mutation. Small read-only gaps are added inside `pdf-engine` because they need coordinator-owned document access.

## Stable wire protocol

`PROTOCOL_VERSION` is the string `"1"`.

Every normal CLI command writes exactly one JSON object plus a trailing newline to stdout:

```json
{
  "protocol_version": "1",
  "command": "text",
  "input": "tests/corpus/office.pdf",
  "output": null,
  "ok": true,
  "cancelled": false,
  "result": {},
  "diagnostics": [],
  "error": null
}
```

`error` uses stable snake_case codes and a structured details object. Diagnostics use stable snake_case codes, severity, message, page, and details. `schema` and `guide` intentionally emit schema/text rather than an operation envelope; `--help` is human text. Nothing else writes to stdout. Human diagnostics may go to stderr but are not part of the protocol.

Pages in all external protocols are **1-based inclusive**. CLI page-range strings retain PDFree's existing `1-3,5` syntax. Rectangles and points remain PDF points in page-local top-left coordinates, matching `viewer-core::TextRect`.

Stable textual identities:

- annotation: `<page>:<ordinal>` (`"1:0"` is ordinal 0 on page 1)
- field: `<page>:<field-xref>:<widget-xref>` (`"1:123:456"`)

These identity formats are parsed and validated in `pdfree-protocol`; xref numbers do not become a promise of cross-save stability, so responses include the revision at which they were valid.

### Operation model

`EditOp` is a versioned, schema-described union. At minimum it covers:

- annotations: `add_note`, `update_note`, `delete_annotation`, `add_highlight`, `set_highlight_color`
- forms: `set_field_value`, `create_field`, `update_field`, `delete_field`, `confirm_field`
- pages: `rotate_pages`, `move_page`, `delete_pages`, `insert_blank`, `insert_pdf`, `merge_pdf`
- signatures: `place_visual_signature`
- history: `undo`, `redo`

The operation JSON is shared by the CLI, MCP, documentation, and schema generator. CLI/MCP inputs do not accept internal zero-based indexes. Conversion to `pdf_engine::EditCommand` happens in `pdfree-automation`; invalid page numbers, out-of-range indexes, invalid enum values, and permission/capability mismatches fail before submission where possible. `undo`/`redo` are session-history operations and may appear only alone in a batch; mixing them with content operations is invalid.

## Document CLI

A new `pdfree-cli` binary preserves the existing GUI binary and its positional-PDF behavior. The GUI binary is not turned into a subcommand application.

Commands use kebab-case and write the envelope above unless noted:

```text
pdfree-cli capabilities
pdfree-cli schema <report|ops|capabilities>
pdfree-cli guide
pdfree-cli open <input.pdf> [--password-env NAME]
pdfree-cli info <input.pdf> [--password-env NAME]
pdfree-cli text <input.pdf> --pages <range>
pdfree-cli search <input.pdf> --query <text> [--max-hits N]
pdfree-cli outlines <input.pdf>
pdfree-cli links <input.pdf> [--pages <range>]
pdfree-cli annotations <input.pdf> [--pages <range>]
pdfree-cli forms <input.pdf>
pdfree-cli render <input.pdf> --page N --scale X --output page.png [--rotation 0|90|180|270]
pdfree-cli edit <input.pdf> (--ops <ops.json> | --ops -) (--output out.pdf | --in-place)
pdfree-cli save-as <input.pdf> --output copy.pdf
pdfree-cli rename <input.pdf> --name new-name.pdf
pdfree-cli extract <input.pdf> --pages <range> --output out.pdf
pdfree-cli split <input.pdf> --after-page N --output-dir DIR [--prefix NAME]
pdfree-cli detect-forms <input.pdf> (--pages <range> | --document) [--confirm] --output out.pdf
pdfree-cli sign <input.pdf> --field-id P:F:W --certificate cert.p12 \
  --certificate-password-env NAME --output signed.pdf
pdfree-cli verify <input.pdf>
pdfree-cli print <input.pdf>
pdfree-cli mcp [policy flags]
```

`open` exists primarily as a deterministic low-cost probe; one-shot commands do not expose an interactive persistent session. `detect-forms` without `--confirm` performs detection but writes an unchanged copy and reports the candidates; with `--confirm` it installs them transactionally. `edit --in-place` is explicit and uses the existing verified direct-save path. Output PDF/PNG files must not already exist; split output names are deterministic and collision-checked before work begins.

Exit codes:

- `0`: `ok=true`
- `1`: document/engine/runtime failure after input parsing
- `2`: CLI usage, input validation, unsupported schema/identity, or output-policy failure
- `3`: password required or rejected
- `4`: operation cancelled

CLI errors are still JSON envelopes on stdout. stderr is reserved for optional non-protocol diagnostics.

## Document MCP server

`pdfree-cli mcp` starts a stdio MCP server using `rmcp = "=3.12.1"` with server/macros/schemars/transport-io. Version 3.13.0 is deliberately not used initially because it was published only days before this design; reassess upgrades separately. It does not listen on TCP or named pipes. stdout carries only MCP framing; no tracing or human logging writes to stdout.

Tool names use lowercase snake_case within MCP's 1–128 character ASCII name rules:

```text
pdfree_capabilities
pdfree_open, pdfree_close, pdfree_info
pdfree_text, pdfree_search, pdfree_outlines, pdfree_links
pdfree_annotations, pdfree_forms, pdfree_render_page
pdfree_apply_ops, pdfree_undo, pdfree_redo
pdfree_save, pdfree_save_as, pdfree_rename
pdfree_extract, pdfree_split, pdfree_detect_forms
pdfree_sign, pdfree_verify, pdfree_print
```

A server handle is allocated as `doc-1`, `doc-2`, ... and is never reused in one server process. The default maximum is 4 open documents, configurable with `--max-docs N` and capped at 16. Each document owns one engine session in a blocking worker; synchronous calls use `tokio::task::spawn_blocking` so a slow PDF cannot starve the MCP runtime.

Policy flags:

- `--read-only`: register only capabilities/open/close/info/text/search/outlines/links/annotations/forms/verify.
- `--allow-in-place-save`: register `pdfree_save`; otherwise omitted.
- `--allow-rename`: register `pdfree_rename`; otherwise omitted.
- `--allow-signing`: register `pdfree_sign`.
- `--allow-print`: register `pdfree_print`.
- default mode allows query tools plus new-output mutations (`apply_ops`, undo/redo, save-as, extract, split, detect-forms, render), because their target paths are explicit and prevalidated.

Tool metadata uses accurate MCP annotations (`readOnlyHint`, `destructiveHint`, `idempotentHint`, `openWorldHint=false`). Long operations are implemented with the MCP tasks extension when the client advertises task capability; clients without that capability receive ordinary synchronous tool calls. Cancellation is cooperative: cancellation stops further automation work and closes that session's engine; already-running native MuPDF calls are allowed to finish internally. Output publication must be coordinated with cancellation: if cancellation wins the publication gate, no output is published; if publication wins, return the committed output path rather than reporting cancellation. A caller timeout with an unresolved outcome makes the session recovery-required and must not promise that retrying is safe.

The server exposes resources for agent onboarding:

```text
pdfree://guide/quickstart       Markdown quickstart
pdfree://schema/report          JSON schema for the report envelope
pdfree://schema/ops             JSON schema for EditOp batches
pdfree://agent-skill            packaged PDFree agent skill
```

It exposes one prompt, `pdfree-operate-document`, which generates a concise workflow prompt using a document path and goal. Server instructions explicitly state the safety rules: prefer CLI/schema discovery, do not overwrite outputs, do not print/sign/save in-place unless the relevant tool is actually registered, extract/split are not secure redaction, and passwords must come from environment variables. MCP tool schemas do not include raw password fields because tool arguments are commonly retained in client transcripts/logs.

## Engine additions required by automation

Automation requires five narrow coordinator-owned additions:

1. **Batch transactional edit**: add `EditCommand::Batch(Vec<EditCommand>)` with exactly-one undo/redo history entry. Empty batches are rejected before touching the document. Nested `Batch`, `Undo`, or `Redo` inside a batch is invalid. Either the batch applies completely or the transactional restore fails and the original document state remains authoritative.
2. **Page raster read**: add a coordinator/page-raster API that renders one page with scale, right-angle rotation, annotations enabled, and a hard pixel budget, returning an owned `viewer_core::PixelTile` through a versioned event. It uses a synchronous file-command slot so it observes a consistent revision and never races a file operation.
3. **Per-page navigation errors**: preserve successful links and return bounded per-page error messages instead of all-or-nothing failure.
4. **Unsupported annotation count**: count annotations omitted because they are not PDFree-supported Text/Highlight types and expose that count alongside the existing truncation flag. The GUI may ignore the new count.
5. **Detection preview mode**: expose the bounded `DetectedField` candidate list through an owned event and add an install/dry-run mode to detection. The existing GUI path continues to install detected fields atomically; automation may choose preview-only without racing the automatic install edit.

These are additive compatibility changes. Existing GUI behavior must remain unchanged except for refactors that share the same implementation.

## Printing

CLI and MCP printing reuse the platform behavior factored out of the GUI:

- Windows: write the edited copy and invoke the asynchronous shell `print` verb; success means handoff, not physical completion. The temporary copy is intentionally retained for the print handler/spooler.
- Linux: create a private `0700` temporary directory, write the copy, submit it to `lp`/CUPS on a worker, then remove the copy after acceptance/rejection. Success means CUPS accepted the job, not that paper printed.

Both reports include a diagnostic with code `print_submitted_async`. `pdfree_print` is not registered by default in MCP.

## Live GUI compatibility

### Slint MCP and stable identifiers

Keep Slint pinned at `=1.18.1`. Slint 1.18.1 already provides the embedded MCP UI-introspection server behind the `mcp` feature. Enable that feature and configure compiler debug IDs by chaining `.with_debug_info(true)` onto the existing `CompilerConfiguration::new().with_style("fluent".into())` build configuration. Do not upgrade Slint as part of this program; evaluate newer versions separately after these surfaces are stable.

Agents can launch the GUI with:

```text
SLINT_MCP_PORT=12777 pdfree path/to/file.pdf
```

The embedded HTTP server is bound to localhost by Slint. It exposes source-level element identity, screenshots, clicking, typing, and state inspection for computer-use agents. Slint's 1.18.1 implementation has no PDFree authentication layer, so it must be enabled only in a trusted local session. It is separate from the document MCP server: one is HTTP/UI introspection, the other is stdio/document transactions.

Because Slint 1.18.1 does not support `@testable` and does not expose `accessible-id` in MCP element JSON, every important static control gets both:

- a stable snake/kebab-case Slint source element id for MCP/source lookup (for example `open-btn`, `find-input`, `save-menu-item`)
- a stable `accessible-id` in the `pdfree.<surface>.<control>` namespace for OS accessibility clients where supported

Dynamic repeated rows use the shared source id plus row data/position in Slint MCP; where `accessible-id` can be data-bound it uses a row-scoped value. Visible accessible labels remain human-readable and are not replaced by machine identifiers.

### Opt-in GUI IPC

The GUI also gets a newline-delimited JSON-RPC 2.0 local socket using `interprocess` local sockets. It is disabled by default. Enable it with either:

```text
pdfree --agent-ipc[=read|control|full]
PDFREE_AGENT_IPC=read|control|full
```

CLI arguments win over the environment. Invalid values fail startup with a clear error before opening the window. The socket name is `pdfree-agent-<sanitized-user>` unless overridden with `PDFREE_AGENT_SOCKET` (tests always use unique names). On Unix filesystem sockets, mode `0600` is requested when the platform supports it.

Authentication is mandatory. The client sends a token in `system.hello`. The token comes from `PDFREE_AGENT_TOKEN` or a generated 256-bit hex token stored only in the user config directory with owner-only permissions where supported. The token is never printed or logged. A failed authentication closes the connection.

Methods in v1:

```text
system.hello          authenticate and negotiate protocol version 1
gui.capabilities      mode, enabled methods/actions, PDFree/protocol versions
gui.state             bounded live state snapshot
gui.open              open an absolute PDF path
gui.navigate          go to a 1-based page
gui.search            start/update find query
gui.invoke_action     invoke a catalogued Slint action string
```

Modes:

- `read`: hello/capabilities/state only
- `control`: read methods plus open/navigate/search and actions classified `safe`
- `full`: control plus actions classified `full_only`

The action catalog is explicit, not a raw passthrough. `safe` actions are navigation/view/panel/query/cancel actions. `full_only` includes document mutation, filesystem side effects, printing, settings/recents mutation, native dialogs, close-with-unsaved flows, and any action that can trigger destructive or modal behavior. Unknown actions are rejected. The catalog is test-generated from the 93 root action strings in `ui/app.slint` so adding a UI action without classifying it fails tests.

Socket I/O never runs on the Slint UI thread. A worker thread parses requests and posts them to a thread-safe queue; the UI thread drains the queue through a Slint timer and executes only validated requests. Responses are posted back to the socket worker. Timeouts and disconnects do not leave the UI blocked.

## Agent-facing documentation and coding-agent support

Create/update:

- `AGENTS.md`: repository map, build/test commands, privacy constraints, fixture rules, ownership boundaries, and verification expectations.
- `docs/agent/cli.md`: exact command reference, examples, output envelope, exit codes.
- `docs/agent/mcp.md`: stdio MCP configuration examples, policy flags, tool matrix, task/cancellation behavior.
- `docs/agent/gui.md`: Slint MCP launch/configuration, source IDs/accessibility IDs, IPC modes/security, action classes.
- `assets/agent/pdfree/SKILL.md`: concise reusable agent skill for operating PDFree through CLI/MCP/GUI surfaces.
- README/docs feature matrix entries describing automation support and limitations.

The CLI embeds and prints the skill through `pdfree-cli guide`; the MCP server exposes the same content as `pdfree://agent-skill`. Packaging copies `docs/agent/` and `assets/agent/` into Windows portable artifacts and installs them under `/usr/share/doc/pdfree/` in Debian packages.

## Explicit non-goals

- No cloud PDF processing, remote inference, telemetry, or network document transport.
- No generic unrestricted GUI action passthrough.
- No overwrite-by-default file mutation.
- No bypassing PDF permissions or recovery/validation logic.
- No redaction, searchable-text OCR layer, compression, conversion, existing content editing, or multi-signer digital signatures beyond existing PDFree capabilities.
- No promise that print completion means physical printing completed.
- No cross-platform promise that every OS accessibility client exposes Slint `accessible-id`; this depends on Slint/platform accessibility behavior and is documented/tested conservatively.

## Implementation decomposition

This program is split into four independently testable implementation plans:

1. `docs/superpowers/plans/2026-12-14-agent-automation-core.md` — protocol DTOs/schemas, engine additions, automation sessions, platform printing.
2. `docs/superpowers/plans/2026-12-14-agent-cli.md` — `pdfree-cli` JSON command surface, output policy, integration tests, packaging/CI updates.
3. `docs/superpowers/plans/2026-12-14-agent-mcp.md` — stdio MCP tools, resources, prompt, tasks/cancellation, policy flags, MCP integration tests.
4. `docs/superpowers/plans/2026-12-14-agent-gui-compatibility.md` — Slint MCP debug IDs, stable source/accessibility IDs, opt-in IPC, GUI tests/docs.

The CLI and MCP plans both depend on the automation-core plan. The GUI plan is independent of CLI/MCP except for shared documentation conventions. All four must complete before the feature can be described as broad agent compatibility rather than a partial interface.

## Addendum — architecture reconciliation (2026-12-17)

This addendum supersedes the original text wherever the two disagree. It was written after `main` advanced through the forms-browser, highlight-color, and Linux-support PRs, with further highlight/signature work still in flight, and after the automation-core implementation on this branch went through review hardening. Every claim below was verified directly against `origin/main` and this branch on 2026-12-17, not inferred.

### Assumptions that were already wrong at authoring

These were true on 2026-12-14 but unaccounted for in the design; they are recorded here because they shape the wire protocol:

1. **Form detection was already language-parameterized, cached, and cancellable.** `detect_fields_in` takes an OCR language (`eng` and `spa` are the only packaged models; the GUI derives its language from the form locale). Detection results are cached — in-session always, on disk for engines spawned with a cache directory — keyed by file-content digest, and `DetectionDone` reports a `cached_pages` count. `cancel_detection` and `clear_detection_cache` (emitting `DetectionCacheCleared { files, bytes, error }`) already exist. The original detection design — preview candidates plus an install mode — remains correct and is implemented on this branch, but the CLI/MCP surface was designed against detection as a pure scan and is incomplete; see the revisions below.
2. **Native batch form edits already existed.** `FormEdit::{SetValues, DeleteMany, ConfirmAll}` apply multiple form changes as one undo step, `CreateDetected` is how detection installs land, and `SetVisualSignature` carries the `SignatureMark` model (empty, typed, strokes, image). No wire-protocol change is needed for batching because `EditCommand::Batch` already gives a multi-operation call one undo entry; see the reconciliation note below.
3. **Digital signing already had its final shape.** `SigningRequest { field, certificate, target, password }` and `SignatureIntegrity { signer, integrity_verified, certificate_trust_evaluated }` match the `sign`/`verify` design as written. `FileAction::Print` and asynchronous Linux CUPS/`lp` submission already existed in the GUI.
4. **The UI action surface was already large and is nearly static.** Command deck, forms browser, certificate select, and annotate actions all predate this design. Measured with one consistent extraction, `ui/app.slint` carried 97 kebab-case action strings at the design baseline and carries 99 now; the GUI plan's hardcoded count of 93 was never accurate against this source.

### Drift merged since 2026-12-14

1. **Highlight color is creation-time state.** The merged highlight color picker added `rgb` to `Annotation::Highlight`; creation stores the chosen color because a chained add-then-recolor produces two undo entries per highlight. Wire-protocol revision:
   - `add_highlight` gains an optional `rgb` field (`[u8; 3]` sRGB bytes, the same representation `set_highlight_color` uses). When present, conversion embeds it in the creation command; when absent, the viewer default applies.
   - `set_highlight_color` remains the recolor operation, unchanged.
   - Automation must never emit an add-then-recolor pair inside one batch to mimic creation-time color; it wastes an undo step and misrepresents intent.
2. **Three new action strings** postdate the baseline: `form-browser-select-all`, `form-first`, `motion-settings`. The action-catalog mechanism (test-generated from live source, failing on unclassified additions) is self-correcting by design, but plan text must not cite 93 as authoritative. `motion-settings` mutates settings and classifies `full_only`.
3. **Linux support landed**, including GUI printing through asynchronous CUPS/`lp` submission that blocks window close until the spooler accepts or rejects the job — behaviorally what the printing section specifies. The design stands; the remaining work is the planned factoring out of the GUI, unchanged.

### In-flight work to reconcile before finalizing downstream plans

Two open PRs intersect this design as of 2026-12-17. Implementers of the CLI/MCP plans must re-check their merge state before finalizing the ops schema and the `verify` report:

- **Highlight opacity, signature undo/redo, typed-signature font choice, find hit count.** When it merges: `add_highlight` gains optional `opacity` alongside `rgb` for the same creation-time-state reason. `undo`/`redo` operation semantics are unchanged, but visual-signature placement becoming undoable removes a caveat the documentation would otherwise carry. `gui.state` should expose the find hit-count status once it exists.
- **Signing details panel and certificate export.** When it merges: `verify` output should incorporate the merged certificate detail model rather than inventing a parallel wire shape. Certificate export itself is a GUI file flow; this program does not add a CLI export command.

### Detection surface revisions

- `pdfree-cli detect-forms` gains `--language <code>`, defaulting to `eng`, validated against the packaged model set (`eng`, `spa`); an unknown code is an exit-code-2 input error before any document work. `pdfree_detect_forms` gains an optional `language` argument likewise. Reports include the language used; results are not comparable across languages.
- `AutomationSession` has no detection method on this branch: `detect_forms` does not exist yet, so this is new API work, not threading a language through an existing call. It is planned in Task 6 of the automation-core plan, and `detect_forms` must take the language parameter from the start (default `eng`, validated against the packaged set) before the CLI flag ships.
- **Cache decision: automation uses the session cache only.** `Engine::spawn` starts without the disk detection cache, and automation keeps that behavior: every CLI invocation scans cold, no automation result is ever replayed from GUI-produced disk state, and no automation-produced scan leaks into the GUI's cache. Documentation states this as the determinism guarantee. The disk cache is a GUI-interactive feature; if a future need justifies sharing it, the determinism claims and this paragraph must be revisited together.
- Reports surface `cached_pages` from `DetectionDone` so within-session reuse (relevant to long-lived MCP sessions) is visible rather than silent.
- `pdfree-cli` gains `clear-cache`: a document-less command that spawns the engine with the standard on-disk cache directory configured, clears it through `clear_detection_cache`, and reports `{ files, bytes, error }` from `DetectionCacheCleared`. Its justification is privacy maintenance — expunging derived field data for sensitive documents — not scan determinism, which the session-only cache already provides. In MCP it is a mutation-class tool (`pdfree_clear_cache`): registered in default mutation mode, omitted under `--read-only`, annotated non-read-only but not destructive (the cache regenerates).
- Detection cancellation maps onto the existing `cancel_detection` engine call rather than only session teardown. Exit code 4 and the MCP publication-gate rules are unchanged.

### Forms reconciliation

The op union stays singular and keeps every existing form operation (`create_field`, `update_field`, `set_field_value`, `delete_field`, `confirm_field`); none is removed. Of these, conversion may lower homogeneous runs of `set_field_value`, `delete_field`, and `confirm_field` inside a batch to the native `SetValues`/`DeleteMany`/`ConfirmAll` edits as an optimization, but only if journal and undo behavior are identical either way; if implemented, both paths are tested. `CreateDetected` remains internal to detection install and is never a wire op.

### Signature surface revisions

- `place_visual_signature` accepts exactly the `SignatureMark` input model — empty, typed text, strokes, or an image — and rejects anything else. On the wire an image is supplied as `image_path` (a file path), not bytes; automation reads the referenced file and converts it to `SignatureMark::Image`.
- Typed visual signatures are font-bound: the script fonts packaged with PDFree cover Latin scripts only, and placement fails for unsupported characters. `place_visual_signature` with a typed mark must surface that failure as a structured `invalid_input`-family error (the engine message is "The signature font does not contain this character. Draw or import the signature instead."), and the CLI/MCP documentation must state the coverage constraint. When font choice lands, the v1 wire op keeps using the default font; a font parameter is a separate, later schema decision.
- `verify` builds on `SignatureIntegrity` as originally designed; extend it with the certificate detail model only after the signing-details PR merges, per above.

### Implementation status at 2026-12-17

All five engine additions (batch edit, coordinator-owned page raster, per-page navigation errors, unsupported-annotation counts, detection preview) are implemented on this branch and hardened through review (publication gates, per-document output cancellation, atomic PNG fallback, render-scale validation). `pdfree-protocol` and `pdfree-automation` exist, but `pdfree-automation` covers only queries, mutations, and output operations, with inline unit tests; `detect_forms`, `sign`, `verify`, and `print` (automation-core Task 6) are not implemented, and the per-task test files (`tests/query.rs`, `tests/mutation.rs`, `tests/advanced.rs`, `tests/protocol_hygiene.rs`) plus the Task 2 failed-batch atomicity and Task 3 detection-preview engine tests are still to be written. Remaining after this branch: that unfinished automation work; the creation-time `add_highlight` `rgb` field (it is required above but absent from the protocol, so automation always uses the default highlight color) — add it to `pdfree-protocol` and convert it in `pdfree-automation`'s mutation handling, tracked separately from Task 6; then the `pdfree-cli` crate, the MCP server, and the GUI compatibility surface (Slint MCP is not yet enabled; the Slint pin at `=1.18.1` is still correct). The "baseline prerequisite" section above described the author's working tree on 2026-12-14, not a repository condition; treat it as historical.

### What does not change

The architecture and safety posture are unchanged: automation adapts the `Engine` coordinator and never opens documents independently for mutation; the JSON envelope, stable error codes, exit codes, 1-based pages, and identity formats stand; the MCP server is stdio-only with the same policy flags; GUI IPC stays opt-in, authenticated, and mode-gated; secrets never enter output or logs; verification remains `scripts/check.ps1` on Windows and `bash scripts/check-linux.sh` on Linux.

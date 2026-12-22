# Agent Automation Core Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build the stable wire protocol, narrow engine additions, and synchronous automation-session library that CLI and MCP surfaces can share.

**Architecture:** Add a small `pdfree-protocol` crate for versioned serde/schemars DTOs and a `pdfree-automation` crate that serializes access to `pdf_engine::Engine`, drains its events, and converts owned results into structured reports. Extend `pdf-engine` only where coordinator-owned document access is required: batch transactional edits, whole-page raster extraction, per-page link errors, and unsupported-annotation counts.

**Tech Stack:** Rust 1.97.1, `viewer-core`, `pdf-engine`/`mupdf 0.8.0`, serde, serde_json, schemars, crossbeam-channel.

**Spec:** `docs/superpowers/specs/2026-12-14-agent-compatibility-design.md`

## Global Constraints

- Before Task 1, confirm the implementation branch/worktree baseline explicitly: preserve any pre-existing user work exactly and never delete or clean the untracked nested `PDFree/` directory.
- Do not bypass pdf-engine validation, permission checks, transactional editing, staged writes, no-overwrite behavior, or recovery logic.
- External pages are 1-based inclusive; internal engine pages remain 0-based. Convert exactly at the `pdfree-automation` boundary.
- `PROTOCOL_VERSION` is exactly `"1"`; operation schema version is exactly `1`.
- Never serialize, log, trace, or persist passwords/certificate passwords. Use `pdf_engine::SecretPassword` for signing secrets.
- No Slint, tokio, clap, or rmcp dependency in `pdfree-protocol` or `pdfree-automation`.
- Keep public fixtures only under `tests/corpus/`; do not add private PDFs.
- Preserve existing GUI behavior; additive engine event fields may be ignored by the GUI but must not break it.
- Run `scripts/check.ps1` on Windows and `bash scripts/check-linux.sh` on Linux before final handoff.

## Review Focus

- A failing batch operation must not leave earlier operations from that batch visibly applied; test in Task 2.
- An edit submitted after another edit must use the latest revision or fail cleanly, never silently target a stale generation; test in Task 5.
- Output collisions must be detected before spawning expensive work and must not overwrite existing files; test in Task 5.
- Copy/print/assemble restrictions must surface as structured errors rather than empty success results; test in Tasks 4-6.
- Cancellation may leave an in-flight native MuPDF call unfinished internally, but no further operation may be submitted and the automation session must become unusable; test in Task 6.

---

### Task 1: Versioned protocol DTOs and schemas

**Files:**
- Modify: `Cargo.toml` workspace members
- Create: `crates/pdfree-protocol/Cargo.toml`
- Create: `crates/pdfree-protocol/src/lib.rs`
- Create: `crates/pdfree-protocol/src/report.rs`
- Create: `crates/pdfree-protocol/src/ops.rs`
- Create: `crates/pdfree-protocol/src/ids.rs`
- Create: `crates/pdfree-protocol/src/schema.rs`
- Test: `crates/pdfree-protocol/tests/wire.rs`

**Interfaces:**
- Consumes: `viewer_core::{TextRect, FieldKind, FieldSpec, FormValue, Annotation}` for conversion only.
- Produces:
  - `pub const PROTOCOL_VERSION: &str`
  - `pub const OP_SCHEMA_VERSION: u32`
  - `pub enum Severity { Info, Warning, Error }`
  - `pub struct Diagnostic { pub code: String, pub severity: Severity, pub message: String, pub page: Option<u32>, pub details: serde_json::Value }`
  - `pub struct ErrorBody { pub code: String, pub message: String, pub retryable: bool, pub details: serde_json::Value }`
  - `pub struct Report<T> { pub protocol_version: String, pub command: String, pub input: Option<PathBuf>, pub output: Option<PathBuf>, pub ok: bool, pub cancelled: bool, pub result: Option<T>, pub diagnostics: Vec<Diagnostic>, pub error: Option<ErrorBody> }`
  - `pub fn success<T>(command: &str, input: Option<PathBuf>, output: Option<PathBuf>, result: T, diagnostics: Vec<Diagnostic>) -> Report<T>`
  - `pub fn failure<T>(command: &str, input: Option<PathBuf>, output: Option<PathBuf>, error: ErrorBody, diagnostics: Vec<Diagnostic>) -> Report<T>`
  - `pub enum EditOp` with variants named in the spec (`add_note`, `update_note`, `delete_annotation`, `add_highlight`, `set_highlight_color`, `set_field_value`, `create_field`, `update_field`, `delete_field`, `confirm_field`, `rotate_pages`, `move_page`, `delete_pages`, `insert_blank`, `insert_pdf`, `merge_pdf`, `place_visual_signature`, `undo`, `redo`)
  - `pub struct OpBatch { pub schema_version: u32, pub operations: Vec<EditOp> }`
  - `pub fn parse_annotation_id(&str) -> Result<(u32, u32), ProtocolError>`
  - `pub fn parse_field_id(&str) -> Result<(u32, u32, u32), ProtocolError>`
  - `pub fn report_schema() -> serde_json::Value`
  - `pub fn ops_schema() -> serde_json::Value`

Use wire-local rect/point/form structs in `ops.rs` rather than deriving serde in dependency-free `viewer-core`. Implement explicit conversion functions in this crate or small extension traits. serde renames all variants/fields to snake_case.

Exact v1 operation wire shape (each object has a `type` field matching the variant names above):

```text
add_note              { page, x, y, text }
update_note           { annotation_id, text }
delete_annotation     { annotation_id }
add_highlight         { page, rects: [Rect] }
set_highlight_color   { annotation_id, rgb: [r,g,b] }
set_field_value       { field_id, value: FormValueWire }
create_field          { spec: FieldSpecWire }
update_field          { field_id, spec: FieldSpecWire }
delete_field          { field_id }
confirm_field         { field_id }
rotate_pages          { pages: [page], degrees }
move_page             { page, to }
delete_pages          { pages: [page] }
insert_blank          { after_page }
insert_pdf            { after_page, paths: [pdf-path] }
merge_pdf             { paths: [pdf-path] }
place_visual_signature { field_id, mark: SignatureMarkWire }
undo                  {}
redo                  {}
```

Exact nested shapes:

```text
Rect                 { left, top, right, bottom }     // finite PDF points, right>left, bottom>top
FormValueWire        { "kind":"text", text } | { "kind":"selection", values:[string] }
FieldSpecWire        { page, name, kind, rect, label?, required?, read_only?, options?,
                       group?, review?, date_format?, decimals? }
SignatureMarkWire    { "kind":"typed", text }
                     | { "kind":"strokes", strokes:[[[x,y]]] }
                     | { "kind":"image_path", path }
                     | { "kind":"clear" }
```

`FieldSpecWire.kind` values are `text`, `multiline`, `date`, `number`, `checkbox`, `radio`, `dropdown`, `list`, `visual_signature`, `digital_signature`. Optional defaults are: `label=name`, `required=false`, `read_only=false`, `options=[]`, `group=""`, `review=false`, `date_format="YYYY-MM-DD"`, `decimals=2`. `update_field` is a complete replacement spec, not a patch. `rotate_pages.degrees` must be a nonzero multiple of 90. `move_page.page` and `move_page.to` are independent 1-based page numbers. `after_page=0` means insert before page 1; otherwise insert after that 1-based page. `insert_pdf`/`merge_pdf` accept at most 16 PDFs, matching engine policy.

Visual-signature wire constraints mirror the engine exactly: typed text is 1-512 bytes without control characters and must be representable in the bundled Caveat font; strokes are normalized `[x,y]` coordinates in the inclusive range `0..=1` within the target field, at most 128 strokes and 16,384 total points, with at least one stroke containing two points; image bytes must be a valid PNG/JPEG no larger than 4 MiB and within the engine's dimension cap. `clear` maps to `SignatureMark::Empty`.

Paths inside an ops JSON file are resolved relative to the ops file's directory by the CLI; stdin ops resolve relative to the CLI working directory; MCP requires already-absolute paths and rejects relative paths. `image_path` must reference a PNG or JPEG and is converted to `SignatureMark::Image` bytes by automation after `viewer_core::signature_image_size` validation.

Identity strings use external 1-based pages: annotations are `"<page-1-based>:<ordinal>"` and fields are `"<page-1-based>:<field-xref>:<widget-xref>"`. Convert the page component to zero-based exactly once when constructing `NativeAnnotation`/`FieldRef`; never expose zero-based page components in wire results. `undo`/`redo` are session-history operations, not document-content children: each may appear only as the sole operation in an `OpBatch`; mixing either with any other operation is an `invalid_input` error before touching the document. Annotation IDs are evaluated against the document state immediately before the operation that uses them, not against the batch-start state. Therefore a deletion can shift later ordinals on the same page; agents should delete in descending ordinal order or use separate batches. Responses always include the final revision at which returned identities are valid.

- [ ] **Step 1: Write the failing tests**

In `crates/pdfree-protocol/tests/wire.rs`, write tests with these assertions:

```rust
#[test]
fn report_envelope_roundtrips_and_pins_protocol_version() {
    let report = success(
        "text",
        Some(PathBuf::from("in.pdf")),
        None,
        serde_json::json!({"pages": []}),
        vec![],
    );
    let text = serde_json::to_string(&report).unwrap();
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(value["protocol_version"], "1");
    assert_eq!(value["command"], "text");
    assert_eq!(value["ok"], true);
    assert_eq!(value["cancelled"], false);
    assert!(value["error"].is_null());
}

#[test]
fn textual_identity_formats_are_strict() {
    assert_eq!(parse_annotation_id("1:0").unwrap(), (1, 0));
    assert_eq!(parse_field_id("2:123:456").unwrap(), (2, 123, 456));
    for bad in ["", "0:0", "1", "1:a", "1:2:3", "1:2:3:4", "-1:0"] {
        assert!(parse_annotation_id(bad).is_err(), "annotation accepted {bad}");
    }
    for bad in ["", "0:1:2", "1", "1:a:2", "1:2", "1:2:3:4", "-1:2:3"] {
        assert!(parse_field_id(bad).is_err(), "field accepted {bad}");
    }
}

#[test]
fn operation_batch_uses_version_one_and_schema_contains_all_variants() {
    let batch: OpBatch = serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "operations": [
            {"type":"add_note","page":1,"x":72.0,"y":72.0,"text":"hello"},
            {"type":"rotate_pages","pages":[1,2],"degrees":90},
            {"type":"undo"}
        ]
    })).unwrap();
    assert_eq!(batch.schema_version, 1);
    assert_eq!(batch.operations.len(), 3);
    let schema = ops_schema().to_string();
    for name in ["add_note","update_note","delete_annotation","add_highlight","set_highlight_color","set_field_value","create_field","update_field","delete_field","confirm_field","rotate_pages","move_page","delete_pages","insert_blank","insert_pdf","merge_pdf","place_visual_signature","undo","redo"] {
        assert!(schema.contains(name), "missing {name}");
    }
}

#[test]
fn wrong_operation_schema_version_is_rejected_by_validation() {
    let batch: OpBatch = serde_json::from_value(serde_json::json!({
        "schema_version": 2,
        "operations": [{"type":"undo"}]
    })).unwrap();
    let message = batch.validate().unwrap_err().to_string();
    assert!(message.contains("schema_version"), "{message}");
}
```

Add `pub fn validate(&self) -> Result<(), ProtocolError>` to `OpBatch`; it must require `schema_version == OP_SCHEMA_VERSION` and a non-empty `operations` array for execution. Deserialization may succeed so CLI/MCP can return the protocol error in the normal envelope.

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p pdfree-protocol --test wire`
Status: **done on this branch.** `crates/pdfree-protocol` and `tests/wire.rs` already exist and pass. Do not recreate them. Before moving on to Task 4, still write the Task 2 failed-batch atomicity test and the Task 3 detection-preview test (neither exists yet); see the Execution Ledger.

- [ ] **Step 3: Implement the protocol crate**

Create the files above. Pin dependencies using versions already present in `Cargo.lock` where possible (`serde`, `serde_json`, `schemars`, `viewer-core` path dependency). Serialize optional envelope fields as explicit JSON `null` exactly as the spec shows; do not use `skip_serializing_if` on `input`, `output`, `result`, or `error`. Keep error codes strings for forward compatibility but export constants for the v1 codes used by automation (`invalid_input`, `password_required`, `password_rejected`, `permission_denied`, `not_found`, `busy`, `stale_revision`, `output_exists`, `cancelled`, `engine_error`, `timeout`, `limit_exceeded`, `platform_unavailable`).

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p pdfree-protocol`
Expected: PASS, including doc/schema generation tests.

- [ ] **Step 5: Commit**

```bash
git add Cargo.toml crates/pdfree-protocol
git commit -m "feat: add agent automation wire protocol"
```

---

### Task 2: Atomic batch edit command in pdf-engine

**Files:**
- Modify: `crates/pdf-engine/src/lib.rs` (`EditCommand`)
- Modify: `crates/pdf-engine/src/editing.rs`
- Modify: `crates/pdf-engine/src/coordinator.rs` only if dispatch validation belongs there
- Test: `crates/pdf-engine/tests/editing.rs`

**Interfaces:**
- Consumes: existing `Engine::edit(document, revision, operation, generation, command) -> bool` and `Event::Changed`/`Event::FileError`.
- Produces: `EditCommand::Batch(Vec<EditCommand>)`; one batch produces one undo/redo history entry. Nested `Batch`, `Undo`, or `Redo` inside a batch is invalid.

- [ ] **Step 1: Write the failing tests**

Add tests to `crates/pdf-engine/tests/editing.rs` using the existing temp-copy helpers:

```rust
#[test]
fn batch_edit_is_one_transaction_and_one_undo_step() {
    // Copy tests/corpus/office.pdf to a temp file, open it, then submit:
    // EditCommand::Batch(vec![
    //   EditCommand::Add(Annotation::Note { page: 0, x: 75.0, y: 100.0, text: "batch note".into() }),
    //   EditCommand::Rotate { pages: vec![0], degrees: 90 },
    // ])
    // Await Event::Changed. Assert one annotations page scan sees the note and page rotation changed.
    // Submit EditCommand::Undo and await Changed. Assert both note and rotation are gone together.
}

#[test]
fn nested_or_empty_batch_is_rejected_without_mutation() {
    // Empty Batch and Batch containing Undo must produce Event::FileError for the operation.
    // The document revision/page count/annotation count must remain unchanged and no output file is written.
}

#[test]
fn failed_batch_does_not_partially_apply() {
    // Batch a valid note with DeletePages for every page (an invalid operation because at least one page must remain).
    // Await FileError, then scan annotations/pages and assert the valid note was not retained.
}
```

Use bounded receive loops like existing tests; do not sleep arbitrarily.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p pdf-engine --test editing batch_edit -- --nocapture`
Expected: FAIL with `Batch` variant missing.

- [ ] **Step 3: Implement `EditCommand::Batch`**

Add the variant in `crates/pdf-engine/src/lib.rs`. In the native edit implementation, validate empty/nested/history commands before mutation. Apply child commands within the existing snapshot/restore transaction, not by calling the public `Engine::edit` repeatedly. The existing revision/generation checks remain outside the batch. Do not weaken the 128 MiB/201-state history accounting.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p pdf-engine --test editing`
Expected: PASS, including all pre-existing editing tests.

- [ ] **Step 5: Commit**

```bash
git add crates/pdf-engine/src/lib.rs crates/pdf-engine/src/editing.rs crates/pdf-engine/src/coordinator.rs crates/pdf-engine/tests/editing.rs
git commit -m "feat: make batch PDF edits transactional"
```

---

### Task 3: Coordinator-owned page raster, detection preview, and reader completeness gaps

**Files:**
- Create: `crates/pdf-engine/src/page_raster.rs`
- Modify: `crates/pdf-engine/src/lib.rs`
- Modify: `crates/pdf-engine/src/coordinator.rs`
- Modify: `crates/pdf-engine/src/navigation.rs`
- Modify: `crates/pdf-engine/src/detection.rs` and detection dispatch in `crates/pdf-engine/src/coordinator.rs`
- Test: `crates/pdf-engine/tests/reader.rs`
- Test: `crates/pdf-engine/tests/render.rs`
- Test: `crates/pdf-engine/tests/forms.rs`

**Interfaces:**
- Consumes: existing coordinator file-command serialization and `viewer_core::PixelTile`.
- Produces:
  - `pub fn page_raster(&self, document: u64, revision: u64, operation: u64, page: usize, scale_milli: u32, rotation: u16) -> bool` on `Engine`
  - `Event::PageRaster { document: u64, operation: u64, revision: u64, page: usize, scale_milli: u32, rotation: u16, pixels: Arc<PixelTile> }`
  - `Event::Annotations` gains `unsupported: usize`
  - link extraction returns successful pages and reports bounded per-page `ReaderError` instead of failing the entire request
  - `pub fn detect_fields_with_mode(&self, document: u64, revision: u64, operation: u64, generation: u64, pages: Vec<usize>, install: bool, language: &str) -> bool`; existing `detect_fields` delegates with `install=true` so the GUI call is unchanged
  - `Event::DetectionCandidates { document: u64, operation: u64, revision: u64, generation: u64, candidates: Arc<Vec<DetectedField>> }` emitted once detection scanning completes and before any install edit

When `install=false`, detection completion must emit `DetectionCandidates` followed by `DetectionDone` and must not enqueue `FormEdit::CreateDetected`. When `install=true`, preserve the existing GUI atomic path: emit candidates first, enqueue `CreateDetected`, emit `Changed`, then emit `DetectionDone`. Use `Arc` or clone-once ownership so the bounded candidate list (already capped by detection limits) is not duplicated repeatedly. Update GUI event pattern matches only enough to ignore the new event/fields.

`scale_milli` is scale × 1000 (`1000` = 1.0). Rotation must be one of `0`, `90`, `180`, `270`. Reject non-finite/zero scale, unsupported rotation, page out of range, stale revision, or rendered dimensions over the same hard pixel/dimension budget used by detection/rendering safety constants. The exact cap may reuse existing constants; document it in the error message.

- [ ] **Step 1: Write the failing tests**

In `crates/pdf-engine/tests/render.rs`:

```rust
#[test]
fn whole_page_raster_returns_owned_rgba_and_rotation_dimensions() {
    // Open tests/corpus/office.pdf. Request page 0 at scale_milli=1000, rotation=0.
    // Await Event::PageRaster. Assert width/height are non-zero and rgba.len() == width*height*4.
    // Request rotation=90. Assert width/height swap relative to the unrotated raster.
}

#[test]
fn page_raster_rejects_bad_scale_rotation_page_and_stale_revision() {
    // Each bad request either returns false or yields Event::FileError for that operation.
    // No success event may be emitted for a mismatched revision.
}
```

In `crates/pdf-engine/tests/reader.rs` add:

```rust
#[test]
fn annotations_report_unsupported_count_without_dropping_supported_entries() {
    // Use tests/corpus/interactive-merge.pdf or the smallest fixture containing a non-Text/Highlight annotation.
    // Await Event::Annotations and assert unsupported > 0 while supported annotations remain present.
    // If no current fixture qualifies, generate a tiny public fixture through scripts/generate-corpus.py and update tests/corpus/manifest.json in this task.
}

#[test]
fn links_keep_successful_pages_when_another_page_errors() {
    // Request links for a mixed corpus page set. Assert at least one Links event still arrives and any failure arrives as ReaderError with the page number.
}
```

In `crates/pdf-engine/tests/forms.rs` add:

```rust
#[test]
fn detection_preview_emits_candidates_without_creating_fields_or_changed_event() {
    // Open tests/corpus/scan.pdf. Call detect_fields_with_mode(..., install=false).
    // Assert DetectionCandidates arrives before DetectionDone, candidates are non-empty,
    // no Changed event is emitted for the detection operation, and forms afterwards contain no detected fields.
}

#[test]
fn detection_install_mode_preserves_existing_atomic_gui_semantics() {
    // Call detect_fields (or detect_fields_with_mode(..., true)).
    // Assert candidates arrive first, then Changed, then DetectionDone for the same operation.
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p pdf-engine --test render page_raster -- --nocapture`
Expected: FAIL because `page_raster`/`Event::PageRaster` do not exist.

- [ ] **Step 3: Implement the narrow engine additions**

Implement `page_raster.rs` using coordinator-owned `PdfDocument` access and Matrix/pixmap conversion already used by detection/raster code. Serialize it through the existing file-command slot so it observes a consistent revision and cannot race file operations. Do not use UI tile queues for this API.

Add `unsupported` counting in annotation scanning where unsupported annotation types are currently skipped. Update `Event::Annotations` construction and GUI pattern matches minimally (`..` or explicit ignored field). Change navigation link extraction so a page error is emitted as `ReaderError` with that page and does not discard successful pages.

For detection, add `install: bool` to `FileCommandAction::Detect`; keep it internal rather than changing the GUI-facing `detect_fields` behavior. Clone or share the bounded `job.found` vector before moving it into `FormEdit::CreateDetected` so `DetectionCandidates` is owned and deterministic. In preview mode, mark the operation complete without touching the journal or document content. Preserve cancellation and stale-revision behavior exactly.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p pdf-engine`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/pdf-engine/src crates/pdf-engine/tests crates/pdfree/src/editing.rs
git commit -m "feat: expose safe page raster and complete reader metadata"
```

---

### Task 4: Automation session lifecycle and read-only queries

**Files:**
- Modify: `Cargo.toml` workspace members
- Create: `crates/pdfree-automation/Cargo.toml`
- Create: `crates/pdfree-automation/src/lib.rs`
- Create: `crates/pdfree-automation/src/session.rs`
- Create: `crates/pdfree-automation/src/events.rs`
- Create: `crates/pdfree-automation/src/query.rs`
- Create: `crates/pdfree-automation/src/error.rs`
- Test: `crates/pdfree-automation/tests/query.rs`

**Interfaces:**
- Consumes: `pdf_engine::{Engine, Event, EngineError, DocumentInfo}` and protocol DTOs from Task 1.
- Produces:
  - `pub struct AutomationSession` (cheap clone around `Arc<Mutex<...>>`)
  - `pub struct OpenOptions { pub path: PathBuf, pub password: Option<String>, pub timeout: Duration }`
  - `pub fn open(options: OpenOptions) -> Result<Self, AutoError>` as `impl AutomationSession`
  - `pub fn info(&self) -> Result<DocumentInfoResult, AutoError>`
  - `pub fn text(&self, pages: &[usize]) -> Result<Vec<PageTextResult>, AutoError>`
  - `pub fn search(&self, query: &str, max_hits: usize) -> Result<SearchResult, AutoError>`
  - `pub fn outlines(&self) -> Result<OutlinesResult, AutoError>`
  - `pub fn links(&self, pages: Option<&[usize]>) -> Result<LinksResult, AutoError>`
  - `pub fn annotations(&self, pages: Option<&[usize]>) -> Result<AnnotationsResult, AutoError>`
  - `pub fn forms(&self) -> Result<FormsResult, AutoError>`
  - `pub fn render_page(&self, page: usize, scale: f32, rotation: u16, output: &Path) -> Result<RenderResult, AutoError>`
  - `pub fn revision(&self) -> u64`, `pub fn path(&self) -> PathBuf`, `pub fn cancel(&self)`, `pub fn is_cancelled(&self) -> bool`

All public query arguments and result page fields use 1-based pages. Internally convert once. `render_page` writes PNG using the existing locked `png = 0.18.1` dependency; do not add a duplicate image stack or shell out to external image tools.

Exact v1 result field shapes (serde/schemars structs in `pdfree-automation`, re-exported for CLI/MCP use):

```text
DocumentInfoResult {
  path, revision, pages, signed,
  first_page: { width, height },
  capabilities: { can_form, can_edit, can_copy, can_annotate, can_assemble }
}
PageTextResult { revision, page, text, glyph_count, truncated }
SearchResult {
  revision, query, hits: [{ page, rects: [Rect] }], hit_count,
  scanned_pages, total_pages, truncated, errors
}
OutlinesResult {
  revision, entries: [{ title, depth, destination: LinkDestinationWire }], truncated
}
LinksResult {
  revision, pages: [{ page, links: [{ bounds: Rect, destination: LinkDestinationWire }], truncated, error? }]
}
LinkDestinationWire = { "kind":"internal", page, x, y }
                    | { "kind":"external", uri }
                    | { "kind":"unsupported", action }
AnnotationsResult {
  revision, pages: [{ page, annotations: [AnnotationResult], truncated }],
  unsupported_count
}
AnnotationResult {
  id, kind: "note"|"highlight", page, ordinal,
  x?, y?, text?, rects?, rgb, opacity, editable
}
FormsResult { revision, fields: [FormFieldResult] }
FormFieldResult {
  id, page, field_xref, widget_xref, name, label, kind, rect,
  required, read_only, options, group, review, date_format, number_format,
  currency, decimals,
  value: FormValueWire, export_values, export_value,
  editable, signable, authorable, reason, detection?, password, multi_select
}
RenderResult { revision, page, output, width, height, scale, rotation, bytes }
```

`text` is line-joined plain text reconstructed from the bounded glyph snapshot; glyph coordinates are intentionally not serialized in v1 because full glyph arrays are large and search results already expose hit rectangles. `detection` contains `{ score, origin: Rect }` when present. Optional annotation fields are present only for the relevant kind. `error` inside a links page is a bounded string for that page only; it is not a whole-command failure. Every result struct that depends on document identity includes the revision either itself or through its enclosing result.

- [ ] **Step 1: Write the failing tests**

In `crates/pdfree-automation/tests/query.rs`:

```rust
#[test]
fn open_info_and_text_use_one_based_pages_and_copy_permission() {
    let mut session = AutomationSession::open(OpenOptions {
        path: fixture("office.pdf"),
        password: None,
        timeout: Duration::from_secs(20),
    }).unwrap();
    let info = session.info().unwrap();
    assert!(info.pages >= 1);
    assert!(info.capabilities.can_copy);
    let pages = session.text(&[1]).unwrap();
    assert_eq!(pages[0].page, 1);
    assert!(pages[0].text.contains("PDFree fixture"));

    let restricted = AutomationSession::open(OpenOptions {
        path: fixture("restricted-copy.pdf"),
        password: Some("pdfree-test".into()),
        timeout: Duration::from_secs(20),
    }).unwrap();
    let err = restricted.text(&[1]).unwrap_err();
    assert_eq!(err.code(), "permission_denied");
}

#[test]
fn wrong_password_and_missing_password_have_distinct_codes() {
    // encrypted.pdf + None => password_required
    // encrypted.pdf + Some("wrong") => password_rejected
}

#[test]
fn search_outlines_links_annotations_forms_and_render_are_structured() {
    // office/navigation/interactive-merge fixture assertions:
    // search result hit pages are 1-based; outlines truncated flag is preserved;
    // links pages can contain partial errors; annotations include unsupported count;
    // forms include stable field-id strings; render creates a non-empty PNG whose signature is [137,80,78,71,13,10,26,10].
}
```

Use unique temp output paths and clean only files created by the test.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p pdfree-automation --test query`
Status: the `pdfree-automation` crate already exists. Expected: FAIL only because `tests/query.rs` is not written yet. Write it, then run it.

- [ ] **Step 3: Implement the session and query adapter**

Implement one engine per session with `Engine::spawn(1)` so each MCP/CLI document has a bounded single-worker raster backend rather than inheriting the GUI's multi-worker rendering posture. Serialize all calls with an internal mutex. Allocate document id/generation/operation/search ids monotonically per process. Opening sends `open` or `open_with_password` and drains events until matching `Opened` or `Error`; unrelated events are ignored but bounded. Every query validates cancellation state, page range, permissions, and revision before submitting. Event draining must match document/operation/revision/page identities and treat channel disconnect/timeout as `engine_error`/`timeout` without panicking.

Forms are collected page by page using the existing forms wanted-set API. Results convert field references into stable textual IDs valid at the current revision. Search drains until `done` or max hits, then issues a replacement empty search or drops the search state so stale hits cannot leak into a later search.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p pdfree-automation --test query`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add Cargo.toml crates/pdfree-automation
git commit -m "feat: add automation document query sessions"
```

---

### Task 5: Transactional mutations and output operations

**Files:**
- Create: `crates/pdfree-automation/src/ops_convert.rs`
- Create: `crates/pdfree-automation/src/output.rs`
- Create: `crates/pdfree-automation/src/mutation.rs`
- Modify: `crates/pdfree-automation/src/lib.rs`
- Test: `crates/pdfree-automation/tests/mutation.rs`

**Interfaces:**
- Consumes: `AutomationSession` and query methods from Task 4; `EditOp`/`OpBatch` from Task 1.
- Produces:
  - `pub fn apply_ops(&self, batch: &OpBatch) -> Result<MutationResult, AutoError>`
  - `pub fn undo(&self) -> Result<MutationResult, AutoError>`
  - `pub fn redo(&self) -> Result<MutationResult, AutoError>`
  - `pub fn save(&self) -> Result<OutputResult, AutoError>`
  - `pub fn save_as(&self, output: &Path) -> Result<OutputResult, AutoError>`
  - `pub fn rename(&self, name: &str) -> Result<OutputResult, AutoError>`
  - `pub fn extract(&self, pages: &[usize], output: &Path) -> Result<OutputResult, AutoError>`
  - `pub fn split(&self, after_page: usize, output_dir: &Path, prefix: Option<&str>) -> Result<SplitResult, AutoError>`
  - `pub fn validate_new_output(path: &Path, extension: &str) -> Result<(), AutoError>`

Exact v1 mutation/output result shapes:

```text
MutationResult {
  revision, dirty, can_undo, can_redo, focus_page,
  changed_pages: [page], operation_count, diagnostics: [Diagnostic]
}
OutputResult { path, bytes, action, revision, diagnostics: [Diagnostic] }
SplitResult {
  output_dir, files: [{ path, bytes, pages: [page] }], revision,
  diagnostics: [Diagnostic]
}
```

`action` is `save`, `save_as`, `rename`, `extract`, or `split`. `focus_page` is external 1-based. `changed_pages` is sorted/deduplicated when the conversion layer can determine it; use an empty array rather than zero-based or unknown sentinel values. `SplitResult.files` is deterministic in page order. Extract/split/delete-page-oriented outputs that could be mistaken for redaction carry diagnostic code `not_secure_redaction` with severity `warning`.

- [ ] **Step 1: Write the failing tests**

In `crates/pdfree-automation/tests/mutation.rs`:

```rust
#[test]
fn batch_ops_roundtrip_and_undo_redo_update_revision() {
    // Temp-copy office.pdf. Apply add_note + rotate_pages in one OpBatch.
    // Assert revision increments once, dirty=true, can_undo=true.
    // Undo once: both changes disappear. Redo once: both return.
}

#[test]
fn output_policy_rejects_collision_parent_missing_and_wrong_extension_before_work() {
    // save_as/extract/render targets: existing file, missing parent, wrong extension.
    // Error code output_exists/invalid_input; source bytes unchanged; no target modification time/content change.
}

#[test]
fn save_as_extract_and_split_create_expected_new_files() {
    // Temp-copy mixed.pdf. Add note, save-as out.pdf. Reopen output through AutomationSession and assert note/page count.
    // Extract pages "2-3" converted to internal zero-based pages; output has two pages.
    // Split after_page=2 in a four-or-more-page fixture; first output pages 1-2, second starts at 3.
    // Responses carry diagnostic code not_secure_redaction for extract/delete-oriented outputs where applicable.
}

#[test]
fn undo_redo_ops_are_session_history_only_and_cannot_mix_with_content_ops() {
    // Apply one note. A batch containing only {"type":"undo"} performs undo through EditCommand::Undo.
    // A batch mixing undo with add_note is rejected invalid_input before any mutation.
}

#[test]
fn permission_denied_operations_are_structured_and_do_not_write() {
    // restricted-copy.pdf extraction fails permission_denied and target absent.
    // document without can_assemble rejects rotate/delete/insert before submission.
}

#[test]
fn operations_use_current_revision_and_do_not_succeed_after_stale_state() {
    // Apply one valid op, then internally stale revision cannot be used because API reads current state.
    // Force generation invalidation by close/drop or replacement in a test hook only if available; otherwise assert revision mismatch surfaced as engine_error/stale_revision through a direct stale engine call in pdf-engine tests.
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p pdfree-automation --test mutation`
Expected: FAIL because methods/modules do not exist.

- [ ] **Step 3: Implement conversion, validation, and serialized file operations**

Implement `ops_convert.rs` as the only place that converts external 1-based operations to `EditCommand`. Validate page bounds, rectangle ordering/bounds, enum compatibility, field identities, and capabilities before submission. Convert `insert_blank.after_page`/`insert_pdf.after_page` directly to the engine insertion index (`0` before page 1, `N` after external page N); `merge_pdf` maps to `EditCommand::Append`, which the engine resolves against the page count when each batch child executes, so `merge_pdf(A)` followed by `merge_pdf(B)` cannot collapse onto one precomputed position. Convert both `move_page.page` and `move_page.to` by subtracting 1. Map `confirm_field` to `FormEdit::Confirm`; do not confuse it with detection preview/install mode. A batch containing exactly one `undo`/`redo` operation bypasses content conversion and submits the corresponding top-level history command; reject mixed history/content batches before mutation. Represent multi-operation content calls as `EditCommand::Batch`; a single content operation still uses Batch to preserve identical semantics.

Implement `validate_new_output`: require an absolute path whose parent exists and is a directory, require the expected extension case-insensitively, reject existing files/symlinks, and return `output_exists`/`invalid_input`. The automation crate itself rejects relative paths; CLI resolves relative paths to absolute before calling it, and MCP passes absolute paths. `split` precomputes the exact output names and rejects collisions before invoking engine split.

Track state transitions from `Event::Changed` and `Event::FileDone`: revision, dirty, undo/redo, output path, and switched source path after save-as/rename. `save` uses direct-save semantics and never uses it unless explicitly invoked. Do not expose in-place save as part of `apply_ops`; it remains a separate explicit method.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p pdfree-automation --test mutation`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/pdfree-automation
git commit -m "feat: add transactional automation mutations"
```

---

### Task 6: Form detection, digital signing, printing, and cancellation semantics

**Files:**
- Create: `crates/pdfree-automation/src/forms_detect.rs`
- Create: `crates/pdfree-automation/src/signing.rs`
- Create: `crates/pdfree-automation/src/print.rs`
- Modify: `crates/pdfree/Cargo.toml` and `crates/pdfree/src/forms.rs` or `crates/pdfree/src/app.rs` only to reuse shared printing implementation
- Test: `crates/pdfree-automation/tests/advanced.rs`

**Interfaces:**
- Consumes: `AutomationSession` from Tasks 4-5, `pdf_engine::{SigningRequest, SecretPassword, verify_signature}`.
- Produces:
  - `pub fn detect_forms(&self, pages: DetectScope, confirm: bool, language: &str, output: &Path) -> Result<DetectFormsResult, AutoError>`
  - `pub enum DetectScope { Pages(Vec<usize>), Document }` (external pages are 1-based)
  - `pub fn sign(&self, field_id: &str, certificate: &Path, certificate_password: SecretPassword, output: &Path) -> Result<SignResult, AutoError>`
  - `pub fn verify(&self) -> Result<VerifyResult, AutoError>`
  - `pub fn print(&self) -> Result<PrintResult, AutoError>`
  - `pub fn create_print_target(stem: &str, operation: u64) -> Result<PrintCopyTarget, AutoError>`
  - `pub fn cleanup_print_target(target: PrintCopyTarget)`
  - `pub fn invoke_system_print(path: &Path) -> Result<PrintSubmission, AutoError>` for GUI reuse; on Linux this is the blocking CUPS submission primitive, while GUI retains its existing async UI-status wrapper

Exact v1 advanced result shapes:

```text
DetectFormsResult {
  revision, candidates: [DetectedFieldResult], installed,
  review_pages: [page], processed_pages: [page], cancelled, output
}
DetectedFieldResult { spec: FieldSpecWire, confidence: { score, origin: Rect } }
SignResult {
  output, field_id, signer, integrity_verified,
  certificate_trust_evaluated, bytes, revision
}
VerifyResult {
  document_signed, signatures: [{
    field_id, signer, integrity_verified, certificate_trust_evaluated, error?
  }]
}
PrintResult { submitted, platform, copy_path?, diagnostics: [Diagnostic] }
PrintSubmission { submitted, platform, async_handoff, message? }
```

Unconfirmed detection must use Task 3's preview mode and must not install fields; it saves an unchanged copy only because the CLI contract requires an output artifact. Confirmed detection uses install mode, so the existing coordinator-created `CreateDetected` edit remains one undoable batch, and then saves to the explicit new output. Signing validates a single unsigned digital signature field, preserves secret hygiene, and returns integrity status from reopen/verification. `print` reports async submission semantics exactly as the spec. On Windows `copy_path` is included because the print copy is retained for the shell handler/spooler; on Linux it is `null` after private cleanup.

- [ ] **Step 1: Write the failing tests**

In `crates/pdfree-automation/tests/advanced.rs`:

```rust
#[test]
fn unconfirmed_detection_reports_candidates_without_installing_fields() {
    // scan.pdf fixture. unconfirmed detection output reopens with zero detected installed fields
    // while candidates is non-empty and review metadata is structured.
}

#[test]
fn confirmed_detection_installs_fields_in_one_undoable_step_when_ocr_available() {
    // Use PDFREE_OCR_DIR as existing tests do. flat-form.pdf or scan.pdf.
    // confirmed output reopens with detected fields. Apply undo in the original session before save only if feasible;
    // at minimum assert one MutationResult revision change for the whole install rather than one per field.
}

#[test]
fn signing_rejects_missing_unsigned_field_and_never_exposes_certificate_password() {
    // flat-form fixture without signature => invalid_input/permission_denied.
    // If a public signing fixture already exists, use it; otherwise test rejection paths only.
    // Force an error and assert err.to_string()/JSON details do not contain the test certificate password.
}

#[test]
fn cancellation_prevents_further_operations() {
    // Start detection on scan.pdf in a thread, cancel quickly, then assert subsequent info/text/apply_ops return cancelled.
}

#[test]
fn print_entrypoint_reports_async_submission_or_structured_platform_unavailable() {
    // Do not require a physical printer. On Linux CI without CUPS, accept a structured engine_error/platform_unavailable.
    // On Windows, do not invoke the real shell print verb in unit tests; test validation/temp-copy path construction behind a dry-run internal hook.
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p pdfree-automation --test advanced`
Expected: FAIL because the methods do not exist.

- [ ] **Step 3: Implement detection/signing/printing/cancellation**

Detection drives `Engine::detect_fields_with_mode(..., install=confirm)` with an OCR `language` carried through from the start (default `eng`, validated against the packaged `eng`/`spa` set before any document work; `detect_fields_with_mode` currently hardcodes `eng`, so Task 3 must add the language parameter to it, with `detect_fields` still delegating as `eng`) and consumes `DetectionCandidates` plus progress events until `DetectionDone`/error. For `confirm=false`, fail the operation if any `Changed` event arrives for the detection operation; this catches a mode-dispatch regression. For `confirm=true`, require the atomic `Changed` before `DetectionDone` ordering guaranteed in Task 3. Cancellation uses the existing cancel flag where available plus session poisoning. Do not expose progress callbacks yet; CLI/MCP can report final counts in this plan.

Signing parses the stable field ID, converts it to `viewer_core::FieldRef`, validates the certificate path and collision-free absolute output before starting, and calls `Engine::sign` with current revision. Await `Event::Signed` or `FileError`. Use `verify_signature` on output to populate `VerifyResult` where possible. Never include certificate path contents or password in diagnostics.

Factor only platform-neutral printing primitives into `pdfree-automation/src/print.rs`: private temp-target construction, platform handoff (`ShellExecuteW` on Windows, blocking `lp` submission on Linux), and Linux cleanup. GUI code keeps responsibility for UI messages/timers/weak references but delegates those primitives so behavior remains single-sourced. Because printing a document with unsaved automation edits requires a `print_copy` engine operation, implement `AutomationSession::print` by writing to a controlled temp path through the existing engine print-copy command and then invoking the platform handoff. Preserve the Windows retention and Linux cleanup semantics.

`cancel()` must be idempotent. It marks state cancelled, cancels active detection, signing, and output publication engine-side where possible, and causes every subsequent public method to return `AutoError` code `cancelled`. The engine handle is not dropped: in-flight operations must be allowed to reach their terminal event so their outcome is always reported truthfully.

Cancellation and output publication are coordinated through a publication gate. Every file-output operation (`save`, `save_as`, `rename`, `extract`, `split`) checks the engine cancellation flag immediately before its atomic publish step: if cancellation wins the gate, no output is published (staged temporary files clean themselves up) and the operation errors with a cancellation message; if publication wins, the operation is committed and the terminal event carries the committed output path. Once the first publish begins the operation never aborts mid-publication; for `split` the gate is checked once before the first output move so the pair publishes together or not at all. File-operation waits in the session never preempt on the cancel flag: they always drain the terminal `FileDone`/`FileError` event, so a caller either receives the committed path or a structured cancellation error — never an outcome-unknown error for an outcome that is actually known. Outcome-unknown is produced only when the outcome genuinely cannot be known: a caller timeout, an engine disconnect, or an engine-reported recovery ambiguity (a `FileError` referencing a recovery copy, a rollback failure, or the path where the file remains). All of these keep their recovery-required semantics; a drained cancellation or committed publication must never be reported as outcome-unknown. Cover both gate orders with deterministic tests driven through the injected cancellation flag: cancellation before publication leaves no output, and an uncancelled control publishes normally.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p pdfree-automation`
Expected: PASS. Then run `cargo test -p pdfree` to prove the GUI refactor did not regress.

- [ ] **Step 5: Commit**

```bash
git add Cargo.lock crates/pdfree/Cargo.toml crates/pdfree-automation crates/pdfree/src
git commit -m "feat: automate detection signing and printing safely"
```

---

### Task 7: Core hardening, docs foundation, and full verification

**Files:**
- Create: `AGENTS.md`
- Create: `docs/agent/README.md`
- Modify: `docs/architecture.md`
- Modify: `docs/feature-matrix.md`
- Test: `crates/pdfree-automation/tests/protocol_hygiene.rs`

**Interfaces:**
- Consumes: all public automation APIs from Tasks 4-6.
- Produces: documented build/test/privacy constraints and a stable architecture map that coding agents can consume before CLI/MCP exist.

- [ ] **Step 1: Write the failing hygiene tests**

In `crates/pdfree-automation/tests/protocol_hygiene.rs`:

```rust
#[test]
fn serialized_errors_never_contain_secret_values() {
    // Use sentinel strings "sentinel-open-password" and "sentinel-cert-password" in failing operations.
    // Serialize AutoError/Report/ErrorBody to JSON and assert neither sentinel appears recursively.
}

#[test]
fn timeouts_are_bounded_and_do_not_panic_on_engine_disconnect() {
    // Drop/close test hook or impossible operation should yield timeout/engine_error, not panic/hang.
    // Test uses a 2-second automation timeout and completes in less than 10 seconds.
}

#[test]
fn public_result_json_has_no_internal_zero_based_page_fields() {
    // Serialize representative text/search/link/annotation/form/mutation results.
    // Assert page fields are 1-based and no field named page_index/zero_based_page exists.
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p pdfree-automation --test protocol_hygiene`
Expected: FAIL if leaks/panics/unstable fields exist; otherwise initially missing-test compile failure.

- [ ] **Step 3: Implement hardening and write documentation**

Fix only real failures exposed by the tests. Write `AGENTS.md` with durable guidance only: workspace map, exact Windows/Linux verification commands, native dependency bootstrap commands, fixture/privacy rules, no-network rule, and editing safety rules. Do not encode the temporary dirty-worktree/nested-`PDFree/` hazard as permanent project guidance; handle that in the execution baseline instead. Write `docs/agent/README.md` as a short index stating that CLI/MCP docs arrive in later plans. Update architecture/feature matrix rows as `Implemented, experimental` only for the pieces actually complete in this plan (library-level automation; not CLI/MCP yet).

- [ ] **Step 4: Run full verification**

Run on Windows: `./scripts/check.ps1`
Run on Linux or document unavailable platform: `bash scripts/check-linux.sh`
Expected: format, strict Clippy, and workspace tests pass. Also run `cargo test -p pdfree-automation` explicitly if the script output is ambiguous.

- [ ] **Step 5: Commit**

```bash
git add AGENTS.md docs/architecture.md docs/feature-matrix.md docs/agent/README.md crates/pdfree-automation
git commit -m "docs: document agent automation foundation"
```

## Execution Ledger

- Depends on no other implementation plan.
- Status on this branch: Tasks 1-7 are implemented. Task 7's hygiene tests (`serialized_errors_never_contain_secret_values`, `timeouts_are_bounded_and_do_not_panic`, `public_result_json_has_no_internal_zero_based_page_fields`) live in `tests/protocol_hygiene.rs` alongside the strengthened certificate-password variant, and its documentation deliverables (`AGENTS.md`, `docs/agent/README.md`, architecture/feature-matrix rows for the library-level automation surfaces) are written. Tasks 1-6 include the Task 2 failed-batch atomicity regression test and the Task 3 detection-preview regression test in `crates/pdf-engine/tests`, and the per-task test files `tests/query.rs`, `tests/mutation.rs`, `tests/advanced.rs`, `tests/protocol_hygiene.rs` in `crates/pdfree-automation/tests`. Task 6 landed with the addendum revisions: `detect_forms` carries the OCR language through (`detect_fields_with_mode` takes a `DetectionRequest` parameter object rather than positional arguments), detection results report `cached_pages`, the visual-signature wire op pre-validates typed-text glyph coverage as `invalid_input`, split results carry structured `{path, bytes, pages}` entries, `OpenOptions` separates `open_timeout` from the operation timeout, and printing factors `create_print_target`/`invoke_system_print`/`cleanup_print_target` into shared primitives the GUI delegates to (`PrintCopyTarget` cleans up on `Drop`). After the signing-details work merged on main, `SignatureVerificationResult` additively carries `details` (reason/location/contact/signing-time claims plus certificate subject/issuer/serial/validity/sha256 — never the DER bytes or private material), signing rejects an already-signed field as precise `invalid_input` using the new `FormField::signed`, and `sign` passes empty `SigningDetails` because the v1 wire surface does not expose signer-attached text.
- The CLI plan and MCP plan consume only the interfaces declared in Tasks 1 and 4-6.
- Do not start implementation until the user reviews the design and chooses an execution method.

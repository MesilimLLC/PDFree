# Agent GUI Compatibility Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make the live PDFree GUI inspectable and controllable by local computer-use agents without exposing an unrestricted or always-on control surface.

**Architecture:** Use Slint 1.18.1's localhost MCP UI-introspection server for screenshots/element interaction, add stable Slint source IDs and AccessKit author IDs, and implement a separate opt-in authenticated local-socket JSON-RPC bridge for high-level GUI state and carefully classified actions. Socket I/O stays off the Slint UI thread; validated work is drained on the UI thread through a timer.

**Tech Stack:** Rust 1.97.1, Slint/slint-build 1.18.1 (`accessibility`, `mcp`), AccessKit through Slint winit, `interprocess = "=2.4.11"`, `getrandom = "=0.4.3"`, serde_json.

**Spec:** `docs/superpowers/specs/2026-12-14-agent-compatibility-design.md`

## Global Constraints

- Before Task 1, confirm the implementation branch/worktree baseline explicitly: preserve any pre-existing user work exactly and never delete or clean the untracked nested `PDFree/` directory.
- Keep Slint pinned at `=1.18.1`; do not upgrade Slint in this plan.
- Slint MCP starts only when the user/agent explicitly sets `SLINT_MCP_PORT`; the upstream implementation binds `127.0.0.1` and serves `/mcp`.
- GUI IPC is disabled by default and requires both an explicit mode (`--agent-ipc` or `PDFREE_AGENT_IPC`) and token authentication.
- Never expose raw unrestricted action invocation. Unknown/unclassified actions are rejected.
- Never include password fields, digital-signature certificate passwords, note text, form values, copied text, or page text in `gui.state`.
- Do not run socket parsing or blocking I/O on the Slint UI thread.
- Preserve existing keyboard/screen-reader behavior: visible labels remain human-readable, `accessible-enabled` remains explicit on custom controls, and popup focus restoration is not regressed.
- Run `scripts/check.ps1` on Windows and `bash scripts/check-linux.sh` on Linux before final handoff.

## Review Focus

- `accessible-id` must not replace or degrade human-facing `accessible-label` text; test in Task 2.
- Repeater rows may share source IDs in Slint MCP, so agents must use row index/position/label as well; document in Task 7.
- Failed IPC authentication must close the connection without echoing the token; test in Task 4.
- A socket client disconnecting while work is queued must not block or panic the UI; test in Task 6.
- Actions that launch native dialogs, alter files/settings, print, mutate the document, or resolve unsaved-change prompts must never be available in `control` mode; test in Tasks 3 and 6.
- Safe view actions such as `zoom-in` and `zoom-out` must use a non-mutating UI path; they must not submit an edited form value as a side effect before changing the view.

---

### Task 1: Enable Slint MCP introspection and compiler debug IDs

**Files:**
- Modify: `crates/pdfree/Cargo.toml`
- Modify: `crates/pdfree/src/main.rs` to register `agent_compat_tests`
- Modify: `crates/pdfree/build.rs`
- Modify: `scripts/check.ps1`
- Modify: `scripts/check-linux.sh`
- Create: `docs/agent/gui.md` initial section
- Test: `crates/pdfree/src/agent_compat_tests.rs` (new test module)

**Interfaces:**
- Consumes: Slint 1.18.1 `mcp` feature and `slint_build::CompilerConfiguration::with_debug_info(bool)`.
- Produces: release/debug builds capable of launching the Slint MCP server when `SLINT_MCP_PORT` is set; source-level element IDs available in MCP element metadata.

Important evidence from the pinned dependency: Slint's `mcp` feature starts no server unless `SLINT_MCP_PORT` exists; `run_server` binds `127.0.0.1:<port>` and prints the `/mcp` URL to stderr. The upstream feature is marked a developer/debug feature, so this plan must document the runtime opt-in and local-control risk rather than hiding it.

- [ ] **Step 1: Write the failing static/compile contract tests**

Register `#[cfg(test)] mod agent_compat_tests;` in `crates/pdfree/src/main.rs`, then add the tests in `crates/pdfree/src/agent_compat_tests.rs`:

```rust
#[test]
fn slint_mcp_feature_and_debug_ids_are_configured() {
    let cargo = include_str!("../Cargo.toml");
    assert!(cargo.contains("\"mcp\""), "slint mcp feature must be enabled");
    let build = include_str!("../build.rs");
    assert!(build.contains("with_debug_info(true)"));
}

#[test]
fn gui_agent_docs_explain_slint_mcp_launch_and_localhost_boundary() {
    let doc = std::fs::read_to_string(workspace_root().join("docs/agent/gui.md")).unwrap();
    assert!(doc.contains("SLINT_MCP_PORT"));
    assert!(doc.contains("127.0.0.1"));
    assert!(doc.contains("/mcp"));
    assert!(doc.contains("not the document MCP server"));
}
```

`workspace_root()` can be a tiny test helper based on `CARGO_MANIFEST_DIR` because these tests live in the binary crate.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p pdfree slint_mcp_feature_and_debug_ids_are_configured`
Expected: FAIL because the feature/debug configuration/docs are absent.

- [ ] **Step 3: Implement Slint MCP build configuration and initial docs**

Add `mcp` to the existing pinned `slint` feature list; do not upgrade Slint. In `build.rs`, chain `.with_debug_info(true)` onto the existing `CompilerConfiguration::new().with_style("fluent".into())` call. Keep `compat-1-2` and all existing renderer/backend features unchanged.

Write the first section of `docs/agent/gui.md` explaining:

```powershell
$env:SLINT_MCP_PORT='12777'
./target/release/pdfree.exe ./tests/corpus/office.pdf
# endpoint: http://127.0.0.1:12777/mcp
```

and the Linux equivalent. State that this HTTP/MCP UI introspection server is distinct from `pdfree-cli mcp` document automation, is localhost-only by Slint's implementation, has no PDFree authentication layer, and must only be enabled on a trusted local machine/session.

Add a feature compile check to both check scripts if the normal workspace check does not compile the dependency feature (for example `cargo check -p pdfree --locked` is already enough when `mcp` is unconditional; do not add redundant expensive work unnecessarily).

- [ ] **Step 4: Run tests and compile verification**

Run: `cargo test -p pdfree slint_mcp_feature_and_debug_ids_are_configured`
Run: `cargo check -p pdfree --locked`
Expected: PASS. The compile proves Slint MCP dependencies resolve on the current platform.

- [ ] **Step 5: Commit**

```bash
git add Cargo.lock crates/pdfree/Cargo.toml crates/pdfree/build.rs crates/pdfree/src/main.rs crates/pdfree/src/agent_compat_tests.rs scripts/check.ps1 scripts/check-linux.sh docs/agent/gui.md
git commit -m "feat: enable opt-in Slint UI introspection"
```

---

### Task 2: Stable source IDs and accessibility IDs for primary controls

**Files:**
- Modify: `crates/pdfree/ui/app.slint`
- Modify: `docs/agent/gui.md`
- Test: `crates/pdfree/src/agent_compat_tests.rs`

**Interfaces:**
- Consumes: existing Slint components and accessibility bindings.
- Produces: stable source IDs and `accessible-id` values for primary toolbar, navigation, search, page tools, forms, dialog, and status controls.

Use the exact namespace pattern `pdfree.<surface>.<control>`. Minimum required static controls:

```text
open-btn, save-btn, save-as-btn, print-btn, undo-btn, redo-btn,
thumbnails-btn, bookmarks-btn, form-btn, page-tools-btn, annotations-btn,
find-btn, command-deck-btn, view-mode-btn, zoom-out-btn, zoom-in-btn,
fit-width-btn, more-btn,
password-input, find-input, page-entry-input, page-range-input, move-to-input,
rename-input, note-editor, page-text-editor, deck-input, digital-password-input,
document-viewport, status-text, page-count-text, zoom-status-text
```

Use snake/kebab-case source IDs exactly as above. The accessible IDs use dot namespace, for example `pdfree.toolbar.open`, `pdfree.search.input`, `pdfree.dialog.password`. Where a custom component wraps a native control, put the source ID/accessible ID on the element that exposes the useful accessible role/action; do not put duplicate IDs on parent and child.

- [ ] **Step 1: Write the failing static/accessibility tests**

Extend `agent_compat_tests.rs`:

```rust
#[test]
fn primary_controls_have_stable_source_ids_and_accessible_ids() {
    let ui = include_str!("../ui/app.slint");
    for source_id in [
        "open-btn","save-btn","print-btn","find-input","page-entry-input",
        "page-range-input","rename-input","note-editor","deck-input","document-viewport"
    ] {
        assert!(ui.contains(source_id), "missing source id {source_id}");
    }
    for accessible_id in [
        "pdfree.toolbar.open","pdfree.toolbar.save","pdfree.search.input",
        "pdfree.navigation.page_entry","pdfree.dialog.password","pdfree.document.viewport"
    ] {
        assert!(ui.contains(accessible_id), "missing accessible id {accessible_id}");
    }
}

#[test]
fn accessible_ids_do_not_replace_human_labels() {
    let ui = include_str!("../ui/app.slint");
    // The open control still has a human label independent of its machine id.
    assert!(ui.contains("accessible-label: \"Open PDF\"") || ui.contains("accessible-label: \"Open\""));
    assert!(ui.contains("accessible-id: \"pdfree.toolbar.open\""));
}
```

If exact label text differs after implementation, assert the same control block contains both properties rather than weakening the human-label requirement.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p pdfree primary_controls_have_stable_source_ids`
Expected: FAIL because IDs are not yet present.

- [ ] **Step 3: Add source IDs and accessible IDs throughout `app.slint`**

Annotate the minimum set above plus other static controls that are obvious agent targets. Do not mass-generate repetitive dynamic row IDs that cannot be unique. For repeated rows, preserve data/index/visible label and document that Slint MCP can distinguish element handles even when source IDs repeat.

Remember project accessibility pitfalls: custom Rectangle-based buttons need explicit `accessible-enabled`; checkable controls must set `checkable: true` when exposing checked state; adding IDs must not alter focus callbacks or popup dismissal behavior. Do not change visual layout in this task.

Update `docs/agent/gui.md` with the distinction:

- Slint MCP 1.18.1 exposes source element IDs/type/label/position and interaction handles.
- `accessible-id` is exposed internally as an AccessKit author ID (Slint winit maps `AccessibleStringProperty::Id` to `node.set_author_id`) for OS accessibility clients that preserve it; MCP element JSON in this version does not serialize that field.
- Visible labels remain the fallback for computer-use agents.

- [ ] **Step 4: Run tests and UI regression tests**

Run: `cargo test -p pdfree primary_controls_have_stable_source_ids`
Run: `cargo test -p pdfree`
Expected: PASS; no focus/accessibility regressions in existing tests.

- [ ] **Step 5: Commit**

```bash
git add crates/pdfree/ui/app.slint crates/pdfree/src/agent_compat_tests.rs docs/agent/gui.md
git commit -m "feat: add stable agent control identifiers"
```

---

### Task 3: Explicit GUI action catalog and risk classification

**Files:**
- Create: `crates/pdfree/src/agent_ipc/mod.rs`
- Create: `crates/pdfree/src/agent_ipc/actions.rs`
- Modify: `crates/pdfree/src/main.rs` to include the module
- Test: `crates/pdfree/src/agent_ipc/tests.rs` or `crates/pdfree/src/agent_compat_tests.rs`

**Interfaces:**
- Consumes: the exact root action strings in `crates/pdfree/ui/app.slint` passed as `root.action("...")`.
- Produces:
  - `pub enum ActionRisk { Safe, FullOnly }`
  - `pub struct ActionSpec { pub name: &'static str, pub risk: ActionRisk, pub summary: &'static str }`
  - `pub fn action_catalog() -> &'static [ActionSpec]`
  - `pub fn action_spec(name: &str) -> Option<&'static ActionSpec>`
  - `pub fn action_allowed(name: &str, full: bool) -> bool`

Required `Safe` actions (navigation/view/panel/query/cancel only):

```text
about, annotation-list, bookmarks, cancel-delete-pages, cancel-highlight,
cancel-note, close-annotations, close-page-text, close-page-tools,
command-deck, down, find, first, fit-width, form-cancel-detection,
form-digital-cancel, form-digital-stop,
keyboard-help, last, motion-settings, next, page-text-next,
page-text-previous, page-tools, password-cancel, pending-cancel, previous,
read-page-text, rename-cancel, search-close, search-next, search-previous,
select-all, thumbnails, up, view-continuous, view-facing, view-single,
zoom-in, zoom-out
```

Everything else among the 93 extracted root actions is `FullOnly`, including open/native dialogs, printing, saving/renaming, document/form/annotation mutations, extraction/split/merge/insert, recents/settings mutation, pending save/discard, close-document, destructive confirmations, and workflow entrypoints such as `form-toggle`/`form-detect` that can start significant work. In particular `form-close`, `form-first`, `form-next`, and `form-previous` are **not** safe actions: `crates/pdfree/src/forms.rs` calls `form_commit` for these paths, so they can mutate form values even though their names sound navigational. Safe zoom actions must bypass that form-commit path. `caption-action` values (`drag`, `maximize`, `minimize`, `close`) are not part of this catalog.

`password-cancel` stays in the `Safe` catalog only because cancelling an active password prompt abandons an unlock attempt before any document content loads. The dispatcher must reject it unless the password flow is actually active: invoked at any other time the same GUI path reaches `State::unload`, which resets the editor without a save prompt and would silently discard a dirty document. The rejection must surface as a structured `unavailable`-class error, never as a dispatched action.

- [ ] **Step 1: Write the failing catalog coverage tests**

```rust
#[test]
fn catalog_covers_every_root_action_exactly_once() {
    let ui = include_str!("../../ui/app.slint");
    let mut extracted = std::collections::BTreeSet::new();
    let mut rest = ui;
    // Action names also reach root.action through conditional expressions
    // (for example `root.action(root.fit-page ? "fit-width" : "fit-page")`),
    // so scan every string literal inside the call parentheses rather than
    // only a leading literal.
    while let Some(pos) = rest.find("root.action(") {
        rest = &rest[pos + "root.action(".len()..];
        let close = rest.find(')').unwrap_or(rest.len());
        let mut args = &rest[..close];
        while let Some(start) = args.find('"') {
            args = &args[start + 1..];
            if let Some(end) = args.find('"') {
                extracted.insert(args[..end].to_string());
                args = &args[end + 1..];
            } else {
                break;
            }
        }
        rest = &rest[close..];
    }
    let catalog: std::collections::BTreeSet<_> = action_catalog().iter().map(|a| a.name).collect();
    assert_eq!(catalog.len(), action_catalog().len(), "duplicate catalog entries");
    assert_eq!(catalog, extracted.iter().map(String::as_str).collect());
    assert!(extracted.contains("form-fill") && extracted.contains("fit-page"));
}

#[test]
fn control_mode_allows_only_explicit_safe_actions() {
    assert!(action_allowed("next", false));
    assert!(action_allowed("find", false));
    assert!(!action_allowed("save", false));
    assert!(!action_allowed("print", false));
    assert!(!action_allowed("form-detect", false));
    assert!(!action_allowed("definitely-unknown", false));
    assert!(action_allowed("save", true));
}
```

The extraction code may be simplified but must key on `root.action("` so caption actions are excluded.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p pdfree catalog_covers_every_root_action_exactly_once`
Expected: FAIL because the module/catalog does not exist.

- [ ] **Step 3: Implement the action catalog**

Create a static sorted catalog with a concise summary for every action. Use the exact safe list above. The catalog test is the guardrail: if a future UI action is added, implementation cannot compile green until a human classifies it. Do not infer risk at runtime.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p pdfree catalog_covers`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/pdfree/src/agent_ipc crates/pdfree/src/main.rs
git commit -m "feat: classify GUI actions for agent control"
```

---

### Task 4: IPC protocol, mode parsing, token handling, and request validation

**Files:**
- Create: `crates/pdfree/src/agent_ipc/protocol.rs`
- Create: `crates/pdfree/src/agent_ipc/auth.rs`
- Create: `crates/pdfree/src/agent_ipc/state.rs`
- Modify: `crates/pdfree/Cargo.toml` (add `interprocess = "=2.4.11"` and `getrandom = "=0.4.3"` here, before the first test, so this task compiles)
- Modify: `Cargo.lock` (commit it with the manifest so `--locked` checks pass on a clean checkout)
- Test: `crates/pdfree/src/agent_ipc/tests.rs`

**Interfaces:**
- Consumes: `serde_json`, `interprocess` name utilities, `getrandom`.
- Produces:
  - `pub enum IpcMode { Read, Control, Full }`
  - `pub fn parse_mode(value: &str) -> Result<IpcMode, String>`
  - `pub fn socket_name(user_override: Option<&str>) -> String`
  - `pub fn load_or_create_token(config_dir: &Path, env_value: Option<&str>) -> Result<String, String>`
  - `pub fn token_equals(expected: &str, supplied: &str) -> bool` (constant-time-style byte comparison)
  - `pub struct GuiStateSnapshot` with bounded non-secret fields listed below
  - `pub enum IpcMethod` or handler-level constants for `system.hello`, `gui.capabilities`, `gui.state`, `gui.open`, `gui.navigate`, `gui.search`, `gui.invoke_action`
  - `pub struct ValidatedRequest { pub id: Option<serde_json::Value>, pub mode: IpcMode, pub method: IpcMethod, pub params: serde_json::Value }`
  - `pub enum FrameDecision { Respond(String), RespondAndClose(String), Close, Ignore, Dispatch(ValidatedRequest) }`
  - `pub fn validate_frame(frame: &str, session: &mut IpcSession) -> FrameDecision`
  - `pub fn execute_request(request: ValidatedRequest, control: &mut dyn GuiControl) -> Option<String>`
  - `pub fn handle_frame(frame: &str, session: &mut IpcSession, control: &mut dyn GuiControl) -> Option<String>` as a unit-test convenience that combines validation and immediate execution

The split between `validate_frame` and `execute_request` is required: socket workers can authenticate/authorize and construct responses, but only the UI thread owns `GuiControl`. Transport must use `validate_frame` and queue `Dispatch` requests; it must not call `handle_frame` on the socket worker. Notifications use `id=None`; they may dispatch work but produce no response.

`GuiStateSnapshot` fields: `document_name`, `status`, `ready`, `loading`, `password_required`, `current_page_number`, `page_count`, `zoom_percent`, `reading_mode`, `dirty_document`, `file_busy`, `can_undo`, `can_redo`, `can_copy`, `can_annotate`, `can_assemble`, `can_form`, `can_edit_forms`, `form_mode`, `form_detecting`, `document_signed`, `search_visible`, `search_status`, `sidebar_visible`, `bookmarks_visible`, `page_tools_visible`, `annotation_list_visible`, `note_visible`, `note_placement`, `pending_open`, `pending_close`, `deck_visible`, `more_menu_visible`, `view_menu_visible`, `context_visible`, `page_text_visible`, `signature_visible`, `digital_visible`, `recents_enabled`, `dark_mode`, `reduced_motion`. Do not expose `search_query`: it may contain copied document text. Use `Option` only where the UI cannot know a value; otherwise plain booleans/integers/strings.

`GuiControl` trait:

```rust
pub trait GuiControl {
    fn snapshot(&mut self) -> GuiStateSnapshot;
    fn open(&mut self, path: PathBuf) -> Result<(), String>;
    fn navigate(&mut self, page_1_based: usize) -> Result<(), String>;
    fn search(&mut self, query: String) -> Result<(), String>;
    fn invoke_action(&mut self, action: &str) -> Result<(), String>;
}
```

- [ ] **Step 1: Write the failing protocol/authentication tests**

```rust
#[test]
fn mode_and_socket_name_parsing_are_strict_and_cross_platform_safe() {
    assert_eq!(parse_mode("read").unwrap(), IpcMode::Read);
    assert_eq!(parse_mode("control").unwrap(), IpcMode::Control);
    assert_eq!(parse_mode("full").unwrap(), IpcMode::Full);
    for bad in ["", "on", "READ", "write", "read|control"] { assert!(parse_mode(bad).is_err()); }
    let name = socket_name(None);
    assert!(name.starts_with("pdfree-agent-"));
    assert!(name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')));
}

#[test]
fn hello_requires_correct_token_and_never_echoes_it() {
    let mut session = IpcSession::new(IpcMode::Control, "secret-token");
    let mut control = FakeGuiControl::default();
    let bad = r#"{"jsonrpc":"2.0","id":1,"method":"system.hello","params":{"protocol_version":"1","token":"wrong"}}"#;
    assert!(handle_frame(bad, &mut session, &mut control).is_none(), "failed auth closes instead of normal response");
    let good = r#"{"jsonrpc":"2.0","id":1,"method":"system.hello","params":{"protocol_version":"1","token":"secret-token"}}"#;
    let response = handle_frame(good, &mut session, &mut control).unwrap();
    assert!(response.contains("\"ok\":true"));
    assert!(!response.contains("secret-token"));
}

#[test]
fn read_control_and_full_method_permissions_are_enforced() {
    // Read mode rejects gui.open/navigate/search/invoke_action with JSON-RPC error -32002.
    // Control allows safe action next but rejects save with -32002.
    // Full allows save. Unknown actions are invalid params/-32004 in every mode.
}

#[test]
fn malformed_frames_ids_and_versions_are_standard_json_rpc_errors() {
    // malformed JSON => -32700; missing jsonrpc => -32600; unknown method => -32601;
    // wrong protocol_version in hello => -32602. Notifications produce no response.
}

#[test]
fn state_snapshot_excludes_secret_and_document_content_fields() {
    let json = serde_json::to_value(GuiStateSnapshot::empty_for_test()).unwrap();
    for forbidden in ["password","digital_password","note_text","form_value","page_text_body","selection_text"] {
        assert!(json.get(forbidden).is_none());
    }
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p pdfree mode_and_socket_name_parsing`
Expected: FAIL because protocol/auth modules do not exist.

- [ ] **Step 3: Implement protocol/auth/state modules**

Use newline-delimited JSON-RPC 2.0 with a maximum frame size of 64 KiB. Implement standard errors `-32700`, `-32600`, `-32601`, `-32602` plus PDFree errors `-32001` unauthorized, `-32002` forbidden, `-32003` busy/unavailable, `-32004` action rejected. Authentication failure yields `FrameDecision::Close` (or `RespondAndClose` only if the design intentionally sends a non-secret JSON-RPC error before closing); transport treats either as close. The unit-test convenience `handle_frame` returns `None` for close/no-response cases. After successful hello, return protocol/mode/server information.

Token generation uses 32 bytes from `getrandom` encoded as 64 lowercase hex characters. `load_or_create_token` prefers a non-empty env value, never writes it, and otherwise reads/creates `agent-token` beside the GUI settings file. On Unix create with mode `0600`; Windows relies on the per-user profile ACL. Do not log token/path contents. If an existing token file is malformed/empty, fail rather than overwriting it silently.

`socket_name` defaults to `pdfree-agent-<sanitized user>` where user comes from `USER` then `USERNAME`; sanitize to ASCII alphanumerics plus `-_.`, falling back to `user`. `PDFREE_AGENT_SOCKET` override is handled in the next task's config, while this pure function accepts explicit override input.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p pdfree agent_ipc`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add Cargo.lock crates/pdfree/Cargo.toml crates/pdfree/src/agent_ipc
git commit -m "feat: define authenticated GUI IPC protocol"
```

---

### Task 5: Local socket transport and opt-in startup configuration

**Files:**
- Create: `crates/pdfree/src/agent_ipc/server.rs`
- Create: `crates/pdfree/src/agent_ipc/config.rs`
- Modify: `crates/pdfree/src/main.rs` argument parsing/help
- Test: `crates/pdfree/src/agent_ipc/tests.rs`

**Interfaces:**
- Consumes: `interprocess::local_socket::{ListenerOptions, GenericNamespaced, traits::*}` and protocol modules from Task 4.
- Produces:
  - `pub struct AgentIpcConfig { pub mode: IpcMode, pub socket_name: String, pub token: String }`
  - `pub fn config_from_args_and_env(args_mode: Option<&str>, env_mode: Option<&str>, socket_override: Option<&str>, token_env: Option<&str>) -> Result<Option<AgentIpcConfig>, String>`
  - `pub struct AgentIpcServer`
  - `pub fn start(config: AgentIpcConfig, jobs: std::sync::mpsc::Sender<GuiIpcJob>) -> Result<AgentIpcServer, String>`
  - `pub struct GuiIpcJob { pub request: ValidatedRequest, pub respond: std::sync::mpsc::Sender<String> }`

`ValidatedRequest` is the already authenticated/authorized method call produced by the protocol handler. Transport frames are newline-delimited UTF-8 JSON.

- [ ] **Step 1: Write failing transport/config tests**

```rust
#[test]
fn cli_mode_overrides_env_and_invalid_values_fail_before_window_startup() {
    assert!(config_from_args_and_env(Some("read"), Some("full"), None, Some("token")).unwrap().unwrap().mode == IpcMode::Read);
    assert!(config_from_args_and_env(Some("bad"), None, None, Some("token")).is_err());
    assert!(config_from_args_and_env(None, None, None, Some("token")).unwrap().is_none());
}

#[test]
fn hello_auth_state_and_close_roundtrip_over_local_socket() {
    // Start with PDFREE_TEST-style unique socket name and token "test-token".
    // Connect using interprocess client. Send hello + newline; read one JSON response line.
    // Request gui.state with FakeGuiControl worker drain; response contains ready/current_page_number.
    // Wrong-token connection is closed without token echo.
}

#[test]
fn frame_over_64_kib_and_binary_utf8_errors_close_cleanly() {
    // No panic/hang; worker exits and listener remains available or closes according to documented behavior.
}
```

Use unique socket names containing process id and test name. Clean up only sockets/resources created by the test. On Windows named pipes and Linux namespaced sockets, the test must not assume filesystem paths.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p pdfree hello_auth_state_and_close_roundtrip`
Expected: FAIL because transport does not exist.

- [ ] **Step 3: Implement socket transport and startup parsing**

Both direct dependencies (`interprocess = "=2.4.11"`, `getrandom = "=0.4.3"`) were already added to `crates/pdfree/Cargo.toml` in Task 4; do not add them again.

Use `ListenerOptions::new().name(name.to_ns_name::<GenericNamespaced>()?).create_sync()`. On Unix filesystem sockets request mode `0o600` when supported through `ListenerOptionsExt`; ignore only documented unsupported-mode cases, never permission-denied cases. Accept connections on a worker thread. Limit frame length and use threads or nonblocking pipes consistent with sync `interprocess` streams. For each newline frame call `validate_frame` on that connection's `IpcSession`: write `Respond` payloads directly, close on `Close`/`RespondAndClose`, ignore notifications/errors as specified, and send only `Dispatch(ValidatedRequest)` values to the shared UI job sender paired with that connection's response channel. Never call the UI-control convenience handler from the socket worker. Responses are one JSON object per line.

Extend GUI CLI parsing:

```text
--agent-ipc            means control mode
--agent-ipc=read
--agent-ipc=control
--agent-ipc=full
PDFREE_AGENT_IPC=read|control|full
PDFREE_AGENT_SOCKET=custom-name
PDFREE_AGENT_TOKEN=<token>
```

CLI arg wins over env. Invalid mode exits before window creation with a clear error. If socket/token startup fails after valid opt-in, print a concise non-secret error to stderr and continue the GUI without IPC; never fall back to unauthenticated mode.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p pdfree agent_ipc`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add Cargo.lock crates/pdfree/Cargo.toml crates/pdfree/src/agent_ipc crates/pdfree/src/main.rs
git commit -m "feat: add opt-in local GUI control socket"
```

---

### Task 6: UI-thread execution bridge and live state snapshots

**Files:**
- Create: `crates/pdfree/src/agent_ipc/ui_bridge.rs`
- Modify: `crates/pdfree/src/main.rs`
- Modify: `crates/pdfree/src/app.rs` only if small visibility changes are needed
- Test: `crates/pdfree/src/agent_ipc/tests.rs`
- Test: `crates/pdfree/src/reader_tests.rs` or new UI test module

**Interfaces:**
- Consumes: `State::request_open` (preserves the existing unsaved-changes guard), `State::navigate`, `State::search`, generated `ui.invoke_action`, and AppWindow properties.
- Produces:
  - `pub struct UiGuiControl` implementing `GuiControl`
  - `pub fn drain_ipc_jobs(ui: &AppWindow, state: &Rc<RefCell<State>>, receiver: &std::sync::mpsc::Receiver<GuiIpcJob>)`
  - `pub fn start_ipc_timer(ui: &AppWindow, state: Rc<RefCell<State>>, receiver: std::sync::mpsc::Receiver<GuiIpcJob>)`

- [ ] **Step 1: Write failing UI bridge tests**

Using the existing `TestPlatform`/`MinimalSoftwareWindow` pattern in `reader_tests.rs`:

```rust
#[test]
fn ipc_state_snapshot_reflects_live_ui_without_secret_fields() {
    // Open interactive-merge.pdf in software test platform.
    // Call UiGuiControl::snapshot. Assert ready=true, page_count correct,
    // current_page_number is 1-based, and serialized JSON has no password/note_text/form_value/page_text_body.
}

#[test]
fn ipc_navigate_and_search_use_existing_state_methods() {
    // Open navigation.pdf. navigate(2) results in current_page_number == 2.
    // search("PDFree") populates visible search state through the same path as Ctrl+F/search input.
}

#[test]
fn ipc_safe_and_full_actions_follow_catalog_on_ui_thread() {
    // In control mode, queued next/find jobs execute and save is rejected before reaching UI.
    // In full mode, a harmless full-classified action can execute in test; do not invoke print/save in unit tests.
    // Unknown action does not reach State::action.
}

#[test]
fn disconnected_client_does_not_block_ui_timer_drain() {
    // Drop response receiver before draining. drain_ipc_jobs returns without panic and later jobs can still execute.
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p pdfree ipc_state_snapshot_reflects_live_ui`
Expected: FAIL because bridge does not exist.

- [ ] **Step 3: Implement the UI-thread bridge**

Implement `UiGuiControl` as a thin adapter. `navigate` accepts 1-based page, validates against `page_count`, and subtracts one before `State::navigate`. `search` calls `State::search(ui, query)` directly. `invoke_action` calls generated `ui.invoke_action(action.into())` so main's existing special handling for native dialogs remains intact. Full mode does not bypass those user-facing safeguards. `drain_ipc_jobs` constructs the adapter and calls protocol `execute_request` for each `ValidatedRequest`; it must not redo authentication/authorization, though it may defensively re-check the action catalog for the connection mode carried in the job.

In `main.rs`, create the std::sync channel when IPC config exists, start the server before/after window creation as appropriate, and install a Slint timer draining every 25–50 ms. The drain loop must use `try_recv`, cap work per tick (for example 32 jobs) to avoid starving rendering, and not panic if a response receiver is disconnected. Shutdown/drop ordering must stop accepting before the UI closes; no response is required during process shutdown.

- [ ] **Step 4: Run tests and GUI regression suite**

Run: `cargo test -p pdfree ipc_`
Run: `cargo test -p pdfree`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/pdfree/src/agent_ipc crates/pdfree/src/main.rs crates/pdfree/src/app.rs crates/pdfree/src/reader_tests.rs
# If the UI bridge tests live in a new module file instead of reader_tests.rs,
# register the module in main.rs and stage that file here as well.
git commit -m "feat: bridge authenticated agent requests into the GUI"
```

---

### Task 7: GUI agent documentation, examples, and packaging integration

**Files:**
- Modify: `docs/agent/gui.md`
- Modify: `assets/agent/pdfree/SKILL.md` if created by CLI plan; otherwise create the GUI section in `docs/agent/gui.md` only
- Modify: `README.md`
- Modify: `docs/feature-matrix.md`
- Modify: `scripts/package.ps1`/`scripts/package-linux.sh` only if agent docs packaging is not already handled by CLI plan
- Test: `crates/pdfree/src/agent_compat_tests.rs`

**Interfaces:**
- Consumes: Slint MCP behavior from Task 1, identifiers from Task 2, catalog/IPC from Tasks 3-6.
- Produces: accurate operational instructions for computer-use agents.

- [ ] **Step 1: Write failing documentation contract tests**

```rust
#[test]
fn gui_agent_docs_cover_ipc_security_methods_and_action_classes() {
    let doc = std::fs::read_to_string(workspace_root().join("docs/agent/gui.md")).unwrap();
    for phrase in [
        "--agent-ipc=read", "--agent-ipc=control", "--agent-ipc=full",
        "PDFREE_AGENT_TOKEN", "system.hello", "gui.capabilities", "gui.state",
        "gui.open", "gui.navigate", "gui.search", "gui.invoke_action",
        "full_only", "Slint MCP", "accessible-id"
    ] { assert!(doc.contains(phrase), "missing {phrase}"); }
}

#[test]
fn docs_do_not_promise_cross_platform_accessible_id_uia_exposure() {
    let doc = std::fs::read_to_string(workspace_root().join("docs/agent/gui.md")).unwrap();
    assert!(doc.contains("AccessKit author ID"));
    assert!(doc.to_ascii_lowercase().contains("depends on the platform"));
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p pdfree gui_agent_docs_cover`
Expected: FAIL until docs are complete.

- [ ] **Step 3: Write complete GUI agent documentation**

Document:

1. Slint MCP launch and basic workflow (`list_windows`, element tree, screenshots, click/type), including localhost and no-auth caveats.
2. Source IDs vs `accessible-id` vs visible labels; repeater row caveat.
3. IPC enablement, token location, socket naming, JSON-RPC framing/examples, exact methods, mode matrix, error codes.
4. Exact safe/full-only action policy and examples of rejected actions.
5. Privacy boundaries: state excludes secrets/content, but screenshots/Slint MCP can visually expose whatever the user displays; enable only in trusted local sessions.
6. Troubleshooting: port already in use, IPC disabled, token file missing/malformed, native dialogs blocking automation, asynchronous open/print flows.

Update README and feature matrix rows for GUI agent compatibility as `Implemented, experimental` only after tests pass. Ensure packaging includes `docs/agent` through the CLI plan; if this plan lands first, add equivalent packaging here and reconcile duplicates.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p pdfree gui_agent_docs`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add Cargo.lock docs/agent/gui.md README.md docs/feature-matrix.md scripts/package.ps1 scripts/package-linux.sh crates/pdfree/src/agent_compat_tests.rs crates/pdfree/src/main.rs
# assets/agent/pdfree/SKILL.md is created by the CLI plan; stage it only when it exists.
if [ -f assets/agent/pdfree/SKILL.md ]; then git add assets/agent/pdfree/SKILL.md; fi
git commit -m "docs: document live GUI agent interfaces"
```

---

### Task 8: Cross-platform hardening, manual validation script, and final verification

**Files:**
- Create: `scripts/validate-agent-gui.ps1`
- Create: `scripts/validate-agent-gui.sh`
- Modify: `docs/manual-validation.md`
- Test: `crates/pdfree/src/agent_compat_tests.rs`

**Interfaces:**
- Consumes: built GUI binary and docs.
- Produces: repeatable manual/semi-automated validation instructions; no real printing/signing/destructive action.

- [ ] **Step 1: Write failing validation contract tests**

```rust
#[test]
fn validation_scripts_cover_slint_mcp_and_ipc_without_destructive_actions() {
    let ps = std::fs::read_to_string(workspace_root().join("scripts/validate-agent-gui.ps1")).unwrap();
    let sh = std::fs::read_to_string(workspace_root().join("scripts/validate-agent-gui.sh")).unwrap();
    for text in [ps, sh] {
        assert!(text.contains("SLINT_MCP_PORT"));
        assert!(text.contains("--agent-ipc=read"));
        assert!(!text.contains("gui.invoke_action"), "validation must not invoke actions; use read-only state plus gui.navigate checks only");
        assert!(!text.contains("\"print\""), "validation must not submit print jobs");
    }
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p pdfree validation_scripts_cover`
Expected: FAIL because scripts do not exist.

- [ ] **Step 3: Implement validation scripts and manual notes**

The scripts should build or locate the GUI, launch it with a public corpus file, set a temporary token/socket, verify that the IPC socket accepts hello/state using a small inline Python/PowerShell client where available, and print exact next steps for a human to connect an MCP client to Slint MCP. They must not invoke save/print/delete/sign actions. On platforms where a simple socket client is impractical, the script may validate startup/config and leave interaction as a documented manual step; do not fake success.

Update `docs/manual-validation.md` with a short checklist: Slint MCP element tree contains source IDs, OS accessibility inspector exposes human labels, IPC `read` rejects navigation/action, `control` navigates page 2, IPC disconnect leaves UI responsive.

- [ ] **Step 4: Run full verification**

Run: `cargo test -p pdfree`
Run: `./scripts/check.ps1`
Run on Linux when available: `bash scripts/check-linux.sh`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add scripts/validate-agent-gui.ps1 scripts/validate-agent-gui.sh docs/manual-validation.md crates/pdfree/src/agent_compat_tests.rs
git commit -m "test: add GUI agent validation workflow"
```

## Execution Ledger

- Independent of the document CLI/MCP plans, though final docs should cross-link them.
- Slint MCP is UI introspection/control; it must not be described as a substitute for transactional document automation.
- Do not start implementation until the user reviews the design and chooses an execution method.
- Per the user's standing instruction, test suites are not run locally between tasks; each task is compiled, linted and pushed, and the PR's CI runs the tests.
- Task 1: `mcp` is unconditional, so the ordinary workspace check already compiles it and neither check script changed. `build.rs` now emits element IDs in every profile, which made `SLINT_EMIT_DEBUG_INFO` meaningless; it was removed from the build script and CI. The feature adds 26 locked packages (protobuf code generation plus `httparse` and `async-net`); no existing package changed version.
- Task 2: existing element names were renamed to the plan's names, so nothing has two IDs. `page-count-text` is the page button in the status bar, because that is the control showing the count. The document viewport gained a group role and the label "Document area", since an ID needs an accessible element to sit on. The three `Workbench*` text controls take an `input-id` and put it on the native editor inside; a test requires every use to set one.
- Task 3: the module root is `agent_ipc.rs`, not `agent_ipc/mod.rs`. `motion-settings` is `full_only` because it changes a saved setting.
- Tasks 4-5: `requested_mode` and `prepare` replace the single `config_from_args_and_env`, so no token is read or created unless a mode was asked for. A queued request carries a claim, so one reported as not run cannot run later. Named pipes have no I/O timeouts, so the Windows reader looks before it reads (`PeekNamedPipe`); connections are capped at eight.
- Task 6: in `control` mode, requests that would apply an unfinished field edit are refused, zoom bypasses the action handler for the same reason, and `password-cancel` is refused unless a password is being asked for. The bridge tests live in `agent_ipc/tests.rs`.
- Task 7: the CLI branch owns `docs/agent/README.md` and Linux packaging of `docs/agent`, so neither is touched here; `package.ps1` already copies `docs`.
- Merge with `main`: `main` reworded several controls; its wording was kept and the identifiers re-applied. `navigate` and `search` are also refused in `control` mode while a field edit is unapplied, because leaving the editor applies it.
- Found, not fixed here: the Windows debug build overflows its stack at startup, on `main` as well as on this branch.
- Review: `thumbnails` and `bookmarks` are `full_only`. The Task 3 list calls them safe, but they change saved settings, which the global constraint keeps out of `control` mode.

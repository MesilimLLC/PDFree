# Guidance for coding agents

Durable project rules for any agent editing this repository. Read this before
making changes; it is intentionally short and stable.

## Workspace map

| Crate | Role |
|---|---|
| `crates/viewer-core` | Pure-Rust geometry, cache, and text types. No native or UI dependencies. |
| `crates/pdf-engine` | Owns every native (MuPDF) handle. A coordinator thread serializes document access; workers rasterize immutable display lists. |
| `crates/pdfree` | Slint GUI application. Owns models, dialogs, traces, and display state. |
| `crates/pdfree-protocol` | Versioned agent-facing wire contracts: DTOs, stable error codes, validation that needs no open document, JSON Schema generation. Data only — no engine access. |
| `crates/pdfree-automation` | Blocking transactional automation facade over pdf-engine. Sessions, queries, mutations, detection, signing, printing. Shared print primitives also serve the GUI. |
| `crates/pdfree-cli` | `pdfree-cli`, the machine-first JSON command line over pdfree-automation. Prints exactly one JSON report per command. `pdfree-cli mcp` is the stdio MCP server; there stdout carries only protocol messages. |

Dependency direction is one-way: `viewer-core` ← `pdf-engine` ←
`pdfree-automation` ← `pdfree` / `pdfree-cli`. `pdfree` also uses `pdf-engine`
directly. `pdfree-protocol` depends only on `viewer-core`. Never
introduce a reverse or lateral dependency (for example engine → protocol).

## Verification

Windows (PowerShell, from the repository root):

```powershell
./scripts/check.ps1
```

Linux:

```bash
bash scripts/check-linux.sh
```

macOS:

```bash
bash scripts/check-macos.sh
```

These run `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`,
and `cargo test --workspace --locked`. All three must pass before committing.
Do not use `--lib` or `-p` filters when verifying a final state; that silently
drops integration suites. The full Windows run takes tens of minutes because
the Slint GUI test harness compiles and links — plan for it.

## Native dependency bootstrap

Windows, once per machine:

```powershell
./scripts/bootstrap.ps1               # workspace-local libclang 18.1.1 + CMake 3.31.6
./scripts/bootstrap-forms-tools.ps1   # pinned Tesseract OCR + English/Spanish models, checksum-verified
```

Visual Studio C++ Build Tools with the **v145** toolset, a Windows SDK, and 7-Zip
are required. When building outside the scripts, the environment must provide:

- `LIBCLANG_PATH` → `.tools/python/clang/native`
- `MUPDF_MSVC_PLATFORM_TOOLSET=v145` (mupdf-sys incorrectly defaults to v142)
- `BINDGEN_EXTRA_CLANG_ARGS=-include "<repo>/scripts/msvc-bindgen.h"` (MSVC's C
  headers omit `max_align_t`; the header supplies it for binding generation only)
- `PDFREE_OCR_DIR` → `.tools/forms/ocr` so tests find the pinned OCR worker
- `CARGO_BUILD_JOBS=1` on memory-constrained machines

Linux builds need the system packages installed by the Linux jobs in
`.github/workflows/ci.yml` (OpenSSL, font/X11/Wayland, MuPDF build chain,
Tesseract with English and Spanish data, CUPS client) plus
`BINDGEN_EXTRA_CLANG_ARGS='-include stddef.h'`.

macOS builds need Xcode command-line tools and CMake, plus
`BINDGEN_EXTRA_CLANG_ARGS='-include stddef.h'`. Certificate signing uses a
vendored OpenSSL.

Never edit dependency sources, vendored trees, or system toolchains. Pinned
versions live in `Cargo.lock` and `assets/forms-tools.lock.json`; update them
only deliberately, never transitively.

## Fixture and privacy rules

- Test PDFs live in `tests/corpus/`. PDFree originals come from
  `scripts/generate-corpus.py`, `reader-corpus.py`, `navigation-corpus.py`,
  `merge-corpus.py`, and `complete-corpus.py` (`encrypted.pdf`).
  `tracemonkey.pdf`, `w3c-dummy.pdf`, and `operating-agreement*.pdf` are
  third-party compatibility fixtures that keep their upstream copyright; do not
  regenerate or replace them. Every file has a sha256, provenance, and license
  entry in `tests/corpus/manifest.json`; new fixtures must add one.
- Never commit real personal or confidential documents, certificates, or keys.
  Signing tests use synthetic PKCS#12 fixtures generated in-test with sentinel
  passwords.
- Passwords, certificate passphrases, and document text must never appear in
  errors, traces, logs, or serialized reports. Use sentinel strings
  (`sentinel-open-password`, `sentinel-cert-password`) in failure-path tests and
  assert recursive absence; `crates/pdfree-automation/tests/protocol_hygiene.rs`
  enforces this for the wire surface.

## No-network rule

The application, engine, and automation library have no network services,
telemetry, JavaScript execution, or cloud runtime requirements. Form detection
OCR is offline Tesseract. Do not add runtime network dependencies, download
caches, update checkers, or remote endpoints. Network use is limited to
build-time toolchain/dependency bootstrap, and even that is pinned and
checksum-verified wherever the scripts control it.

The one exception is local and opt-in: the GUI's agent control socket
(`--agent-ipc`) and Slint's MCP debug server (`SLINT_MCP_PORT`, loopback only)
listen only when the person turns them on.

## Editing safety rules

- **Page numbering**: automation and protocol surfaces are 1-based; pdf-engine
  is 0-based. Convert only at the automation boundary, never inside the engine.
- **Locking**: never hold the automation session state mutex across a blocking
  engine event-loop wait. Capture needed state, drop the guard, then block;
  re-acquire only to apply results.
- **Cancellation**: the engine clears cancellation flags when it accepts a
  command, so re-assert cancellation after dispatch or a cancel landing in that
  window is silently lost. `cancel()` must stay lock-free so it works mid-flight.
- **Error classification**: match exact error strings, never substrings —
  legitimate non-cancellation messages (for example the OCR page-limit error)
  contain the word "cancelled". The fixed error-code inventory lives in
  `crates/pdfree-protocol/src/lib.rs`.
- **Output publication**: `save` rewrites the open document in place and
  `rename` moves it, refusing a name that another file already has. Every other
  output must be a new path: check it with `validate_new_output` before
  dispatch. Split/extract stage all outputs before publishing any.
- **Printing**: Windows print copies are retained for the asynchronous spooler;
  Linux uses a private temporary copy removed only after CUPS resolution. Both
  paths share `pdfree_automation::{create_print_target, invoke_system_print,
  cleanup_print_target}` — do not fork platform print logic back into the GUI.
- **Signatures**: certificate signing always uses the dedicated incremental
  path; a full-rewrite save invalidates coverage by construction. Encrypt first,
  then sign — re-saving a signed document with encryption rewrites bytes and
  invalidates the signature.
- Do not weaken test assertions to make them pass, do not commit commented-out
  tests, and do not gate tests on wall-clock timing where a deterministic
  control (injected flags, nanosecond deadlines) exists.

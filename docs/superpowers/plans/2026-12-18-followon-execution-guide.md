# Follow-on execution guide: agent CLI, MCP server, GUI compatibility

> **For the implementing agent:** This document wraps the three approved implementation
> plans with the starting-state reconciliation, environment knowledge, and hardening
> discipline they do not contain. It is not a replacement for the plans — their task
> checklists are authoritative. Read this entire document before writing any code.

## 0. Required reading, in order

1. `docs/superpowers/specs/2026-12-14-agent-compatibility-design.md` — the shared spec.
   **The addendum at the bottom (2026-12-17) supersedes both the spec body and the plan
   texts wherever they disagree.** Several plan tasks were written against pre-addendum
   assumptions; the addendum revisions are mandatory, not optional.
2. `AGENTS.md` (repo root) — binding repository rules: dependency direction, verification
   commands, native bootstrap, fixture/privacy rules, editing safety invariants. Treat
   violations as build failures.
3. The plan file for the phase you are executing (see phases below).
4. `docs/superpowers/plans/2026-12-14-agent-automation-core.md` — skim only its execution
   ledger, which records the additive deviations already shipped (`open_timeout`,
   `cached_pages`, structured split files, verification details). You consume these
   interfaces; do not re-litigate them.

The "baseline prerequisite" sections in the plan files (uncommitted work, nested
`PDFree/` directory) described the original author's machine on 2026-12-14. They are
historical. Verify the actual tree state you start from instead.

## 1. Verify the starting state

Assumed state when you begin: PR #34 (automation core) is merged — main contains
`pdfree-protocol`, `pdfree-automation`, `AGENTS.md`, and `docs/agent/README.md`.
PR #35 (race-free print tests) is assumed merged per the commissioning instructions.

Verify, don't assume:

```bash
git fetch origin
git log origin/main --oneline -10
gh pr list --state merged --limit 10
```

Confirm specifically:

- `crates/pdfree-automation/` exists on main and `cargo metadata` resolves the workspace.
- Whether PR #35 actually merged, was closed unmerged, or is still open. Its diff
  rewrites the `cups_tests` module that automation-core **moved** from
  `crates/pdfree/src/editing.rs` into `crates/pdfree-automation/src/print.rs` — a
  modify/delete overlap that may have forced manual resolution at merge time. Whatever
  form main is in, Phase 0 below establishes the required end state.

## 2. Phase 0 — reconcile the print-test race fix (do this first, as its own PR)

The cups tests in `crates/pdfree-automation/src/print.rs` (search for `fake_lp`) still
use the pre-PR-#35 pattern: they write temporary shell scripts, mark them executable,
and execute them — an execve race under parallel test execution that PR #35 was written
to eliminate. PR #35's approach: replace temp executables with immutable system binaries
(`stat` for the success-path double-check, `false` for the failure path).

Required end state, regardless of how main got there:

- No test in the workspace creates a temporary executable and races it with execve.
- stderr capture coverage is preserved. Note the trap: `false` exits nonzero but writes
  **nothing** to stderr, so it cannot exercise the capture-file content path. Cover that
  path differently — for example a unit-level test of the capture-file read logic that
  does not involve print submission at all, or a system binary invocation that
  deterministically writes to stderr and exits nonzero (validate it behaves identically
  on Ubuntu 24.04 and Debian 13 before relying on it).
- `crates/pdfree/src/editing.rs` does not re-acquire a `cups_tests` module; the tests
  live in the automation crate now.

Keep this PR small and separate — it is reconciliation, not feature work. If PR #35 is
still open when you finish, note in its thread that the port supersedes it.

## 3. Environment bootstrap

Everything in this section is expanded in `AGENTS.md`; the critical path is:

**Windows:**

```
$env:MUPDF_MSVC_PLATFORM_TOOLSET = "v145"
$env:BINDGEN_EXTRA_CLANG_ARGS = "-include scripts/msvc-bindgen.h"   # forward slashes in paths if absolute
$env:LIBCLANG_PATH = "<repo>/.tools/python/clang/native"
$env:PDFREE_OCR_DIR = "<repo>/.tools/forms/ocr"
```

Run `scripts/bootstrap-forms-tools.ps1` first if `.tools/` is absent — OCR artifacts are
checksum-pinned. A full cold build of the mupdf native crate takes **30–45 minutes**.
Start a warm-up build (`cargo check -p pdfree-automation`) in the background before you
write your first line of code.

**Linux (WSL or native):** `-include stddef.h` instead of the MSVC shim; see AGENTS.md.
System tesseract works; only `eng` may be present — the `spa` detection tests are
environmental failures locally if `spa.traineddata` is missing (CI installs it). Do not
chase them; do wire them correctly.

**Verification gates (memorize):**

- Windows: `./scripts/check.ps1`
- Linux: `bash scripts/check-linux.sh`
- **Never** verify with `--lib` or `-p` filtered test invocations — they silently drop
  integration suites. This trap has already cost one bad verification in this repo's
  history.

## 4. Branch and worktree layout

- Branch `feature/agent-cli` directly off `origin/main` — PR #34 is merged, no stacking
  is needed. Use a dedicated worktree so the main checkout stays undisturbed.
- Execute the phases **sequentially**: CLI → MCP → GUI compatibility. Each gets its own
  branch and PR. The MCP branch forks from the CLI branch tip (it extends the same
  crate); rebase onto main once the CLI PR merges. GUI compatibility forks from main and
  is fully independent — but do not start it until MCP is at least in review, because
  machine compile resources are the bottleneck (see §9).
- One commit per plan task, matching the plan's checkbox structure. Update the plan
  file's **Execution Ledger** section in the same commit whenever reality deviates from
  plan text — that ledger convention is established in this repo and reviewers expect it.

## 5. Execution protocol for every task

Each plan task is written as literal TDD: write failing tests → verify they fail →
implement → verify they pass → commit. Follow it literally — the tests encode the
spec's invariants, and skipping the verify-failure step is how vacuous tests slip in.

Before **every** commit, run the hardening checklist in §10. Before opening each PR,
run the full gate on both platforms (§11) and self-review the complete diff one final
time.

## 6. Phase 1 — CLI (`docs/superpowers/plans/2026-12-14-agent-cli.md`)

Task order 1→6 as written. Task 1 (envelope/exit-code machinery) is the keystone:
everything later is application of it.

Apply these addendum revisions that postdate the plan text:

- `detect-forms` gains `--language <code>`, default `eng`, validated against the packaged
  model set (`eng`, `spa`); unknown code is an exit-2 input error before any document
  work. Reports include the language used.
- New document-less command `clear-cache`: spawns the engine with the standard on-disk
  cache directory, clears it through `clear_detection_cache`, reports
  `{ files, bytes, error }` from `DetectionCacheCleared`. Justification is privacy
  maintenance; document it as such.
- Reports surface `cached_pages` from `DetectionDone` where relevant.
- `verify` output incorporates the merged certificate detail model — it already exists
  in automation-core's report types; serialize it, don't invent a parallel shape.
- `add_highlight` on the wire already carries creation-time `rgb`/`opacity` (shipped in
  automation-core) — document and pass through, never emit add-then-recolor pairs.
- Typed visual signatures are font-bound (Latin scripts only): the engine error "The
  signature font does not contain this character…" must surface as a structured
  `invalid_input`-family error, and the docs must state the coverage constraint.
  `place_visual_signature` takes images as `image_path` file paths, not bytes.

Load-bearing traps (the plan's review-focus items — test all of them):

- Malformed ops JSON → exit 2 with one JSON envelope, never a panic/backtrace.
- Missing password env var fails **before** opening the document and must not reveal
  whether the document exists beyond normal path validation.
- `--password-env NAME` only — never a `--password` value flag. Command lines are
  visible in process lists; this invariant is one-way-door.
- Relative output paths resolve against the invocation working directory, not the PDF's
  directory.
- `--in-place` and `--output` are mutually exclusive; rejected operations leave existing
  output targets byte-for-byte unchanged.
- stdout for operational commands is exactly one JSON object plus `\n`. `schema`,
  `guide`, `--help` are the only exceptions. No logging library may touch stdout.
- clap is pinned `=4.5.61` — do not use 4.6.x.

Leave the clearly marked insertion point for the `mcp` subcommand exactly as the plan
specifies; Phase 2 depends on it.

## 7. Phase 2 — MCP (`docs/superpowers/plans/2026-12-14-agent-mcp.md`)

Prerequisite: Phase 1 merged or at least review-complete, since the server is the `mcp`
variant of `pdfree-cli`. Task order 1→6 as written.

Addendum revisions:

- `pdfree_clear_cache` is a mutation-class tool: registered in default mutation mode,
  omitted under `--read-only`, annotated non-read-only but not destructive.
- `pdfree_detect_forms` gains the optional `language` argument, same validation as CLI.
- Detection cancellation maps to `cancel_detection` rather than only session teardown.

Load-bearing traps:

- **Omission, not failure**: `pdfree_save`/`pdfree_rename`/`pdfree_sign`/`pdfree_print`
  must be absent from `tools/list` unless their exact policy flag is passed. A tool a
  model can see is a tool it will eventually call. Test absence, not just call failure.
- stdout is exclusively MCP framing — the test harness asserts every non-empty stdout
  line parses as a JSON-RPC object. No banner, ever.
- `spawn_blocking` for all PDF work; the concurrency test (slow operation concurrent
  with fast ones) is the most important test in this plan. A thousand-page document must
  not stall the tokio runtime.
- `--max-docs` bounded: 0 and 17 fail startup with exit-2 JSON; default 4, maximum 16.
- All filesystem output paths validated absolute — the server cannot know the client's
  working directory.
- Error mapping: `-32000` with the protocol `ErrorBody` in `data` for operation failures;
  `-32602` for input validation. Secrets never appear in error data — test this
  explicitly with a wrong-password attempt that reaches the crypto path.
- Clients without the tasks-extension capability get ordinary synchronous behavior.
- `rmcp` is pinned `=3.12.1` on purpose (supply-chain age policy). Verify the pin
  resolves before building the design on it; do not float versions. Validate the plan's
  macro usage against the pinned version's actual API — plan examples are written
  against idealized APIs and the pin means you adapt to reality, not vice versa.

## 8. Phase 3 — GUI compatibility (`docs/superpowers/plans/2026-12-14-agent-gui-compatibility.md`)

Independent of Phases 1–2. Task order 1→8 as written. The security center of gravity is
Task 3, the action catalog — give it the largest share of care in the whole phase.

Addendum corrections:

- The action count cited in the plan (93) was never accurate — the catalog is
  test-generated from live `ui/app.slint` source, which is self-correcting by design.
  Do not hardcode a count anywhere.
- `motion-settings` mutates settings → `full_only`. `form-first` exists and is
  `full_only` (it commits form values; see below).

Semantic traps that require cross-file knowledge — reviewers and tests both miss these
unless you write the negative cases deliberately:

- `form-close`, `form-first`, `form-next`, `form-previous` sound navigational but call
  `form_commit` — they can mutate form values. They are `full_only`.
- `password-cancel` is `safe` **only** while a password prompt is actually active;
  otherwise the same GUI path reaches `State::unload` and silently discards a dirty
  document. The dispatcher must reject it at other times with a structured
  `unavailable`-class error. Write the negative test.
- `zoom-in`/`zoom-out` must use a non-mutating path that bypasses form-commit.
- Failed IPC authentication closes the connection without echoing the token. Test that
  the token bytes appear nowhere in the response or logs.
- `gui.state` never includes password fields, certificate passwords, note text, form
  values, copied text, or page text — enough to navigate, never enough to exfiltrate.
- `accessible-id` must not replace or degrade human-facing `accessible-label` text.
- Repeater rows share source IDs in Slint MCP — document that agents must disambiguate
  by row index/position/label.
- Socket I/O never on the Slint UI thread; a client disconnecting with work queued must
  not block or panic the UI.
- Slint stays pinned `=1.18.1`. Slint MCP starts only when `SLINT_MCP_PORT` is set;
  it is a no-authentication debug feature — the docs must say so plainly.

## 9. Machine and compile-time realities

- mupdf native builds dominate compile time. Keep one warm checkout; avoid parallel
  cargo invocations in multiple worktrees on the same machine — the link step is
  memory-heavy.
- The D: drive is a thin-provisioned pool that hit transient pressure events during
  automation-core work. If cargo or git fails with transient I/O errors, check pool
  free space first, and clean stale target dirs before assuming corruption.
- `ordinary_next_field` in the GUI reader tests is a **pre-existing intermittent CI
  flake on main** — confirmed independent of any automation work. If it fails once in
  CI, re-run the job before investigating. Do not "fix" it as a side quest.

## 10. Hardening checklist — run before every commit

These defect classes were all found by reviewers during automation-core and cost three
review rounds. They are now encoded in AGENTS.md; check them mechanically:

1. No state mutex guard is held across a blocking engine wait/event loop.
2. Cancellation is re-asserted after dispatch — the engine clears cancel flags when
   accepting commands, so a cancel landing in that window is silently lost without the
   re-assertion.
3. Error classification uses exact matches on classified error kinds — never substring
   matching on message text (the OCR page-limit error contains the word "cancelled").
4. Secrets: no password or certificate-passphrase value appears in any error, log,
   test output, JSON envelope, or MCP frame. Negative tests use sentinel values and
   assert recursive absence.
5. stdout purity: CLI emits exactly one envelope; MCP emits only JSON-RPC frames.
6. Tests are deterministic — injected cancellation flags and nanosecond deadlines, never
   sleeps-and-hopes. If a test needs "enough time", it is wrong.
7. Validation happens upfront, before any document mutation begins (both timeout budgets,
   input paths, policy flags).
8. New output files never overwrite; publication is no-overwrite and atomic through the
   engine's existing gates — never bypassed or duplicated.
9. No new dependency without checking its age (7+ days published) and license; exact
   pins as the plans specify; `Cargo.lock` remains authoritative.
10. No test creates and executes temporary executables (the execve race — Phase 0).

## 11. Verification pipeline

Per task: the plan's own targeted `cargo test` invocations.

Before every push that will open or update a PR:

1. Windows: `./scripts/check.ps1` — must be fully green, all suites, zero failures.
2. Linux in parallel: `bash scripts/check-linux.sh` — same bar. Do not skip this because
   "the change is platform-neutral"; automation-core's stderr-drain bug was Linux-only.
3. Confirm fmt and clippy `-D warnings` are part of the gate output, not skipped.

## 12. PR process and the review loop

- One PR per phase. Use the repo's established PR body conventions; document deviations
  from plan text in both the PR body and the plan's execution ledger.
- Expect bot reviewers (cubic/capy, Kilo, CodeRabbit, Amazon Q, codex). Triage every
  thread **by validity, not volume**: verify each claim against the code before acting;
  false positives get resolved with a technical explanation, real findings get fixed.
  Automation-core converged in three rounds; with the §10 checklist applied, expect one
  to two.
- A round is converged when: all threads resolved, all checks green, and a fresh review
  pass produces zero new findings. Do not merge before convergence.
- If main moves under you (other PRs merge), rebase promptly and re-run both gates —
  semantic conflicts compile fine and only the full test suite catches them.

## 13. Definition of done

The program is complete when all of these hold:

- Phase 0 merged: no execve-raced temp executables anywhere in the test suite.
- CLI PR merged: all 6 tasks checked off, `docs/agent/cli.md` written, `pdfree-cli guide`
  prints the embedded skill, packaging copies docs into artifacts.
- MCP PR merged: all 6 tasks checked off, `docs/agent/mcp.md` written, policy omission
  and stdio purity proven by tests on both platforms.
- GUI compatibility PR merged: all 8 tasks checked off, `docs/agent/gui.md` written,
  action catalog self-testing, IPC opt-in/authenticated/mode-gated.
- `docs/feature-matrix.md` rows updated per each plan's documentation tasks.
- Every plan file's execution ledger accurately reflects what shipped.
- The spec's four-way decomposition can be described as broad agent compatibility —
  the stated bar in the design document.

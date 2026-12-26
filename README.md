# PDFree

<img src="assets/pdfree-logo.svg" alt="PDFree logo" width="96" height="96">

A free, open-source PDF viewer, form editor, and annotation app that works offline. Read, organize, annotate, fill, and sign PDFs on Windows, Linux, and Apple silicon Macs. No account, cloud service, or telemetry required.

**[Download PDFree](https://github.com/MesilimLLC/PDFree/releases/latest)** · [Release notes](https://github.com/MesilimLLC/PDFree/releases) · [Feature coverage](docs/feature-matrix.md)

![PDFree reader overview showing tracemonkey.pdf with page thumbnails sidebar open](docs/screenshots/reader-overview.png)

## Downloads

Choose the package for your computer from the [latest release](https://github.com/MesilimLLC/PDFree/releases/latest). Each package includes a published SHA-256 checksum.

| Platform | Package | Installation |
|---|---|---|
| Windows 11 (x64) | `windows-x64-setup.exe` or portable ZIP | [Windows instructions](#open-pdfs-with-pdfree) |
| macOS (Apple silicon) | `macos-arm64.zip` | [macOS instructions](#macos-installation) |
| Ubuntu 24.04 LTS (x86-64) | `linux-ubuntu24.04-x86_64.deb` | [Linux instructions](#linux-installation) |
| Debian 13 (x86-64) | `linux-debian13-x86_64.deb` | [Linux instructions](#linux-installation) |

The macOS package is currently unsigned and not notarized. See the installation instructions before opening it.

## What you can do

- **Read and search:** continuous, single-page and facing-page views; thumbnails, bookmarks, zoom, links, and text search.
- **Work with scanned PDFs:** offline English and Spanish OCR for Find, selection, copying, and reading text. Create a searchable copy without changing the original.
- **Annotate:** select text, highlight it with your preferred color and opacity, or add notes.
- **Fill and create forms:** fill existing fields, draw new ones, detect fields automatically, and review uncertain detections.
- **Organize pages:** rotate, rearrange, insert, delete, merge, extract, and split pages.
- **Sign:** add typed, drawn or imported visual signatures, or sign with a local PKCS#12 certificate and inspect signature integrity.
- **Automate:** an experimental offline CLI and MCP server for scripts and local agents.

Editing, digital signing, OCR, and automation have documented limitations. PDFree does not yet edit existing page text/images or provide secure redaction. See [known limits](#known-limits) and the [feature matrix](docs/feature-matrix.md).

## Screenshots

| Forms & Field Browser | Dark Mode & Commands Launcher |
| :---: | :---: |
| ![PDFree form panel and field browser](docs/screenshots/forms-browser.png) | ![PDFree dark mode with Commands open](docs/screenshots/commands-dark.png) |
| Browse, filter, and manage fillable fields across the document. | Run commands, jump to pages, and browse search matches from the keyboard. |

Screenshots show the Windows/Linux-style interface. The macOS version uses native window controls and Mac-style light/dark themes.

## Open PDFs with PDFree

Run `PDFree-<version>-windows-x64-setup.exe`. It installs PDFree for your Windows account without admin rights and automatically registers PDFree as a candidate for `.pdf` files without changing your current default.

- To open a PDF once: right-click it, choose **Open with → Choose another app** if needed, select **PDFree**, then choose **Just once**.
- To make it the default: open **Settings → Apps → Default apps**, search for the `.pdf` file type, click the current handler, then select **PDFree**.

Before uninstalling PDFree, choose another PDF default if needed; uninstalling removes PDFree from the choosers and Open with list. If you move the installed folder, run PDFree's uninstaller and reinstall from the new location.

The portable ZIP remains available. If you use it instead, extract it to a folder you plan to keep and run its bundled `./register-pdfree.ps1`; if Windows blocks that downloaded script, run `Unblock-File -LiteralPath ./register-pdfree.ps1` first. From a source checkout, use `./scripts/register-pdfree.ps1 -Executable ./target/release/pdfree.exe` instead.

## Linux installation

Download the matching `PDFree-<version>-linux-ubuntu24.04-x86_64.deb` or `PDFree-<version>-linux-debian13-x86_64.deb` package and install it with `sudo apt install ./PDFree-<version>-linux-<distro>-x86_64.deb`. The package registers PDFree in the desktop application menu and as an **Open With** choice for PDFs; it does not change the current default PDF app. It uses XDG Portal dialogs, `xdg-open` for web links, CUPS (`cups-client`) for printing, distro Tesseract with English and Spanish language data for offline OCR, and system OpenSSL for certificate signing.

## macOS installation

Download `PDFree-<version>-macos-arm64.zip`, unzip it, and open `PDFree.app`. The app registers as an **Open With** choice for PDFs and does not change the current default. Finder, Dock, and `open` can hand a PDF to the running app. File dialogs, web links, and printing use the native macOS panels, `open`, and CUPS. Offline OCR uses a bundled Tesseract when the package includes one, otherwise `tesseract` on `PATH`. The interface uses native window controls and Mac-style light and dark themes. Keyboard shortcuts use Command, matching other Mac apps.

**Gatekeeper:** Current macOS artifacts are unsigned and not notarized, so macOS may block the first launch. Verify the downloaded zip against its published SHA-256 checksum, unzip it, then Control-click `PDFree.app` and choose **Open** to approve the exception. If your macOS version does not offer that override, build from source instead.

## Controls

On macOS, use Command instead of Ctrl for application shortcuts.

Open PDF or Ctrl+O (Cmd+O on macOS) opens the native picker; you can also drop one PDF into the window. Ctrl+W (Cmd+W on macOS) closes the document without quitting. Ctrl+K (Cmd+K on macOS) or the **Commands** launcher opens **Commands** for actions, page numbers, current Find matches, and optional recent files. Use the scrollbars or wheel to browse, or open the status-bar page picker and enter a page number to jump, and use toolbar controls to zoom or fit the page. Ctrl +/− changes zoom, Ctrl+0 fits width, PgUp/PgDn changes page, arrows scroll, and Home/End navigates to the beginning/end. Zoom is limited to 25–400%.

Choose **Read page text** from **Commands** to read the current page’s text in a read-only field. It uses the PDF’s existing text layer and, on sparse or image-only pages, offline OCR. Copy restrictions still apply. In Pages and Bookmarks, use Up/Down or Home/End to move and Enter to activate.

Encrypted PDFs show a masked password form with retry and cancel. Ctrl+F or Find opens case-insensitive search; Enter/Next and Previous move between highlighted matches. Pages toggles lazy thumbnails; click one to jump. Use Bookmarks to navigate document outlines. Click an internal link to jump to its destination, or a web link to open the default browser. The view picker offers Continuous, Single page, and Facing pages (1–2, 3–4). Drag across text and page boundaries, then press Ctrl+C or Copy selection. Drag near the viewport edge to scroll. Selection is limited to 16 pages, with page boundaries copied as blank lines; highlighting remains single-page. Copy restrictions are respected. Ctrl+P or Print sends the edited PDF to the platform printer. Linux and macOS use a private temporary folder, remove encryption only from the print copy after checking print permission, and delete that copy after CUPS accepts or rejects the job. Sparse or image-only pages are recognized with offline OCR so Find, selection, and copy can use that text. **Make searchable copy** writes a new PDF with an invisible text layer and leaves the original unchanged. Passwords, queries, and copied text are not written to traces. Recent files are off by default; **Settings** (the toolbar gear button) lets you opt in, clear the local list, or turn it off and remove the saved paths, alongside Dark mode, High contrast, Animations, form detection cache, and Local agent access.

## Editing and annotations

Double-click the document filename in the header (Windows/Linux), or choose **Rename** in the toolbar on macOS, to rename the actual file in its current folder. Enter also saves the current highlights and notes and clears the Unsaved badge; undo/redo stays available. Confirming the current filename saves edits without moving the file. Escape cancels, and a missing `.pdf` extension is added. A conflict with another file or an invalid platform filename leaves the editor and your edits available.

PDFree uses `winit-software` as its default renderer for fast startup and lower memory usage; set `SLINT_BACKEND=winit-femtovg` to opt into hardware-accelerated rendering.

Drag over text to select it, then pick a color from the floating color bar for a single-page selection. Alternatively, choose **Highlight**, **Highlight selection** in Commands, or Ctrl+Shift+H (Cmd+Shift+H on macOS) to apply the last-used color. The **Options** control offers yellow, green, blue, and pink plus a four-step **Strength** slider (25%, 40%, 60%, 100%). There is no persistent highlight or eraser mode. Click an existing highlight to edit or delete it. Choose **Add note** and click a page to place a note. Click a saved note to edit or delete it. **Notes & highlights** lists notes and highlights on the current page; existing highlights offer yellow, green, blue, or pink and Delete. Locked annotations and truncated note previews are read-only.

Ctrl+S or Save commits the current PDF in place. Ctrl+Shift+S or Save As copy creates and opens a new file; existing targets are rejected. Opening another PDF or closing with unsaved changes offers Save, Discard, or Cancel. Filename changes also save current changes.

Manage pages opens as a dockable, resizable right-side panel with inline **Undo** and unblocked `Ctrl+S`/`Ctrl+Z`. It accepts ranges such as `1-3,5`. Rotate or delete selected pages, move the current page to a new position, insert a blank page or PDF after the current page, or merge PDFs at the end. **Delete pages…** shows the resolved range and count before applying the edit. At least one page must remain, and the file on disk is unchanged until you save. **Extract pages…** writes selected pages to a new PDF. **Split here…** writes two PDFs into a chosen folder, dividing after the current page. Annotation and page changes share Ctrl+Z/Ctrl+Y undo/redo, including after saving; filenames and exported files are outside undo history.

Editing history retains up to 200 commands within 128 MiB of serialized snapshots. A change is rejected if its before/after pair cannot fit. This excludes native clones, serialization buffers, and renderer memory. Editing supports up to 100,000 pages; each import accepts at most 16 PDFs. Imported PDFs must allow copying and open without a password. Imports preserve supported links, named/internal destinations, annotation appearance streams, popup relationships, and standard AcroForm fields. Imported field names are namespaced; incompatible form resources, additional actions, XFA, signatures, calculation order, and unsupported actions are rejected transactionally. Standard AcroForm filling and simple field authoring are available through the form modes. Bookmarks are not imported. Page assembly and annotation permissions are respected. Extract/split require copying and page assembly permission, remove bookmarks, and preserve encryption; original passwords remain necessary. Page extraction/deletion is not secure redaction: document metadata or other references can retain excluded content.

## Forms and signatures

Click the **Form** button to open the form panel. If the current page has no fields, detection runs automatically. Selecting a field promotes its primary actions (including visual/digital signing and confirmation) into the top-of-panel **Selected field** card. Click any field on the page and type directly into it; checkboxes toggle with a click, and Tab and Shift+Tab move between fields across pages. Leaving a text field commits one undoable edit. Linked widgets share their field value. Save and Save As retain encryption and verify reopened values, properties, and normal appearances.

The panel's **Field tools** draw fields, move or resize selected rectangles, duplicate/delete fields, and apply labels, required/read-only settings, choice options, or semantic types. Text, multiline text, Date, Number, Checkbox, Radio button, Dropdown, List, Visual signature, and Digital signature are available. Date and Number use standard PDF text fields with PDFree validation metadata. Incompatible values must be resolved or cleared before conversion. Imported complex field trees remain fill-only; PDFree-created radio members support geometry and deletion while keeping group identity.

**Detect Fields** analyzes the current page, a page range, or the whole document in 100-page chunks. It combines text/vector geometry and local English or Spanish OCR that follows the panel language, including scanned and mixed pages. Detection creates fields in one undoable operation and opens uncertain results in a review queue with a suggested type and batch confirmation. No personal values are inferred. Cancel before installation leaves the document unchanged. Missing or failed OCR leaves manual drawing available. Corrections and deleted detections are preserved on subsequent runs.

Visual signatures open in a tabbed modal (**Type**, **Draw**, **Import image…**) supporting typing in one of six bundled script fonts (Caveat by default), drawing with Clear, Undo and Redo, or importing PNG/JPEG images. Marks are ordinary visible PDF appearances. They do not certify identity. Images and strokes are session-local unless embedded in the saved PDF; PDFree does not retain a reusable signature library.

Certificate signing is separate. Draw an unsigned Digital signature field, save and review edits, then use the inline **Choose…** pickers in the signing dialog to select a local PKCS#12 certificate and a new output filename. PDFree imports keys without persistence, keeps passwords only for the session, appends a signed revision, verifies integrity, and opens the output read-only. Signed digital signature fields expose **Signature details…** to inspect signature integrity and signer statements, with **Copy details** to copy them and **Export certificate…** to save the embedded certificate. Windows uses its native cryptography provider; Linux uses system OpenSSL, and macOS uses vendored OpenSSL. All three platforms support one signer per output. Certificate trust, revocation, timestamps, and external signing services are not evaluated.

Read [forms architecture and validation](docs/forms.md) for limits and reproducible qualification commands.

## Known limits

The application raster cache is bounded at 128 MiB. MuPDF 0.8.0 fixes its native-store threshold at 256 MiB; the planned 64 MiB target remains unmet. Native allocations, Slint images, GPU resources, and live document/display-list objects are additional memory. Cancellation drops queued/stale work; active native calls finish. Malicious native inputs are not isolated in a separate process.

Search is capped at 10,000 matches and 512 UTF-8 bytes per query. Selectable text is capped at 100,000 characters per page, retained for at most 16 selected/nearby pages. Thumbnails retain at most 32 nearby rows. Existing text/image content editing, redaction, and AI are not implemented. Annotation editing supports Text notes and Highlight annotations; other annotation types are preserved in the current document but have no editor. See the feature matrix for platform-specific status and remaining qualification.

## Command line and agents

`pdfree-cli` runs PDFree's operations from scripts and automation agents: read text and form fields, render pages, edit, extract, split, sign, verify and print. It ships beside the desktop app, works offline, and prints one JSON report per command. It is experimental.

```powershell
pdfree-cli info ./tests/corpus/office.pdf
pdfree-cli extract ./tests/corpus/office.pdf --pages 1 --output ./first-page.pdf
```

New files never replace existing ones, and passwords are passed by environment variable name only. Read the [command reference](docs/agent/cli.md), or run `pdfree-cli guide` for the short version written for agents. `pdfree-cli mcp` offers the same operations to MCP clients; see the [server reference](docs/agent/mcp.md).

## Local agents

A local agent can work with an open window in two ways, both off by default: a token-protected control socket (`--agent-ipc=read|control|full`, or **Agent control** in Settings) and Slint's MCP debug server (`SLINT_MCP_PORT`, no authentication). See [driving the live window](docs/agent/gui.md).

## Build and run

PDFree is built with Rust, Slint, and MuPDF, using a virtualized continuous viewport and asynchronous clipped rendering.

Windows requirements: Rust 1.97.1 MSVC, Python 3, Visual Studio C++ Build Tools with the v145 toolset and a Windows SDK. Native compilation can take several minutes. The build uses workspace-local libclang 18.1.1 and CMake 3.31.6; it does not edit dependency sources or system toolchains.

```powershell
./scripts/bootstrap.ps1
./scripts/bootstrap-forms-tools.ps1
./scripts/build.ps1 -Release
./target/release/pdfree.exe
./target/release/pdfree.exe ./tests/corpus/office.pdf
```

The first build downloads public Rust dependencies. The application itself has no network services, telemetry, JavaScript execution, or cloud requirements. The portable Windows package includes pinned English and Spanish OCR for text recognition and field detection. Use the portable folder produced by `scripts/package.ps1` for local deployment; source and the lockfile remain in this repository.

Linux builds use Rust 1.97.1, system OpenSSL, and the native Wayland/X11, font, and MuPDF build dependencies installed by the Linux jobs in [.github/workflows/ci.yml](.github/workflows/ci.yml). Set `BINDGEN_EXTRA_CLANG_ARGS='-include stddef.h'` when building directly with Cargo. Run `bash scripts/check-linux.sh` for format, Clippy, workspace tests, and pinned offline OCR qualification; build a target package with `bash scripts/package-linux.sh ubuntu24.04` or `bash scripts/package-linux.sh debian13`.

macOS builds use Rust 1.97.1, Xcode command-line tools, and CMake. Certificate signing compiles a vendored OpenSSL. Set `BINDGEN_EXTRA_CLANG_ARGS='-include stddef.h'` when building directly with Cargo. Run `bash scripts/check-macos.sh` for format, Clippy, workspace tests, and pinned offline OCR qualification; build `PDFree.app` with `bash scripts/package-macos.sh`.

## Validation

```powershell
./scripts/check.ps1
./scripts/benchmark.ps1 -Trials 20
```

Fixtures are checked in with provenance/hashes in `tests/corpus/manifest.json`. To regenerate original PDFs run `python scripts/generate-corpus.py`; to add the encrypted fixture and refresh the complete manifest install the pinned test helper and run:

```powershell
python -m pip install --target .tools/python pypdf==6.1.1
python scripts/complete-corpus.py
python scripts/reader-corpus.py
python scripts/navigation-corpus.py
python scripts/merge-corpus.py
```

Independent PDFs retain upstream copyrights and their recorded source URLs. Encrypted fixture password: `pdfree-test`.

Read [architecture](docs/architecture.md), [feature coverage](docs/feature-matrix.md), [benchmark results](benchmarks/results/REPORT.md), [manual validation boundaries](docs/manual-validation.md), and [backlog](docs/backlog.md). Performance targets are goals, not claims. Physical presentation timing, post-reboot cold trials, and broad independent-reader comparison require separate evidence.

Reader-tool test evidence and 20 updated warm trials: [reader tools validation](benchmarks/results/reader-tools.md).

Annotation, save-copy, and rename checks: [annotation validation](benchmarks/results/annotations.md). Run `python scripts/verify-annotations.py` after the UI tests and retained native test artifacts to inspect generated copies independently.

Native editing, direct save, and page-tool checks: [page tools validation](benchmarks/results/page-tools.md).

Bookmarks, links, reading modes, cross-page selection and interactive merging: [navigation validation](benchmarks/results/navigation.md).

## Workspace

- `crates/viewer-core` — pure-Rust geometry, cache, and text types.
- `crates/pdf-engine` — native MuPDF coordinator and asynchronous display-list rasterization.
- `crates/pdfree` — Slint desktop GUI application.
- `crates/pdfree-protocol` — versioned wire contracts, error codes, and JSON Schema generation.
- `crates/pdfree-automation` — blocking transactional automation facade over `pdf-engine` (sessions, queries, edits, form detection, signing, and shared print primitives).
- `crates/pdfree-cli` — offline JSON command line (`pdfree-cli`) and stdio MCP server (`pdfree-cli mcp`) over `pdfree-automation`.

## Releasing

Bump `[workspace.package].version` in `Cargo.toml`, refresh `Cargo.lock` with `cargo update --workspace --offline`, then push a matching tag (for example `v0.4.0`). The release workflow in [.github/workflows/release.yml](.github/workflows/release.yml) runs the checks, builds the Windows x64 installer, portable Windows x64 zip, Ubuntu 24.04 / Debian 13 x86-64 `.deb` packages, and the Apple silicon macOS app zip, attests their provenance, and publishes the packages with SHA-256 checksums. A manual run produces downloadable build artifacts without publishing.

## License

PDFree source: AGPL-3.0-only. MuPDF and mupdf-rs are AGPL licensed; Slint and other dependencies retain their own licenses. See LICENSE and THIRD_PARTY_NOTICES.md. Source is hosted at https://github.com/MesilimLLC/PDFree, where CI runs Windows, Linux, and macOS format, Clippy, and workspace checks on pushes and pull requests.

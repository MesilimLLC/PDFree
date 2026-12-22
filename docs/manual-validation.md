# Validation boundaries

The optimized portable executable was launched successfully. Its own renderer snapshots were inspected at 125% Windows scaling before and after page navigation/zoom. These show correctly placed PDF text, readable light-theme controls, and clipped zoomed output. Automated schedules execute real navigation/zoom callbacks; native integration tests cover replacement, malformed-file recovery, encryption detection, clipping, transparency, embedded fonts, and 1,000-page documents.

The following human interaction checks remain **unverified**, and must be completed before calling this a qualified viewer release. Automated callbacks are not evidence of physical pointer/keyboard behavior. This environment has no enabled native desktop interaction surface.

| Check | Procedure | Status |
|---|---|---|
| Native picker | Ctrl+O, choose PDF; cancel and reopen picker | Pending manual check |
| Continuous scrolling | Wheel/drag scrollbar rapidly through mixed.pdf and thousand.pdf | Pending manual check |
| Page entry | Type a distant page, Enter; edit the number without it being overwritten | Pending manual check |
| Keyboard | PgUp/PgDn, arrows, Home/End, Ctrl +/−, Ctrl+0 | Pending manual check |
| Zoom and fit | 25–400%, fit width/page while scrolled within a page | Automated callbacks/captures; physical interaction pending |
| Resize/DPI | Resize continuously, move between 100%, 125%, and 150% displays | Geometry tests and 125% capture; mixed-monitor interaction pending |
| Reopen/recovery | Open malformed, encrypted, then valid PDF through picker | Engine tested; full picker path pending |
| Rapid switching | Replace an in-flight vector/scan document repeatedly | Engine tested; full picker path pending |
| Fidelity | Compare independent PDFs with Edge/Sumatra at identical scale | PDF rendering tested; broad visual comparison pending |

## Linux release qualification

CI builds, tests, packages, and installs the `.deb` on Ubuntu 24.04 and Debian 13. It does not provide a live GNOME session. Before claiming full Linux desktop support, install each distribution's package in clean GNOME Wayland and X11 sessions and complete the checks below.

| Check | Procedure | Status |
|---|---|---|
| Package and Open With | Install the matching `.deb`; launch from the app menu and file manager; open a PDF with spaces and Unicode from **Open With**; confirm the default handler is unchanged | Pending manual check |
| Portal dialogs | In Wayland and X11, use Ctrl+O, Save As, form image/certificate pickers, cancel, and reopen; confirm dialogs are provided by XDG Portal and return the selected path | Pending manual check |
| Desktop interaction | Drop a PDF onto the window; copy selected text to the desktop clipboard; open an HTTP/HTTPS link; check accessibility, keyboard navigation, and HiDPI scaling | Pending manual check |
| Reduced motion and settings | Set GNOME `enable-animations` off/on; use Follow system, restart, and confirm reduced motion plus preferences/recents persist under XDG config | Pending manual check |
| File transactions | Exercise save, rename, Save As, export, encryption, existing destinations, read-only folders, and injected publication failures; verify original/recovery bytes, modes, and pending edits | Pending manual check |
| Offline OCR and forms | With network disabled, detect scanned fields using distro Tesseract/English data; exercise review gates before save, print, and sign; verify locale formats persist | Pending manual check |
| Printing | With a configured CUPS queue, print an edited and encrypted PDF that permits printing; verify denied PRINT permission, missing `lp`, and queue rejection; confirm the private plaintext temp file is removed after each outcome | Pending manual check |
| Signing | Sign with a disposable PKCS#12 file; test wrong password, multiple-key bundle, cancellation, existing target, encrypted source, and tampering; independently verify the detached CMS with OpenSSL | Pending manual check |

Record the distribution version, desktop session type, portal backend, printer setup, test fixture hashes, and observed results for each run. Passing container CI alone does not qualify GNOME file dialogs, clipboard, accessibility, drag and drop, physical scaling, printer queues, or signing against an independent implementation.

The original viewer validation did not modify PDFs. The annotation milestone additionally writes copies and renames files only through explicit user actions. No telemetry, cloud services, or remote repository were configured.

## Windows PDF association (installer)

Use a clean Windows 11 test account with another PDF default. Note the current `.pdf` default and use a disposable PDF whose name contains spaces and non-ASCII characters.

1. Run the release installer without elevation. Confirm the `.pdf` default is unchanged.
2. In Explorer, right-click the PDF and use **Open with → Choose another app** if needed. Confirm **PDFree** appears without browsing to the executable. Choose **Just once** and verify PDFree opens the exact document without changing the default.
3. In **Settings → Apps → Default apps**, search for the `.pdf` file type and click its current handler. Confirm **PDFree** is offered. Select it explicitly, then double-click the PDF in Explorer and verify it opens in PDFree.
4. Upgrade over the existing install with the next-version installer, then reopen the PDF through Open with.
5. Restore the original PDF default in Settings, then uninstall PDFree. Confirm the original handler still opens the PDF and PDFree is no longer registered in Default apps. Explorer may retain a recently used app in its history.

Automated registry and launch smoke checks do not replace testing the installer wizard, the two Windows chooser surfaces, upgrade, or uninstall. The portable ZIP path still requires the manual registration script.

## Reader tools milestone

The reader-tools suite passes 27 automated tests, including real native password retry and COPY restrictions, case-insensitive search/cancellation, cropped-page text coordinates, blank-page extraction, bounded/coalesced requests, and cached replay after rapid return. The full Slint app runs against a software test platform: simulated pointer events select PDF text at 125% zoom and 150% DPI, Ctrl+C writes to a mocked clipboard, a thumbnail click navigates, password cancellation/retry works, and malformed-file recovery succeeds. Renderer snapshots show selection and lazy thumbnails aligned with the PDF. Automated clipboard tests do not overwrite the Windows clipboard.

Physical mouse dragging and Windows clipboard pasting, complex/multicolumn/RTL reading order, password entry through a real keyboard, and scrolling the thumbnail sidebar still need human qualification. Single-page selection is implemented; cross-page dragging/autoscroll and OCR are deferred. Prior viewer checks above retain their stated evidence boundaries.

## Annotation and rename checks

Use disposable copies when testing actual filename changes. Double-click the header filename, confirm with Enter, cancel with Escape, and try a name that already exists. Add a highlight and a Unicode/multiline note; edit the note, undo and redo, then Save As to a new path. Reopen the saved copy in PDFree and an independent reader and inspect geometry and note contents. Repeat with an encrypted fixture. The original bytes should remain unchanged by Save As.

Inline rename now saves the current annotations too. Add notes, confirm a new filename, and verify the Unsaved badge clears and the renamed PDF contains them after reopening. Confirm the same filename to save without moving it. Undo after rename should mark drafts unsaved again; redo restores the checkpoint. A conflicting name or failed file replacement must retain the annotations and report the failure.

Try opening another PDF and closing while drafts are unsaved; verify Save As, Discard and Cancel, including cancelling the native save picker and a save conflict. Resize and zoom with draft overlays. Test denied filesystem access on a disposable folder. Native file-picker interaction, physical double-click cadence, cross-reader appearance, access-denied recovery and mixed-monitor behavior require human qualification.

For the workbench layout, resize across wide, medium, and compact widths. Verify the **Commands** launcher keeps Ctrl+K visible when space permits, contracts without losing keyboard access, and never competes with Save. Make an edit and confirm the explicit unsaved-changes state remains adjacent to Save and clears after saving. Open Highlight **Options** at a narrow width, change color and opacity by mouse and keyboard, and confirm the next highlight uses both choices.

## Native editing and page tools milestone

This milestone adds direct Ctrl+S saving and native page/annotation changes. Use disposable PDF copies for qualification. Check saved note edit/delete and highlight colors, undo/redo before and after Save, Save As switching to the new copy, and rename saving all current changes. Close a dirty document from Manage pages and verify the Save/Discard/Cancel prompt stays visible.

Try page ranges, rotation, moving, deletion, blank insertion, PDF insertion/merge, extraction and two-part split. Verify unsupported imports and output conflicts report errors without changing the current PDF or overwriting files. Subset exports remove bookmarks and are not secure redaction. Imports containing links, forms, popups or unsupported annotations are intentionally rejected.

Automated software-platform tests simulate UI events; they do not certify physical Windows picker interaction, file-permission failure recovery, mixed-monitor behavior, or cross-reader appearance. These remain manual qualification tasks.


## Navigation and reading modes

- Open navigation.pdf and a PDF with a large outline. Toggle Bookmarks, follow nested entries, and return through page entry. PDFs without outlines should show an empty message.
- Click internal and web links; web links should open the default browser only on an explicit click. Drag across linked text to select it without opening the link. Unsupported actions should show a message.
- Switch Continuous, Single page and Facing pages; verify page jumps, keyboard next/previous, odd final pages, fit width/page and mixed page sizes.
- Drag across adjacent pages in both directions and use Ctrl+C. Drag near the viewport edge to scroll; releasing must stop scrolling. More than 16 pages should produce an explicit limit message and no partial copy.
- Resize to 680 × 480 with Bookmarks open, then move between monitors with different scaling. Open and view controls must remain reachable; Ctrl+C works while the Copy selection button is hidden on narrow windows.
- Merge interactive-merge.pdf into an owned blank copy, save, reopen in Edge or another independent viewer, and inspect links, note/popup, square appearance and form value. PDFree preserves imported form fields but does not fill them. Try an unsupported source and verify no partial insertion or history loss.

## Forms and signatures

Use generated/disposable fixtures. In Fill Form, type Unicode, tab across linked widgets and page boundaries, choose options, and toggle checkbox/radio values. Confirm one undo entry per completed text edit. Save and reopen in PDFree and an independent reader; compare values and visible appearances. Repeat with an encrypted form that permits filling but denies annotation/editing.

In Prepare Form, draw every supported type. Use the **Fields** browser to search a label, filter to review or required fields, choose one field type or both signature kinds, and group by page or section. Move through the field rows with Up and Down, including rows below the visible list, and confirm focus stays visible and section headings are skipped. Select a field on a page that is not loaded and confirm the panel loads that page, selects the field, and zooms to it. Clear the search and filter to restore the full list. Move and resize at 25%, 125%, and 400% zoom, with rotated/cropped pages and different device scaling. Apply labels, choice options, required/read-only settings, Date/Number formats, duplicate/delete, undo/redo, and save checkpoints. With a screen reader, confirm every field label, date/number/currency selector, choice list, signature action and issue row has a clear name and follows the panel order. Toggle **Use high contrast** in the More menu and check that text, native input fields, borders, focus rings and warnings stay readable in the black/white palette; reopen the app and confirm the choice is remembered. Switch Language to Español and confirm the panel copy and newly created field defaults change while existing values and formats stay the same. Enter dates as `31/12/2026`, `31.12.2026` and `2026-12-31`; enter numbers as `1.234,56 €`, `1 234,56` and `1,234.56`; confirm each saves as the canonical value and reopens with the field's chosen display format. Try converting an incompatible nonempty value; it must remain available until explicitly resolved or cleared. Imported complex/action-driven fields must stay fill-only/read-only.

Run Detect Fields on native, scanned, and mixed pages. Check progress/cancel, page scopes, one-step undo, uncertain review navigation across pages, type/geometry correction, confirmation/deletion, and rerun preservation. Select several pages and confirm recognition completes with up to three pages at once. Reopen the unchanged file and scan the same pages; the status must report reused cached results. Change the file, reopen it, and confirm the scan runs again instead of reusing old results. Include labelled scan boxes at 6, 8, 22, and 36 pt; filled and hand-marked boxes; duplicate outlines of one box; and two round options with `Yes`/`No` labels but no select-one heading. Also try labels on the left of the circles and two stacked `Yes`/`No` questions close together. Try aligned square `Yes`/`No` controls under a `Select one` heading: they must form one reviewed radio group. Remove the heading, or use `Select one or more`, and the same squares must stay independent checkboxes. Add a tall empty box and a tall table cell named `Notes` or `Description`. Confirm each becomes a Multi-line text field, accepts two lines, saves and reopens with both lines, and can be resized from the lower-right handle. Add a tall section frame with body text inside; it must not become a field. Confirm a single tall cell with a column header and a centered row label is detected. On a form with `Date`, `Amount`, and `Signature` captions, confirm the Date blank is Text and only a blank with a currency mark at it or in its label is Number. Confirm an open `Signature` line becomes a Visual signature slot, while an ordinary-height closed box with that caption stays Text; a closed box at least 28 pt high becomes Multi-line text. Use review to set any remaining types. Confirm each needed box appears once, separate questions stay separate, and no decorative square appears. On the operating agreement member page, confirm fields group as `Member 1 · Percent` and the Section line matches. On page 6, confirm the capital-contribution rows group as `Contribution 1 · Description` through `Contribution 9 · Amount`, and the inline total still needs review. Also check a two-row table: both rows must share a clear column header and have different row labels. Each row needs a second cell, or the labels must be a numbered pair such as Member 1 and Member 2. Try rows of different heights and a form with ordinary stacked answers that must stay ungrouped. On page 7, confirm every line of both address blocks is named `Address`. Delete one cell in a repeated row, select the same column in another row, use **Copy layout to repeated rows**, and confirm only the missing cell returns. Save the field list, open a blank copy of the same form, apply it, and confirm the layout returns without duplicate areas. Remove OCR dependencies from a disposable portable copy and confirm manual drawing still works after the explicit OCR error. Use separate labeled English fixtures to assess detection quality beyond the generated set; do not use private PDFs in automated artifacts.

Create typed, drawn, and imported Visual signatures. Preview, place, resize, replace, clear, undo, save, reopen, rotate, and print. Inspect output in an independent reader. Distinguish these marks from certificate integrity. Confirm a fresh app session retains no reusable image/stroke library.

With a disposable local PKCS#12 file, save edits, choose a Digital Signature field, and sign to a new output. Cancel password/pickers/signing, enter a wrong password, choose an existing target, and alter the source externally after review. Failures must preserve the source and publish no output. Independently verify untampered output and rejection after modification. Integrity status must not claim certificate trust. Signed/XFA/scripted inputs must not become editable through another tool or Save.

Export the values of a filled form, change one value in a spreadsheet, add a row for a field that does not exist, add a row for a read-only field, and import the file. Confirm the changed values appear, the report names the unmatched row with its line and page, says the read-only field cannot be filled, one undo returns every imported value, and the exported file has Page, Field, Name, Type, and Value columns. Check that a detected field has a clear name such as p1_customer_name. Rename the label but keep the exported Name: the row must still import. Repeat with two fields that share a label on one page, and with an old four-column file.

Before Save, Save as, Print, and certificate signing, confirm the completion check lists empty required fields and invalid values, that each row goes to its page and selects its field, that Continue finishes the held action, and that a document without fields saves without opening the panel. Fix one field at a time and confirm its row leaves the list. Check a required signature field: it must not block its own signing, but other empty required fields must.

Physical picker/keyboard cadence, mixed-monitor behavior, printing, independent-reader interactivity, and diverse real-world form layouts remain human qualification tasks. Automated callback and independent-parser/render checks retain their exact documented limits.

## Offline OCR tests

The detection and detection-quality tests exercise OCR when `PDFREE_OCR_DIR` points to a folder that contains `tesseract.exe` (`tesseract` on macOS and Linux), `tessdata/eng.traineddata`, and `tessdata/spa.traineddata`. A packaged app includes this worker; a source checkout does not.

On Windows, with 7-Zip on `PATH`:

```powershell
./scripts/bootstrap-forms-tools.ps1
$env:PDFREE_OCR_DIR = "$PWD/.tools/forms/ocr"
cargo test -p pdf-engine --test detection --test detection_quality -- --test-threads=1
```

The bootstrap downloads the pinned Tesseract 5.5.0 package and the pinned `tessdata_fast` English and Spanish models into `.tools/forms/ocr`. It checks every file against `assets/forms-tools.lock.json`.

On Linux or macOS:

```sh
./scripts/test-ocr.sh
```

On Linux x86-64, if `tesseract` is already on `PATH`, the script uses it without a version check and downloads/verifies the pinned English and Spanish models. Other supported paths use the local micromamba worker, installing pinned Tesseract 5.5.0 if that worker is absent. The script prints the worker path and version (the local worker is linked as `$PDFREE_OCR_DIR/tesseract`, which the tests select); record both with the qualification result. It sets `PDFREE_OCR_DIR` and runs the same two test binaries. It needs `curl`, `tar` and Python 3. Set `PDFREE_OCR_DIR` to use another folder; the script manages that folder and may replace its worker and model.

Without the worker and models, the OCR tests fail with an offline OCR error. The other detection tests do not need OCR.

## Linux UI test environment

On Ubuntu 24.04, install the build, Clang, font and fontconfig packages:

```sh
sudo apt-get install -y build-essential pkg-config libclang-dev \
  libfontconfig1-dev libfreetype-dev libexpat1-dev fontconfig fonts-dejavu-core
```

Run the UI tests serially:

```sh
cargo test -p pdfree --features rfd/xdg-portal -- --test-threads=1
```

The tests use a software window, so no display server is needed. `fontconfig` and `fonts-dejavu-core` are runtime test dependencies; without a font, the form tests fail when the editor lays out text.

## Live window access for agents

Run `scripts/validate-agent-gui.ps1` (Windows) or `scripts/validate-agent-gui.sh` (Linux). Each starts PDFree with `--agent-ipc=read` and `SLINT_MCP_PORT`, reads the window's state over the socket, and waits while you check the first two points below and the last one. The two about modes need your own IPC client, following [the protocol](agent/gui.md): the scripts only read, in `read` mode.

- The Slint MCP element tree contains source IDs.
- An operating system accessibility inspector shows readable names for controls.
- With `--agent-ipc=read`, navigation and actions are refused.
- With `--agent-ipc=control`, navigating to page 2 moves the window.
- Disconnecting a client leaves the window responsive.

Passing the script shows that startup, sign-in and reading work. It does not show that any control or platform accessibility client behaves correctly.

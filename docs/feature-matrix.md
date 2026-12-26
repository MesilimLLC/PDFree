# Feature coverage

Statuses describe application behavior, not everything MuPDF could support.

| Capability | Status | Evidence / limit |
|---|---|---|
| Native Open dialog / command-line PDF | Implemented | Windows native picker; Linux XDG Portal picker; macOS AppKit panels; coordinator-owned document |
| Continuous view and page navigation | Implemented | Virtual page/tile models; page entry and shortcuts |
| Zoom 25–400%, fit width/page | Implemented | DPI-aware tiles; temporary scaled previews |
| Background rendering / bounded queue | Implemented | Coordinator plus up to four workers |
| Raster cache 128 MiB | Implemented | Byte accounting and LRU tests |
| Native store 64 MiB target | Blocked | Published binding fixes threshold at 256 MiB |
| Large-document geometry | Partial | Progressive estimates; distant bounds may adjust scroll layout |
| Cancellation | Partial | Coalesced requests and stale discard; active native calls finish |
| Encrypted PDF detection | Implemented | Password-required state and regression test |
| Password entry | Implemented | Masked input, retry/cancel; no password persistence |
| Malformed-file error / next-open recovery | Implemented | Native integration test |
| Rendering fidelity | Experimental | Corpus and clipping reference test; broad visual qualification remains |
| Performance advantage | Experimental | Must be established by comparable measurements |
| PDFium fallback | Unsupported in prototype | Documented alternative; adapter not built |
| Thumbnails | Implemented | Lazy sidebar, at most 32 nearby rows; existing render workers |
| Text search | Implemented | Case-insensitive native search, highlights and next/previous; 10,000-match limit |
| Mouse selection / Ctrl+C | Implemented | Cross-page multiline Unicode text, up to 16 pages; edge autoscroll; respects COPY; no OCR |
| Single/facing views, outlines, links | Implemented, experimental | Indexed mixed-size layouts; bounded outlines/links; internal jumps and explicit HTTP/HTTPS clicks; unsupported actions reported |
| Highlights / sticky notes | Implemented, experimental | Native Text/Highlight edits and deletion; locked or truncated previews read-only |
| Undo / redo | Implemented | Shared annotation/page/form history, 200 commands / 128 MiB; filename changes and exports are separate |
| Save As | Implemented, experimental | New file only; opens the copy, leaves previous source unchanged; preserves encryption |
| Inline filename rename and save | Implemented | Enter commits current annotations and filename; another file is never replaced; undo history retained |
| Direct Save / Ctrl+S | Implemented, experimental | Verified sibling staging, atomic replacement, recovery copy, and original mode preservation |
| Rotate / move / delete / blank page | Implemented, experimental | Shared undo; must retain one page; ASSEMBLE permission |
| Insert / merge | Partial | Up to 16 unpassworded PDFs; supported links/destinations, popup/annotation graphs and AcroForm fields preserved; incompatible forms/actions rejected |
| Extract / split | Implemented, experimental | New files only; COPY and ASSEMBLE; bookmarks removed; not secure redaction |
| Print (Ctrl+P, toolbar, context menu) | Implemented, experimental | Windows uses the default PDF handler; Linux and macOS enforce PRINT permission, submit an unencrypted private temporary copy to CUPS, then remove it |
| Existing AcroForm filling | Implemented, experimental | Owned field/widget identities, text/button/choice/list values, linked widgets, permissions, shared undo and verified save |
| Manual form authoring | Implemented, experimental | Draw/move/resize/duplicate/delete, simple type conversion, labels and properties; imported complex trees remain fill-only |
| Date / Number / Currency formats | Implemented | Standard text widgets with PDFree metadata for date, number and currency patterns; local separators and symbols accepted; other readers see ordinary text fields |
| Form accessibility | Implemented | Assistive-technology names for every form control, clear keyboard order, high-contrast theme; English/Spanish panel text |
| Form field browser | Implemented | Virtualized list that creates only visible rows; whole-document search by label, stable name, or section; all/empty/review/required filters; field-type filter for each kind or both signature kinds together; short value or blank marker; section-first grouping with page grouping available; and select-to-zoom for loaded and unloaded pages |
| Multi-line text fields | Implemented | Empty tall boxes and tall table cells detected as multi-line; line breaks and resizing supported |
| Automatic field detection | Implemented, experimental | Offline native/raster/OCR analysis, three pages at once, per-page reuse for unchanged files, whole document in 100-page chunks, atomic install and review; English and Spanish, measured synthetic qualification |
| Visual signatures | Implemented, experimental | Typed/drawn/PNG/JPEG marks as Stamp appearances; separate from digital signature fields |
| Digital signatures | Implemented, experimental | Local PKCS#12, incremental new output, SHA-256 integrity verification and read-only reopen; Windows, Linux, and macOS, one signer, trust not evaluated |
| Agent wire protocol | Implemented, experimental | Versioned DTOs, fixed error-code inventory, operation batches, JSON Schema generation; 1-based pages |
| Automation sessions and queries | Implemented, experimental | Blocking library facade; password-aware open; text, search, outlines, links, annotations, forms, page raster; cancellation and timeout semantics |
| Automation mutations and outputs | Implemented, experimental | Atomic validated batches with undo/redo; save (in place), rename, save-as, extract, split; staged publication; save-as, extract, and split never overwrite |
| Automation form detection | Implemented, experimental | OCR language threading, preview/install modes, mid-flight cancellation; same offline qualification limits as GUI detection |
| Automation signing and verification | Implemented, experimental | Incremental signing of one unsigned field; encrypted-document verification through coordinator inspection; certificate claims reported without secret material |
| Automation printing | Implemented, experimental | Shared primitives with the GUI; Windows copy retained for spooler, Linux and macOS private copy removed after CUPS resolution |
| Live window access for local agents | Implemented, experimental | Off by default; token-protected IPC with read, control and full modes; optional Slint MCP debug server without authentication |
| Agent CLI | Implemented, experimental | `pdfree-cli`: one JSON report per command, stable exit codes, passwords by environment variable only; Windows, Linux, and macOS |
| MCP server | Implemented, experimental | `pdfree-cli mcp`: stdio only; saving in place, renaming, signing and printing each need their own flag; Windows, Linux, and macOS |
| Searchable-text OCR | Implemented, experimental | Sparse pages are recognized offline for Find, selection, copy, and Read page text; `make-searchable` writes a new PDF with an invisible text layer |
| Redaction, compression, conversion | Unsupported in prototype | Separate from form detection and searchable OCR |
| Existing content editing | Unsupported in prototype | Separate fidelity research |
| AI, cloud, telemetry | Unsupported in prototype | No startup services or network runtime |

use crate::backend::{DisplayListBackend, DocumentBackend};
use crate::detection_cache::{DiskCache, PageResults};
use crate::{DocumentInfo, EngineError, Event, FileAction, FileCommandAction, Shared, raster};
use crossbeam_channel::{Receiver, Sender, bounded};
use mupdf::{
    Document,
    pdf::{PdfDocument, Permission},
};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, atomic::Ordering},
    thread,
    time::{Duration, Instant},
};
use viewer_core::{PageSize, PixelTile, RenderQueue, RenderRequest};

struct Job {
    content: u64,
    request: RenderRequest,
    list: Arc<dyn DisplayListBackend>,
    thumbnail: bool,
}
struct Completed {
    content: u64,
    thumbnail: bool,
    request: RenderRequest,
    pixels: Option<Result<PixelTile, EngineError>>,
    elapsed: Duration,
}
// Results depend on the source bytes and the OCR model used to read them.
type DetectionCacheKey = ([u8; 32], &'static str, String, u64, bool);
type DetectionCache = HashMap<DetectionCacheKey, PageResults>;
type PendingDetectionCache = Option<(u64, DetectionCacheKey, PageResults)>;

fn cache_language(language: &str) -> Option<&'static str> {
    match language {
        "eng" => Some("eng"),
        "spa" => Some("spa"),
        _ => None,
    }
}

/// Detection results are safe to persist only for unencrypted source bytes.
/// If the encryption dictionary cannot be inspected, treat the document as
/// encrypted rather than writing its field metadata to disk.
fn pdf_is_encrypted(doc: &PdfDocument) -> bool {
    doc.trailer()
        .and_then(|trailer| trailer.get_dict("Encrypt").map(|entry| entry.is_some()))
        .unwrap_or(true)
}

fn emit(shared: &Shared, events: &Sender<Event>, mut event: Event) -> bool {
    loop {
        match &event {
            Event::Opened { document, .. } | Event::Error { document, .. }
                if !shared.current_document(*document) =>
            {
                return false;
            }
            Event::Tile {
                key, generation, ..
            } if !shared.current(key.document, *generation) => return false,
            _ => {}
        }
        match events.send_timeout(
            event,
            Duration::from_millis(crate::constants::CHANNEL_SEND_TIMEOUT_MILLIS),
        ) {
            Ok(()) => {
                let wake = shared
                    .event_wake
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone();
                if let Some(wake) = wake {
                    wake();
                }
                return true;
            }
            Err(crossbeam_channel::SendTimeoutError::Timeout(value)) => {
                if shared.stopping.load(Ordering::Acquire) {
                    return false;
                }
                event = value;
            }
            Err(_) => return false,
        }
    }
}

// A check or values request that is no longer at the current revision is
// answered with its old revision, so the UI can request it again. A silent
// drop would leave its check or values action waiting.
fn stale_issues_event(document: u64, revision: u64, scanned: usize) -> Event {
    Event::FormIssues {
        document,
        revision,
        issues: Vec::new(),
        scanned,
        complete: false,
        truncated: false,
    }
}

/// Run one step of a completion check. A stale step returns its last progress
/// so the UI can retry at the current revision. A finished step returns the
/// result. A step that read a page returns None and keeps the scan alive.
fn check_scan_event(
    doc: &PdfDocument,
    scan: &mut CheckScan,
    document_id: u64,
    current: u64,
    pages: usize,
) -> Option<Event> {
    if scan.document != document_id || scan.revision != current {
        return Some(stale_issues_event(
            scan.document,
            scan.revision,
            scan.next_page,
        ));
    }
    if scan.truncated || scan.next_page >= pages {
        return Some(Event::FormIssues {
            document: scan.document,
            revision: scan.revision,
            issues: std::mem::take(&mut scan.issues),
            scanned: scan.next_page,
            complete: !scan.failed,
            truncated: scan.truncated,
        });
    }
    let page = scan.next_page;
    scan.next_page += 1;
    match crate::forms::page(doc, page) {
        Ok(fields) => {
            let found = viewer_core::page_issues(&fields);
            for issue in found {
                if !scan.issue_fields.insert(issue.id.field) {
                    continue;
                }
                if scan.issues.len() >= crate::constants::MAX_FORM_ISSUES {
                    scan.truncated = true;
                    break;
                }
                scan.issues.push(issue);
            }
        }
        // An unreadable page makes the list a lower bound; report that.
        Err(_) => scan.failed = true,
    }
    None
}

const CACHE_PAGE_BYTES: usize = 48;
// Include the whole stored struct and allowance for Vec capacity/allocator
// slack. String and option payloads are added separately below.
const CACHE_FIELD_BYTES: usize = std::mem::size_of::<viewer_core::DetectedField>()
    + std::mem::size_of::<viewer_core::DetectedField>() / 2;

/// A conservative estimate of the heap used by one cached page. Page pixels
/// and OCR text are not stored, so field descriptions are the only large part.
fn estimated_page_bytes(fields: &[viewer_core::DetectedField]) -> usize {
    fields.iter().fold(CACHE_PAGE_BYTES, |total, field| {
        let spec = &field.spec;
        let options = spec
            .options
            .iter()
            .map(|option| option.len() + std::mem::size_of::<String>())
            .sum::<usize>();
        total
            + CACHE_FIELD_BYTES
            + spec.name.len()
            + spec.label.len()
            + options
            + spec.group.len()
            + spec.date_format.len()
            + spec.number_format.len()
            + spec.currency.len()
    })
}

fn remember_pages(
    cache: &mut DetectionCache,
    order: &mut std::collections::VecDeque<DetectionCacheKey>,
    key: DetectionCacheKey,
    fresh: &PageResults,
) {
    let limit = crate::constants::DETECTION_CACHE_FILE_BYTES as usize;
    if !cache.contains_key(&key) {
        while cache.len() >= crate::constants::DETECTION_CACHE_FILES {
            let Some(old) = order.pop_front() else {
                break;
            };
            cache.remove(&old);
        }
        order.push_back(key.clone());
    }
    let pages = cache.entry(key).or_default();
    // Only a source at the page cap pays for an ordered index; below it each
    // insert is a plain map write. Eviction runs after the insert so a page
    // lower than everything retained is itself the one dropped.
    let mut page_index: Option<std::collections::BTreeSet<usize>> = None;
    for (page, fields) in fresh {
        pages.insert(*page, fields.clone());
        if let Some(index) = page_index.as_mut() {
            index.insert(*page);
        }
        if pages.len() > crate::constants::DETECTION_CACHE_PAGES {
            let index = page_index.get_or_insert_with(|| pages.keys().copied().collect());
            if let Some(&old) = index.first() {
                pages.remove(&old);
                index.remove(&old);
            }
        }
    }
    // Apply the page cap once to the merged set. The lowest page numbers go
    // first, so a newly scanned low page cannot evict the retained tail of a
    // very large document only to be dropped itself on a later pass.
    if pages.len() > crate::constants::DETECTION_CACHE_PAGES {
        let remove = pages.len() - crate::constants::DETECTION_CACHE_PAGES;
        let mut by_page = pages.keys().copied().collect::<Vec<_>>();
        by_page.sort_unstable();
        for page in by_page.into_iter().take(remove) {
            pages.remove(&page);
        }
    }
    // Keep one source inside the memory budget. The lowest page numbers go
    // first, so a later run still reuses the end of a very large document.
    let mut bytes = pages
        .values()
        .map(|fields| estimated_page_bytes(fields))
        .sum::<usize>();
    if bytes > limit {
        let mut by_page = pages.keys().copied().collect::<Vec<_>>();
        by_page.sort_unstable();
        for page in by_page {
            if bytes <= limit {
                break;
            }
            if let Some(fields) = pages.remove(&page) {
                bytes = bytes.saturating_sub(estimated_page_bytes(&fields));
            }
        }
    }
}

fn remember_and_store(
    cache: &mut DetectionCache,
    order: &mut std::collections::VecDeque<DetectionCacheKey>,
    disk: Option<&DiskCache>,
    key: DetectionCacheKey,
    fresh: &PageResults,
) {
    if fresh.is_empty() {
        return;
    }
    let disk = disk.filter(|_| key.4);
    if disk.is_some_and(|disk| disk.current_generation() != key.3) {
        return;
    }
    remember_pages(cache, order, key.clone(), fresh);
    let disk = disk.map(|disk| disk.with_model(&key.2, key.3));
    if let Some(disk) = disk.as_ref()
        && let Some(pages) = cache.get(&key)
    {
        disk.store(&key.0, key.1, pages);
    }
}

/// Reopen `path` so the document and its revision-zero cache stamp describe
/// the same bytes. A bounded snapshot binds both; when none is available the
/// document opens without a cache identity, matching Open.
fn reopen_document(
    path: &Path,
    password: Option<&str>,
) -> Result<(PdfDocument, Option<crate::digital_signatures::SourceStamp>), String> {
    if let Ok((stamp, bytes)) = crate::digital_signatures::SourceStamp::read_snapshot_limited(
        path,
        crate::digital_signatures::INSPECT_MAX_PDF,
    ) {
        let mut doc = PdfDocument::from_bytes(&bytes).map_err(|e| e.to_string())?;
        if doc.needs_password().map_err(|e| e.to_string())?
            && !doc
                .authenticate(password.unwrap_or(""))
                .map_err(|e| e.to_string())?
        {
            return Err("PDF could not be authenticated after the file operation".into());
        }
        return Ok((doc, Some(stamp)));
    }
    Ok((crate::files::open(path, password)?, None))
}

fn stale_values(shared: &Shared, events: &Sender<Event>, document: u64, revision: u64) {
    emit(
        shared,
        events,
        Event::FormValues {
            document,
            revision,
            fields: Vec::new(),
            complete: false,
            truncated: false,
        },
    );
}

// A full-document review count in progress, scanned one page per loop iteration.
struct ReviewScan {
    document: u64,
    revision: u64,
    next_page: usize,
    count: usize,
    // Fields for the form-panel field browser.
    catalog: Vec<viewer_core::FormField>,
    // The UI keeps this as a catalog, so bound it even on very large PDFs.
    catalog_truncated: bool,
    // Pages whose complete field catalog is represented in `catalog`.
    pages: Vec<usize>,
    // A page could not be read, so `count` and `catalog` are only a lower bound.
    failed: bool,
}

// A full-document completion check in progress. It uses the same one-page
// steps as the review count so a long document cannot block the event loop.
struct CheckScan {
    document: u64,
    revision: u64,
    next_page: usize,
    issues: Vec<viewer_core::FormIssue>,
    issue_fields: HashSet<i32>,
    // A page could not be read, so problems may be missing.
    failed: bool,
    // The issue limit was reached before the last page.
    truncated: bool,
}

// A whole-document field collection for the values file, one page per step.
struct ValuesScan {
    document: u64,
    revision: u64,
    mode: crate::FormValuesMode,
    next_page: usize,
    fields: Vec<viewer_core::FormField>,
    // Import validation needs all widgets in a logical field, so retain this
    // set only for the import scan's logical-field bound.
    field_ids: HashSet<i32>,
    // Export and layout files have a row per widget except radio groups, which
    // produce one CSV row per parent field.
    emitted_items: usize,
    export_radio_groups: HashSet<i32>,
    // A page could not be read, so fields may be missing.
    failed: bool,
    // The field limit was reached before the last page.
    truncated: bool,
}

fn append_value_fields(scan: &mut ValuesScan, fields: Vec<viewer_core::FormField>) {
    let max_fields = crate::constants::MAX_SHEET_FIELDS;
    let max_widgets = max_fields.saturating_mul(8);
    for mut field in fields {
        let exportable = field.editable
            && !field.password
            && (field.spec.kind.is_text()
                || matches!(
                    field.spec.kind,
                    viewer_core::FieldKind::Checkbox
                        | viewer_core::FieldKind::Radio
                        | viewer_core::FieldKind::Dropdown
                        | viewer_core::FieldKind::List
                ));
        if scan.mode == crate::FormValuesMode::Export && !exportable {
            continue;
        }
        let layout_item = scan.mode == crate::FormValuesMode::Layout
            && !field.password
            && !field.multi_select
            && field.spec.validate().is_ok();
        let export_item = scan.mode == crate::FormValuesMode::Export
            && exportable
            && (field.spec.kind != viewer_core::FieldKind::Radio
                || !scan.export_radio_groups.contains(&field.id.field));
        if (layout_item || export_item) && scan.emitted_items >= max_fields {
            scan.truncated = true;
            break;
        }
        // Import must retain blocked fields for diagnostics without letting
        // them consume the allowance used by exportable logical fields.
        let import_new_field = scan.mode == crate::FormValuesMode::Import
            && exportable
            && !scan.field_ids.contains(&field.id.field);
        if import_new_field && scan.field_ids.len() >= max_fields {
            scan.truncated = true;
            break;
        }
        if scan.fields.len() >= max_widgets {
            scan.truncated = true;
            break;
        }
        if layout_item || export_item {
            scan.emitted_items += 1;
            if field.spec.kind == viewer_core::FieldKind::Radio {
                scan.export_radio_groups.insert(field.id.field);
            }
        }
        if import_new_field {
            scan.field_ids.insert(field.id.field);
        }
        // Never return a stored password value in an import/layout catalog.
        if field.password {
            field.value = viewer_core::FormValue::Text(String::new());
        }
        scan.fields.push(field);
    }
}

pub(super) fn run(
    shared: Arc<Shared>,
    wake: Receiver<()>,
    events: Sender<Event>,
    workers: usize,
    cache_dir: Option<PathBuf>,
) {
    let (jobs, job_rx) = bounded::<Job>(workers);
    let (completed, results) = bounded::<Completed>(workers);
    let mut threads = Vec::new();
    for index in 0..workers {
        let receive = job_rx.clone();
        let send = completed.clone();
        let shared = shared.clone();
        threads.push(
            thread::Builder::new()
                .name(format!("pdf-raster-{index}"))
                .spawn(move || {
                    // mupdf 0.8.0 lazily clones one shared, locked base context per thread.
                    while let Ok(job) = receive.recv() {
                        if shared.stopping.load(Ordering::Acquire) {
                            break;
                        }
                        let started = Instant::now();
                        let valid = if job.thumbnail {
                            shared.current_document(job.request.key.document)
                        } else {
                            shared.current(job.request.key.document, job.request.generation)
                        };
                        let valid =
                            valid && shared.current_content(job.request.key.document, job.content);
                        let pixels =
                            valid.then(|| raster::render(job.list.as_ref(), job.request.key));
                        let result = Completed {
                            content: job.content,
                            thumbnail: job.thumbnail,
                            request: job.request,
                            pixels,
                            elapsed: started.elapsed(),
                        };
                        // A completion also acknowledges release of file-backed image resources.
                        drop(job.list);
                        if send.send(result).is_err() {
                            break;
                        }
                    }
                })
                .expect("create raster worker"),
        );
    }
    drop(completed);
    drop(job_rx);
    let mut document: Option<PdfDocument> = None;
    let mut detection: Option<crate::detection::DetectionRun> = None;
    let mut detection_install = true;
    let mut detection_model: Option<crate::detection_cache::ModelIdentity> = None;
    let mut detection_cache_generation = 0u64;
    let mut detection_done: Option<(u64, usize, Vec<usize>, usize)> = None;
    let mut detection_cache = DetectionCache::new();
    let mut detection_cache_order = std::collections::VecDeque::new();
    let mut pending_detection_cache: PendingDetectionCache = None;
    let disk_cache = cache_dir.map(DiskCache::new);
    let mut clear_detection_cache = false;
    let mut can_copy = false;
    let mut journal: Option<viewer_core::SnapshotHistory> = None;
    let mut content: u64 = 0;
    let mut annotation_queue = std::collections::VecDeque::new();
    let mut form_queue = std::collections::VecDeque::new();
    let mut review_scan: Option<ReviewScan> = None;
    let mut check_scan: Option<CheckScan> = None;
    let mut values_scan: Option<ValuesScan> = None;
    // Kept across iterations so a command that ends an iteration early cannot lose it.
    let mut pending_review: Option<(u64, u64)> = None;
    let mut pending_check: Option<(u64, u64)> = None;
    let mut pending_values: Option<(u64, u64, crate::FormValuesMode)> = None;
    let mut annotation_cache = HashMap::new();
    let mut source_path = std::path::PathBuf::new();
    // Whether the bytes at `source_path` were published with an external
    // annotation overlay. Overlay annotations never enter the journal or the
    // in-memory document, so only this flag tells a later same-name write
    // that publishing without them would change the file — and therefore
    // must happen.
    let mut published_overlay = false;
    let mut source_stamp: Option<crate::digital_signatures::SourceStamp> = None;
    // Detection cache identity for revision 0. Save As can change
    // `source_stamp` for later signing while the in-memory/history baseline
    // still describes the original document bytes.
    let mut revision_zero_stamp: Option<crate::digital_signatures::SourceStamp> = None;
    let mut session_password: Option<String> = None;
    let mut notes_queue = std::collections::VecDeque::new();
    let mut notes_cache = HashMap::new();
    let mut reader = crate::reader::Reader::default();
    let mut navigation = crate::navigation::Navigation::default();
    let mut document_id = 0;
    let mut geometry: Vec<Option<PageSize>> = Vec::new();
    let mut cursor = 0;
    let mut lists: HashMap<usize, Arc<dyn DisplayListBackend>> = HashMap::new();
    let mut inflight = HashSet::new();
    let mut deferred_results = std::collections::VecDeque::new();
    let mut queue = RenderQueue::new(crate::constants::RENDER_QUEUE_CAPACITY);

    while !shared.stopping.load(Ordering::Acquire) {
        let desired = {
            let mut slot = shared.desired.lock().unwrap();
            std::mem::take(&mut *slot)
        };
        if desired.review_count.is_some() {
            pending_review = desired.review_count;
        }
        if desired.form_check.is_some() {
            pending_check = desired.form_check;
        }
        if desired.form_values.is_some() {
            pending_values = desired.form_values;
        }
        if desired.clear_detection_cache {
            clear_detection_cache = true;
        }
        // Wait for an active detection and its field edit to finish, and do
        // not clear ahead of a detection command that is already waiting. The
        // clear flag stays set until the command runs, so its results are also
        // removed.
        let queued_detection = desired
            .file
            .as_ref()
            .is_some_and(|command| matches!(&command.action, FileCommandAction::Detect { .. }));
        if clear_detection_cache
            && detection.is_none()
            && detection_done.is_none()
            && pending_detection_cache.is_none()
            && !queued_detection
        {
            detection_cache.clear();
            detection_cache_order.clear();
            let (files, bytes, error) = match disk_cache.as_ref().map(DiskCache::clear) {
                Some(Ok(report)) => (
                    report.files,
                    report.bytes,
                    (report.failed > 0)
                        .then(|| format!("Could not remove {} cached files.", report.failed)),
                ),
                Some(Err(error)) => (0, 0, Some(error)),
                None => (0, 0, None),
            };
            clear_detection_cache = false;
            emit(
                &shared,
                &events,
                Event::DetectionCacheCleared {
                    files,
                    bytes,
                    error,
                },
            );
        }
        if let Some(open) = desired.open {
            if detection.take().is_some() {
                shared.file_busy.store(false, Ordering::Release);
            }
            detection_done = None;
            detection_model = None;
            detection_cache_generation = 0;
            pending_detection_cache = None;
            form_queue.clear();
            review_scan = None;
            check_scan = None;
            values_scan = None;
            pending_review = None;
            pending_check = None;
            pending_values = None;
            journal = None;
            content = 0;
            shared.content.store(0, Ordering::Release);
            annotation_queue.clear();
            annotation_cache.clear();
            reader = crate::reader::Reader::default();
            navigation = crate::navigation::Navigation::default();
            lists.clear();
            document = None;
            geometry.clear();
            queue.replace(Vec::new());
            document_id = open.document;
            source_path = open.path.clone().unwrap_or_default();
            published_overlay = false;
            // When a bounded snapshot is available, both the cache key and
            // MuPDF derive from exactly these bytes. If not, open the path
            // without a revision-zero cache identity.
            let source_snapshot = crate::digital_signatures::SourceStamp::read_snapshot_limited(
                &source_path,
                crate::digital_signatures::INSPECT_MAX_PDF,
            )
            .ok();
            source_stamp = source_snapshot.as_ref().map(|(stamp, _)| stamp.clone());
            revision_zero_stamp = source_stamp.clone();
            session_password = open.password.clone();
            notes_queue.clear();
            notes_cache.clear();
            if let Some(path) = open.path {
                let started = Instant::now();
                let load = || -> Result<(PdfDocument, DocumentInfo), EngineError> {
                    let path = path.to_str().ok_or_else(|| {
                        EngineError::InvalidDocument("Path is not valid Unicode".into())
                    })?;
                    let mut doc = if let Some((_, bytes)) = source_snapshot.as_ref() {
                        PdfDocument::from_bytes(bytes)
                    } else {
                        Document::open(path).and_then(PdfDocument::try_from)
                    }
                    .map_err(|e| EngineError::InvalidDocument(e.to_string()))?;
                    if doc
                        .needs_password()
                        .map_err(|e| EngineError::InvalidDocument(e.to_string()))?
                    {
                        let password = open
                            .password
                            .as_deref()
                            .ok_or(EngineError::PasswordRequired)?;
                        if !doc
                            .authenticate(password)
                            .map_err(|e| EngineError::InvalidDocument(e.to_string()))?
                        {
                            return Err(EngineError::PasswordRejected);
                        }
                    }
                    let count = doc
                        .page_count()
                        .map_err(|e| EngineError::InvalidDocument(e.to_string()))?;
                    if count <= 0 || count as usize > crate::constants::MAX_PAGES {
                        return Err(EngineError::InvalidDocument(
                            "Page count must be between 1 and 1,000,000".into(),
                        ));
                    }
                    let bounds = doc
                        .load_page(0)
                        .and_then(|p| p.bounds())
                        .map_err(|e| EngineError::InvalidDocument(e.to_string()))?;
                    let (signed, xfa, calculated) =
                        crate::forms::security(&doc).unwrap_or((true, true, true));
                    let writable = !signed && !xfa;
                    let info = DocumentInfo {
                        can_form: writable
                            && crate::forms::permissions(&doc).contains(Permission::FORM),
                        has_form: crate::forms::has_form(&doc),
                        can_edit: writable
                            && !calculated
                            && crate::forms::permissions(&doc)
                                .contains(Permission::MODIFY | Permission::ANNOTATE),
                        signed,
                        can_copy: crate::forms::permissions(&doc).contains(Permission::COPY),
                        can_annotate: writable
                            && crate::forms::permissions(&doc).contains(Permission::ANNOTATE),
                        can_assemble: writable
                            && crate::forms::permissions(&doc).contains(Permission::ASSEMBLE),
                        pages: count as usize,
                        first_page: PageSize::new(bounds.width(), bounds.height()),
                    };
                    Ok((doc, info))
                };
                match load() {
                    Ok((doc, info)) if shared.current(open.document, open.generation) => {
                        shared.ocr_cancel.store(false, Ordering::Release);
                        can_copy = info.can_copy;
                        geometry = vec![None; info.pages];
                        geometry[0] = Some(info.first_page);
                        cursor = 1;
                        document = Some(doc);
                        emit(
                            &shared,
                            &events,
                            Event::Opened {
                                document: document_id,
                                info,
                                elapsed: started.elapsed(),
                            },
                        );
                    }
                    Ok(_) => {}
                    Err(error) => {
                        emit(
                            &shared,
                            &events,
                            Event::Error {
                                document: document_id,
                                error,
                            },
                        );
                    }
                }
            }
        }
        if let Some(command) = desired.file {
            if let FileCommandAction::Inspect { revision, field } = &command.action {
                let result = (|| {
                    if command.document != document_id
                        || *revision != journal.as_ref().map_or(0, |h| h.revision())
                        || journal.as_ref().is_some_and(|h| h.dirty())
                    {
                        return Err(
                            "Save and review your edits before checking a signature.".to_string()
                        );
                    }
                    // Describe the bytes that were opened, not whatever is on disk now.
                    // One snapshot is read, checked against the opened stamp, and
                    // verified; nothing reopens the path after the check.
                    let stamp = source_stamp
                        .as_ref()
                        .ok_or("The original PDF file is unavailable")?;
                    let (current, bytes) =
                        crate::digital_signatures::SourceStamp::read_snapshot_limited(
                            &source_path,
                            crate::digital_signatures::INSPECT_MAX_PDF,
                        )?;
                    if current != *stamp {
                        return Err(
                            "The PDF changed outside PDFree. Reopen it before checking its signature."
                                .to_string(),
                        );
                    }
                    crate::digital_signatures::verify_signature_bytes(
                        &bytes,
                        *field,
                        session_password.as_deref(),
                    )
                })();
                shared.file_busy.store(false, Ordering::Release);
                emit(
                    &shared,
                    &events,
                    match result {
                        Ok(integrity) => Event::SignatureInspected {
                            document: command.document,
                            operation: command.operation,
                            integrity,
                        },
                        Err(message) => Event::FileError {
                            document: command.document,
                            operation: command.operation,
                            message,
                        },
                    },
                );
                continue;
            }
            if let FileCommandAction::Sign { revision, request } = &command.action {
                let result = (|| {
                    if command.document != document_id
                        || *revision != journal.as_ref().map_or(0, |h| h.revision())
                        || journal.as_ref().is_some_and(|h| h.dirty())
                    {
                        return Err("Save and review your edits before signing.".to_string());
                    }
                    let stamp = source_stamp
                        .as_ref()
                        .ok_or("The original PDF file is unavailable")?;
                    crate::digital_signatures::sign(
                        &source_path,
                        session_password.as_deref(),
                        stamp,
                        request,
                        || {
                            shared.current_document(command.document)
                                && !shared.sign_cancel.load(Ordering::Acquire)
                        },
                    )
                })();
                shared.file_busy.store(false, Ordering::Release);
                match result {
                    Ok((path, integrity)) => {
                        emit(
                            &shared,
                            &events,
                            Event::Signed {
                                document: command.document,
                                operation: command.operation,
                                path,
                                integrity,
                            },
                        );
                    }
                    Err(message) => {
                        emit(
                            &shared,
                            &events,
                            Event::FileError {
                                document: command.document,
                                operation: command.operation,
                                message,
                            },
                        );
                    }
                }
                continue;
            }

            if let FileCommandAction::Detect {
                revision,
                generation,
                pages,
                install,
                language,
            } = &command.action
            {
                let result = (|| {
                    let doc = document.as_ref().ok_or("No PDF is open")?;
                    if command.document != document_id
                        || *revision != journal.as_ref().map_or(0, |h| h.revision())
                    {
                        return Err("Document changed before detection started".to_string());
                    }
                    crate::forms::ensure_writable(doc)?;
                    if !crate::forms::permissions(doc)
                        .contains(Permission::COPY | Permission::MODIFY)
                    {
                        return Err(
                            "This PDF does not permit field recognition and creation".into()
                        );
                    }
                    let count = doc.page_count().map_err(|e| e.to_string())? as usize;
                    let mut unique = HashSet::new();
                    if pages.iter().any(|p| *p >= count || !unique.insert(*p)) {
                        return Err("Invalid detection page range".into());
                    }
                    // Cached results describe the source bytes and the exact
                    // OCR runtime/model identity selected for this run. An
                    // edited in-memory revision must always be scanned again.
                    let scan_model =
                        (*revision == 0).then(|| crate::detection_cache::model_identity(language));
                    let scan_generation =
                        disk_cache.as_ref().map_or(0, DiskCache::current_generation);
                    let cached = if *revision == 0 {
                        let key = revision_zero_stamp.as_ref().and_then(|stamp| {
                            cache_language(language).map(|language| {
                                (
                                    stamp.digest(),
                                    language,
                                    scan_model
                                        .as_ref()
                                        .map_or_else(String::new, |model| model.key.clone()),
                                    scan_generation,
                                    scan_model.as_ref().is_some_and(|model| model.persistent),
                                )
                            })
                        });
                        match key {
                            Some(key) => {
                                if let Some(cached) = detection_cache.get(&key) {
                                    cached.clone()
                                } else {
                                    let cached = if pdf_is_encrypted(doc) || !key.4 {
                                        PageResults::new()
                                    } else {
                                        disk_cache
                                            .as_ref()
                                            .map(|disk| disk.with_model(&key.2, key.3))
                                            .as_ref()
                                            .map(|disk| disk.load(&key.0, key.1))
                                            .unwrap_or_default()
                                    };
                                    if !cached.is_empty() {
                                        remember_pages(
                                            &mut detection_cache,
                                            &mut detection_cache_order,
                                            key,
                                            &cached,
                                        );
                                    }
                                    cached
                                }
                            }
                            None => HashMap::new(),
                        }
                    } else {
                        HashMap::new()
                    };
                    Ok::<_, String>((
                        crate::detection::DetectionRun::new(
                            command.document,
                            *revision,
                            command.operation,
                            *generation,
                            pages.clone(),
                            language.clone(),
                        )?
                        .with_cache(cached),
                        scan_model,
                        scan_generation,
                    ))
                })();
                match result {
                    Ok((job, model, generation)) => {
                        detection_install = *install;
                        detection_model = model;
                        detection_cache_generation = generation;
                        detection = Some(job);
                    }
                    Err(message) => {
                        shared.file_busy.store(false, Ordering::Release);
                        emit(
                            &shared,
                            &events,
                            Event::FileError {
                                document: command.document,
                                operation: command.operation,
                                message,
                            },
                        );
                    }
                }
                continue;
            }

            if let FileCommandAction::PageRaster {
                revision,
                page,
                scale_milli,
                rotation,
            } = &command.action
            {
                let current_revision = journal.as_ref().map_or(0, |history| history.revision());
                let result = if command.document != document_id
                    || !shared.current_document(command.document)
                {
                    Err("The document changed before page rasterization started".into())
                } else if *revision != current_revision {
                    Err("Document revision changed".into())
                } else if let Some(doc) = document.as_ref() {
                    crate::page_raster::render_page(doc, *page, *scale_milli, *rotation)
                } else {
                    Err("No PDF is open".into())
                };
                shared.file_busy.store(false, Ordering::Release);
                match result {
                    Ok(pixels) => {
                        emit(
                            &shared,
                            &events,
                            Event::PageRaster {
                                document: command.document,
                                operation: command.operation,
                                revision: current_revision,
                                page: *page,
                                scale_milli: *scale_milli,
                                rotation: *rotation,
                                pixels: Arc::new(pixels),
                            },
                        );
                    }
                    Err(message) => {
                        emit(
                            &shared,
                            &events,
                            Event::FileError {
                                document: command.document,
                                operation: command.operation,
                                message,
                            },
                        );
                    }
                }
                continue;
            }

            let direct_save = matches!(&command.action, FileCommandAction::Save);
            if let FileCommandAction::Edit {
                revision,
                generation,
                command: edit,
            } = &command.action
            {
                let result = if command.document != document_id
                    || !shared.current_document(command.document)
                {
                    Err("The document changed before editing started".into())
                } else if matches!(
                    edit,
                    crate::EditCommand::Form(viewer_core::FormEdit::CreateDetected(_))
                ) && shared.detect_cancel.load(Ordering::Acquire)
                {
                    Err("Field detection cancelled; no fields were created.".into())
                } else if let Some(doc) = document.as_ref() {
                    crate::editing::perform(
                        doc,
                        &mut journal,
                        session_password.as_deref(),
                        *revision,
                        edit,
                        || {
                            shared.current_document(command.document)
                                && (!matches!(
                                    edit,
                                    crate::EditCommand::Form(
                                        viewer_core::FormEdit::CreateDetected(_)
                                    )
                                ) || !shared.detect_cancel.load(Ordering::Acquire))
                        },
                    )
                } else {
                    Err("No PDF is open".into())
                };
                match result {
                    Ok((doc, focus, revision)) => {
                        form_queue.clear();
                        let info = crate::editing::info(&doc).expect("validated edited PDF");
                        content = content.wrapping_add(1);
                        shared.content.store(content, Ordering::Release);
                        shared.generation.store(*generation, Ordering::Release);
                        lists.clear();
                        queue.replace(vec![]);
                        reader = crate::reader::Reader::default();
                        navigation = crate::navigation::Navigation::default();
                        notes_queue.clear();
                        notes_cache.clear();
                        annotation_queue.clear();
                        annotation_cache.clear();
                        geometry = vec![None; info.pages];
                        geometry[0] = Some(info.first_page);
                        cursor = 1;
                        can_copy = info.can_copy;
                        let encrypted = pdf_is_encrypted(&doc);
                        document = Some(doc);
                        shared.file_busy.store(false, Ordering::Release);
                        let h = journal.as_ref().unwrap();
                        let detection_summary = detection_done.take();
                        if let Some((operation, key, fresh)) = pending_detection_cache.take()
                            && detection_summary
                                .as_ref()
                                .is_some_and(|(summary_operation, ..)| {
                                    *summary_operation == operation
                                })
                        {
                            remember_and_store(
                                &mut detection_cache,
                                &mut detection_cache_order,
                                if encrypted { None } else { disk_cache.as_ref() },
                                key,
                                &fresh,
                            );
                        }
                        emit(
                            &shared,
                            &events,
                            Event::Changed {
                                document: document_id,
                                operation: command.operation,
                                revision,
                                generation: *generation,
                                info,
                                dirty: h.dirty(),
                                can_undo: h.can_undo(),
                                can_redo: h.can_redo(),
                                focus_page: focus,
                            },
                        );
                        if let Some((operation, count, review_pages, cached_pages)) =
                            detection_summary
                        {
                            emit(
                                &shared,
                                &events,
                                Event::DetectionDone {
                                    document: document_id,
                                    operation,
                                    count,
                                    review_pages,
                                    cached_pages,
                                },
                            );
                        }
                    }
                    Err(message) => {
                        detection_done = None;
                        pending_detection_cache = None;
                        shared.file_busy.store(false, Ordering::Release);
                        emit(
                            &shared,
                            &events,
                            Event::FileError {
                                document: command.document,
                                operation: command.operation,
                                message,
                            },
                        );
                    }
                }
                continue;
            }
            // Set when a rename has already settled the source stamp from the bytes
            // it opened, so the completion below must not re-read the path.
            let mut stamp_settled = false;
            // Set when a rename resolves to the existing name: nothing is
            // written or moved, so FileDone must report written=false.
            let mut noop_rename = false;
            let result = if command.document != document_id
                || !shared.current_document(command.document)
            {
                Err("The document changed before the file operation started".into())
            } else if let Some(doc) = document.as_ref() {
                // Capture this document's cancel token once; a later open swaps
                // in a fresh token without touching the one held here.
                let output_cancel = shared.output_token();
                let action = match command.action {
                    FileCommandAction::Save => FileCommandAction::RenameAndSave {
                        name: source_path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("")
                            .into(),
                        annotations: vec![],
                    },
                    FileCommandAction::Rename(name) if journal.is_some() => {
                        FileCommandAction::RenameAndSave {
                            name,
                            annotations: vec![],
                        }
                    }
                    action => action,
                };
                match action {
                    FileCommandAction::Save => unreachable!(),
                    FileCommandAction::Edit { .. }
                    | FileCommandAction::Detect { .. }
                    | FileCommandAction::PageRaster { .. }
                    | FileCommandAction::Sign { .. }
                    | FileCommandAction::Inspect { .. } => unreachable!(),
                    FileCommandAction::Extract {
                        revision,
                        target,
                        pages,
                    } => {
                        if revision != journal.as_ref().map_or(0, |h| h.revision()) {
                            Err("Document revision changed".into())
                        } else {
                            crate::editing::extract(
                                doc,
                                &source_path,
                                session_password.as_deref(),
                                &target,
                                &pages,
                                || shared.current_document(command.document),
                                &output_cancel,
                            )
                            .map(|p| (p, FileAction::Extract))
                        }
                    }
                    FileCommandAction::PrintCopy { revision, target } => {
                        if revision != journal.as_ref().map_or(0, |h| h.revision()) {
                            Err("Document revision changed".into())
                        } else {
                            crate::editing::print_copy(
                                doc,
                                &source_path,
                                session_password.as_deref(),
                                &target,
                                || shared.current_document(command.document),
                                &output_cancel,
                            )
                            .map(|p| (p, FileAction::Print))
                        }
                    }
                    FileCommandAction::Split {
                        revision,
                        directory,
                        after,
                    } => {
                        if revision != journal.as_ref().map_or(0, |h| h.revision()) {
                            Err("Document revision changed".into())
                        } else {
                            crate::editing::split(
                                doc,
                                &source_path,
                                session_password.as_deref(),
                                &directory,
                                after,
                                || shared.current_document(command.document),
                                &output_cancel,
                            )
                            .map(|p| (p, FileAction::Split))
                        }
                    }
                    FileCommandAction::SaveAs {
                        target,
                        annotations,
                    } => {
                        let switch = journal.is_some() || annotations.is_empty();
                        let baseline = if switch {
                            crate::editing::serialize(doc).and_then(|bytes| {
                                let initial = if journal.is_none() {
                                    Some(viewer_core::SnapshotHistory::new(bytes.clone())?)
                                } else {
                                    None
                                };
                                Ok((
                                    Some(crate::editing::restore(
                                        &bytes,
                                        session_password.as_deref(),
                                    )?),
                                    initial,
                                ))
                            })
                        } else {
                            Ok((None, None))
                        };
                        match baseline {
                            Err(message)=>Err(message),
                            Ok((baseline,initial))=>{
                            let saved=crate::files::save(
                                doc,
                                &source_path,
                                session_password.as_deref(),
                                &target,
                                if journal.is_some() { &[] } else { &annotations },
                                || shared.current_document(command.document),
                                &output_cancel,
                            );
                            match saved {
                                Err(message)=>Err(message),
                                Ok(path)=>{
                                if switch {
                                    source_path = path.clone();
                                    published_overlay = false;
                                    document = baseline;
                                    // The baseline/history describe the
                                    // pre-save in-memory document, not the
                                    // newly written file, so keep the revision
                                    // zero cache identity unchanged.
                                    if let Some(h) = initial {
                                        journal = Some(h);
                                    }
                                    if let Some(h) = journal.as_mut() {
                                        h.mark_saved();
                                    }
                                }
                                Ok((path, FileAction::SaveAs))
                                }
                            }
                            }
                        }
                    }
                    FileCommandAction::RenameAndSave { ref annotations,.. } if journal.is_some()&&!annotations.is_empty()=>Err("Use native editing commands before saving; external drafts cannot bypass undo history".into()),
                    FileCommandAction::RenameAndSave { name, annotations }
                        if annotations.is_empty()
                            && !journal.as_ref().is_some_and(|h| h.dirty())
                            && !published_overlay
                            && crate::files::renamed_path(&source_path, &name)
                                .is_ok_and(|target| target == source_path) =>
                    {
                        // Nothing to write: the document on screen is already
                        // what this file holds. Writing anyway would replace
                        // whatever another program wrote since the load, for
                        // nothing — and report written=true for bytes that
                        // should never have existed. The overlay flag is part
                        // of "nothing to write": annotations committed by an
                        // earlier publication live only in the file, so an
                        // empty list here is a rewrite that removes them.
                        stamp_settled = true;
                        noop_rename = true;
                        Ok((
                            source_path.clone(),
                            if direct_save {
                                FileAction::Save
                            } else {
                                FileAction::Rename
                            },
                        ))
                    }
                    FileCommandAction::RenameAndSave { name, annotations } => {
                        match crate::files::prepare_rename(
                            doc,
                            &source_path,
                            session_password.as_deref(),
                            &name,
                            &annotations,
                            || shared.current_document(command.document),
                            &output_cancel,
                        ) {
                            Err(e) => Err(e),
                            Ok(prepared) => {
                                while deferred_results.len() < inflight.len()
                                    && !shared.stopping.load(Ordering::Acquire)
                                {
                                    match results.recv_timeout(Duration::from_millis(
                                        crate::constants::CHANNEL_RECV_TIMEOUT_MILLIS,
                                    )) {
                                        Ok(result) => deferred_results.push_back(result),
                                        Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
                                        Err(_) => break,
                                    }
                                }
                                if !shared.current_document(command.document) {
                                    Err("Document changed before rename completed".into())
                                } else if output_cancel.load(Ordering::Acquire) {
                                    // Cancellation wins before the source moves:
                                    // nothing is published and the prepared
                                    // staging file cleans itself up on drop.
                                    Err("File operation cancelled; no output was published.".into())
                                } else {
                                    lists.clear();
                                    drop(document.take());
                                    let (baseline, result) = prepared.commit(&source_path);
                                    document = Some(baseline);
                                    match result {
                                        Ok(path) => {
                                            source_path = path.clone();
                                            published_overlay = !annotations.is_empty();
                                            if let Some(h) = journal.as_mut() {
                                                h.mark_saved();
                                            }
                                            Ok((
                                                path,
                                                if direct_save {
                                                    FileAction::Save
                                                } else {
                                                    FileAction::Rename
                                                },
                                            ))
                                        }
                                        Err(failure) => {
                                            source_path = failure.path;
                                            Err(failure.message)
                                        }
                                    }
                                }
                            }
                        }
                    }
                    FileCommandAction::Rename(name) => {
                        match crate::files::renamed_path(&source_path, &name) {
                            Err(e) => Err(e),
                            Ok(target) if target == source_path => {
                                // Same name: nothing moved, so the loaded stamp still
                                // describes the bytes on screen.
                                stamp_settled = true;
                                noop_rename = true;
                                Ok((source_path.clone(), FileAction::Rename))
                            }
                            Ok(target) => {
                                // Display lists on workers can retain image streams from the
                                // source file. Finish bounded raster work before releasing it.
                                while deferred_results.len() < inflight.len()
                                    && !shared.stopping.load(Ordering::Acquire)
                                {
                                    match results.recv_timeout(Duration::from_millis(
                                        crate::constants::CHANNEL_RECV_TIMEOUT_MILLIS,
                                    )) {
                                        Ok(result) => deferred_results.push_back(result),
                                        Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
                                        Err(_) => break,
                                    }
                                }
                                if !shared.current_document(command.document) {
                                    Err("Document changed before rename completed".into())
                                } else if output_cancel.load(Ordering::Acquire) {
                                    // Cancellation wins before the source moves:
                                    // nothing is published.
                                    Err("File operation cancelled; no output was published.".into())
                                } else {
                                    // Release all page/document handles before Windows moves the open file.
                                    lists.clear();
                                    notes_cache.clear();
                                    document = None;
                                    let moved =
                                        crate::files::move_no_replace(&source_path, &target);
                                    let reopen_path = if moved.is_ok() {
                                        target.clone()
                                    } else {
                                        source_path.clone()
                                    };
                                    let reopened =
                                        reopen_document(&reopen_path, session_password.as_deref());
                                    match reopened {
                                        Ok((doc, stamp)) => {
                                            document = Some(doc);
                                            revision_zero_stamp = stamp.clone();
                                            source_stamp = stamp;
                                            match moved {
                                                Ok(()) => {
                                                    source_path = target.clone();
                                                    stamp_settled = true;
                                                    Ok((target, FileAction::Rename))
                                                }
                                                Err(e)
                                                    if e.kind()
                                                        == std::io::ErrorKind::AlreadyExists =>
                                                {
                                                    Err("That filename already exists. Choose a new name.".into())
                                                }
                                                Err(e) => Err(format!(
                                                    "Could not rename PDF: {e}. Original remains open."
                                                )),
                                            }
                                        }
                                        Err(e) => {
                                            if moved.is_err() {
                                                Err(format!(
                                                    "Rename failed and the original PDF could not be reopened: {e}. File remains at {}. Use Open to recover.",
                                                    source_path.display()
                                                ))
                                            } else {
                                                match crate::files::move_no_replace(
                                                    &target,
                                                    &source_path,
                                                ) {
                                                    Ok(()) => match reopen_document(
                                                        &source_path,
                                                        session_password.as_deref(),
                                                    ) {
                                                        Ok((doc, stamp)) => {
                                                            document = Some(doc);
                                                            revision_zero_stamp = stamp.clone();
                                                            source_stamp = stamp;
                                                            Err(format!(
                                                                "Renamed PDF could not be reopened ({e}); rename was rolled back. Original remains open."
                                                            ))
                                                        }
                                                        Err(rollback_error) => Err(format!(
                                                            "Rename was rolled back but reopening failed: {rollback_error}. File remains at {}. Use Open to recover.",
                                                            source_path.display()
                                                        )),
                                                    },
                                                    Err(rollback_error) => {
                                                        source_path = target;
                                                        Err(format!(
                                                            "Rename succeeded but reopening failed ({e}) and rollback failed ({rollback_error}). File is at {}. Use Open to recover.",
                                                            source_path.display()
                                                        ))
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            } else {
                Err("No PDF is open".into())
            };
            shared.file_busy.store(false, Ordering::Release);
            let event = match result {
                Ok((path, kind)) => {
                    let written = !noop_rename && !matches!(kind, FileAction::Print);
                    // Capture publication metadata first, microseconds after
                    // the write settled inside this thread and before the
                    // full-file read below widens the window: a consumer
                    // reading metadata only after receiving the event would
                    // race an external modification landing in the
                    // event-delivery window and adopt foreign bytes as the
                    // clean baseline.
                    let stamp = if written {
                        std::fs::metadata(&path)
                            .ok()
                            .and_then(|m| m.modified().ok().map(|t| (m.len(), t)))
                    } else {
                        None
                    };
                    if !stamp_settled
                        && matches!(
                            kind,
                            FileAction::Save | FileAction::SaveAs | FileAction::Rename
                        )
                    {
                        source_stamp = crate::digital_signatures::SourceStamp::read_for_inspection(
                            &source_path,
                        )
                        .ok();
                    }
                    Event::FileDone {
                        document: command.document,
                        operation: command.operation,
                        path,
                        kind,
                        written,
                        stamp,
                    }
                }
                Err(message) => Event::FileError {
                    document: command.document,
                    operation: command.operation,
                    message,
                },
            };
            emit(&shared, &events, event);
            if document.is_none() && command.document == document_id {
                emit(
                    &shared,
                    &events,
                    Event::Error {
                        document: document_id,
                        error: EngineError::InvalidDocument(format!(
                            "The PDF at {} could not be reopened. Use Open to recover.",
                            source_path.display()
                        )),
                    },
                );
            }
        }
        if let Some((id, revision, pages)) = desired.annotations
            && id == document_id
            && revision == journal.as_ref().map_or(0, |h| h.revision())
        {
            let pages: Vec<_> = pages
                .into_iter()
                .filter(|p| *p < geometry.len())
                .take(crate::constants::MAX_NOTES_PAGES)
                .collect();
            annotation_cache.retain(|p, _| pages.contains(p));
            annotation_queue = pages.into();
        }
        if let Some((id, pages)) = desired.notes
            && id == document_id
        {
            let pages: Vec<_> = pages
                .into_iter()
                .filter(|p| *p < geometry.len())
                .take(crate::constants::MAX_NOTES_PAGES)
                .collect();
            notes_cache.retain(|p, _| pages.contains(p));
            notes_queue = pages.into();
        }
        if let (Some(job), Some(doc)) = (detection.as_mut(), document.as_ref()) {
            if shared.detect_cancel.load(Ordering::Acquire)
                || job.document != document_id
                || job.revision != journal.as_ref().map_or(0, |h| h.revision())
            {
                job.cancel();
            }
            let previous = job.processed();
            match job.advance(doc) {
                Ok(true) => {
                    let scan_model = detection_model.take();
                    let model_unchanged = scan_model.as_ref().is_some_and(|scan_model| {
                        scan_model == &crate::detection_cache::model_identity(&job.language)
                    });
                    let mut job = detection.take().unwrap();
                    let mut review_pages = job
                        .found
                        .iter()
                        .filter(|f| f.spec.review)
                        .map(|f| f.spec.page)
                        .collect::<Vec<_>>();
                    review_pages.sort_unstable();
                    review_pages.dedup();
                    let count = job.found.len();
                    let cached_pages = job.cached_pages;
                    let cache_pages = if job.revision == 0 && model_unchanged {
                        revision_zero_stamp.as_ref().and_then(|stamp| {
                            cache_language(&job.language).map(|language| {
                                (
                                    (
                                        stamp.digest(),
                                        language,
                                        scan_model
                                            .as_ref()
                                            .map_or_else(String::new, |model| model.key.clone()),
                                        detection_cache_generation,
                                        scan_model.as_ref().is_some_and(|model| model.persistent),
                                    ),
                                    job.take_cacheable_fresh(),
                                )
                            })
                        })
                    } else {
                        None
                    };
                    emit(
                        &shared,
                        &events,
                        Event::DetectionCandidates {
                            document: job.document,
                            operation: job.operation,
                            revision: job.revision,
                            generation: job.generation,
                            candidates: Arc::new(job.found.clone()),
                        },
                    );
                    if count == 0 || !detection_install {
                        if let Some((key, fresh)) = cache_pages {
                            remember_and_store(
                                &mut detection_cache,
                                &mut detection_cache_order,
                                if pdf_is_encrypted(doc) {
                                    None
                                } else {
                                    disk_cache.as_ref()
                                },
                                key,
                                &fresh,
                            );
                        }
                        shared.file_busy.store(false, Ordering::Release);
                        emit(
                            &shared,
                            &events,
                            Event::DetectionDone {
                                document: job.document,
                                operation: job.operation,
                                count,
                                review_pages,
                                cached_pages,
                            },
                        );
                    } else {
                        if let Some((key, fresh)) = cache_pages {
                            pending_detection_cache = Some((job.operation, key, fresh));
                        }
                        detection_done = Some((job.operation, count, review_pages, cached_pages));
                        shared.desired.lock().unwrap().file = Some(crate::FileCommand {
                            document: job.document,
                            operation: job.operation,
                            action: FileCommandAction::Edit {
                                revision: job.revision,
                                generation: job.generation,
                                command: crate::EditCommand::Form(
                                    viewer_core::FormEdit::CreateDetected(std::mem::take(
                                        &mut job.found,
                                    )),
                                ),
                            },
                        });
                    }
                }
                Ok(false) => {
                    if job.processed() != previous {
                        emit(
                            &shared,
                            &events,
                            Event::DetectionProgress {
                                document: job.document,
                                operation: job.operation,
                                processed: job.processed(),
                                total: job.total,
                            },
                        );
                    }
                }
                Err(message) => {
                    let scan_model = detection_model.take();
                    let model_unchanged = scan_model.as_ref().is_some_and(|scan_model| {
                        scan_model == &crate::detection_cache::model_identity(&job.language)
                    });
                    let job = detection.take().unwrap();
                    // Completed pages remain useful when a later page fails or
                    // the user cancels. They are still only for revision 0 and
                    // only when one OCR runtime produced the whole run.
                    if job.revision == 0
                        && model_unchanged
                        && let Some(stamp) = revision_zero_stamp.as_ref()
                        && let Some(language) = cache_language(&job.language)
                    {
                        remember_and_store(
                            &mut detection_cache,
                            &mut detection_cache_order,
                            if pdf_is_encrypted(doc) {
                                None
                            } else {
                                disk_cache.as_ref()
                            },
                            (
                                stamp.digest(),
                                language,
                                scan_model
                                    .as_ref()
                                    .map_or_else(String::new, |model| model.key.clone()),
                                detection_cache_generation,
                                scan_model.as_ref().is_some_and(|model| model.persistent),
                            ),
                            &job.cacheable_fresh(),
                        );
                    }
                    shared.file_busy.store(false, Ordering::Release);
                    emit(
                        &shared,
                        &events,
                        Event::FileError {
                            document: job.document,
                            operation: job.operation,
                            message,
                        },
                    );
                }
            }
        }
        let revision = journal.as_ref().map_or(0, |h| h.revision());
        if let Some((id, rev, pages)) = desired.forms
            && id == document_id
            && rev == revision
        {
            form_queue = pages.into_iter().filter(|p| *p < geometry.len()).collect();
        }
        if let Some((id, rev)) = pending_review.take()
            && document.is_some()
            && id == document_id
            && rev == journal.as_ref().map_or(0, |h| h.revision())
        {
            review_scan = Some(ReviewScan {
                document: id,
                revision: rev,
                next_page: 0,
                count: 0,
                catalog: Vec::new(),
                catalog_truncated: false,
                pages: Vec::new(),
                failed: false,
            });
        }
        if let Some((id, rev)) = pending_check.take()
            && document.is_some()
            && id == document_id
        {
            if rev == journal.as_ref().map_or(0, |h| h.revision()) {
                check_scan = Some(CheckScan {
                    document: id,
                    revision: rev,
                    next_page: 0,
                    issues: Vec::new(),
                    issue_fields: HashSet::new(),
                    failed: false,
                    truncated: false,
                });
            } else {
                emit(&shared, &events, stale_issues_event(id, rev, 0));
            }
        }
        if let Some((id, rev, mode)) = pending_values.take()
            && document.is_some()
            && id == document_id
        {
            if rev == journal.as_ref().map_or(0, |h| h.revision()) {
                values_scan = Some(ValuesScan {
                    document: id,
                    revision: rev,
                    mode,
                    next_page: 0,
                    fields: Vec::new(),
                    field_ids: HashSet::new(),
                    emitted_items: 0,
                    export_radio_groups: HashSet::new(),
                    failed: false,
                    truncated: false,
                });
            } else {
                stale_values(&shared, &events, id, rev);
            }
        }
        if let Some((id, rev)) = desired.outlines
            && id == document_id
            && rev == revision
        {
            navigation.request_outlines();
        }
        if let Some((id, rev, pages)) = desired.links
            && id == document_id
            && rev == revision
        {
            navigation.request_links(pages, geometry.len());
        }
        if let Some((id, page)) = desired.reading_text
            && id == document_id
            && page < geometry.len()
        {
            reader.reading_text(page);
        }
        if let Some((id, pages)) = desired.text
            && id == document_id
        {
            reader.text_pages(pages, geometry.len());
        }
        if let Some((id, pages)) = desired.thumbnails
            && id == document_id
        {
            reader.thumbnails(pages, geometry.len());
        }
        if let Some((id, search, query)) = desired.search
            && id == document_id
        {
            shared.ocr_cancel.store(false, Ordering::Release);
            reader.search(search, query);
        }
        if let Some(view) = desired.view
            && view.document == document_id
            && shared.current(view.document, view.generation)
        {
            lists.retain(|page, _| view.resident.contains(page));
            queue.replace(
                view.requests
                    .into_iter()
                    .filter(|r| !inflight.contains(&(r.key, r.generation, false, content)))
                    .collect(),
            );
        }
        while let Some(result) = deferred_results
            .pop_front()
            .or_else(|| results.try_recv().ok())
        {
            inflight.remove(&(
                result.request.key,
                result.request.generation,
                result.thumbnail,
                result.content,
            ));
            if !shared.current_content(result.request.key.document, result.content) {
                continue;
            }
            if result.thumbnail {
                if shared.current_document(result.request.key.document)
                    && reader.thumbnail_wanted(result.request.key.page)
                {
                    match result.pixels {
                        Some(Ok(pixels)) => {
                            let Some(pixels) =
                                reader.thumbnail_finished(result.request.key, pixels)
                            else {
                                continue;
                            };
                            emit(
                                &shared,
                                &events,
                                Event::Thumbnail {
                                    key: result.request.key,
                                    pixels,
                                    elapsed: result.elapsed,
                                },
                            );
                        }
                        Some(Err(error)) => {
                            emit(
                                &shared,
                                &events,
                                Event::ReaderError {
                                    document: document_id,
                                    operation: "thumbnail",
                                    page: Some(result.request.key.page),
                                    message: error.to_string(),
                                },
                            );
                        }
                        None => {}
                    }
                }
                continue;
            }
            if !shared.current(result.request.key.document, result.request.generation) {
                continue;
            }
            match result.pixels {
                Some(Ok(pixels)) => {
                    emit(
                        &shared,
                        &events,
                        Event::Tile {
                            key: result.request.key,
                            generation: result.request.generation,
                            pixels: Arc::new(pixels),
                            elapsed: result.elapsed,
                        },
                    );
                }
                Some(Err(error)) => {
                    emit(
                        &shared,
                        &events,
                        Event::Error {
                            document: document_id,
                            error,
                        },
                    );
                }
                None => {}
            }
        }
        if let Some(doc) = &document {
            // Render the same in-memory revision used by editing and reading.
            let backend: &dyn DocumentBackend = doc;
            if let Some(page) = form_queue.pop_front() {
                match crate::forms::page(doc, page) {
                    Ok(fields) => {
                        emit(
                            &shared,
                            &events,
                            Event::Forms {
                                document: document_id,
                                revision: journal.as_ref().map_or(0, |h| h.revision()),
                                page,
                                fields,
                            },
                        );
                    }
                    Err(message) => {
                        emit(
                            &shared,
                            &events,
                            Event::ReaderError {
                                document: document_id,
                                operation: "forms",
                                page: Some(page),
                                message,
                            },
                        );
                    }
                }
            }
            if let Some(mut scan) = values_scan.take() {
                let current = journal.as_ref().map_or(0, |h| h.revision());
                if scan.document != document_id || scan.revision != current {
                    stale_values(&shared, &events, scan.document, scan.revision);
                } else if scan.truncated || scan.next_page >= geometry.len() {
                    emit(
                        &shared,
                        &events,
                        Event::FormValues {
                            document: scan.document,
                            revision: scan.revision,
                            fields: scan.fields,
                            complete: !scan.failed,
                            truncated: scan.truncated,
                        },
                    );
                } else {
                    let page = scan.next_page;
                    scan.next_page += 1;
                    match crate::forms::page(doc, page) {
                        Ok(fields) => append_value_fields(&mut scan, fields),
                        // An unreadable page makes the list a lower bound; say so.
                        Err(_) => scan.failed = true,
                    }
                    values_scan = Some(scan);
                }
            }
            if let Some(mut scan) = check_scan.take() {
                let current = journal.as_ref().map_or(0, |h| h.revision());
                if let Some(event) =
                    check_scan_event(doc, &mut scan, document_id, current, geometry.len())
                {
                    emit(&shared, &events, event);
                } else {
                    check_scan = Some(scan);
                }
            }
            if let Some(mut scan) = review_scan.take() {
                let current = journal.as_ref().map_or(0, |h| h.revision());
                if scan.document != document_id || scan.revision != current {
                    // An edit or another document superseded this scan; the UI asks again.
                } else if scan.next_page < geometry.len() {
                    let page = scan.next_page;
                    scan.next_page += 1;
                    match crate::forms::page(doc, page) {
                        Ok(fields) => {
                            scan.count += fields.iter().filter(|f| f.spec.review).count();
                            let remaining = crate::constants::MAX_SHEET_FIELDS
                                .saturating_sub(scan.catalog.len());
                            if fields.len() > remaining {
                                scan.catalog_truncated = true;
                            } else {
                                scan.pages.push(page);
                                scan.catalog.extend(fields);
                            }
                        }
                        // An unreadable page (for example one over the widget limit) makes
                        // the total a lower bound; report that instead of an exact count.
                        Err(_) => scan.failed = true,
                    }
                    review_scan = Some(scan);
                } else {
                    emit(
                        &shared,
                        &events,
                        Event::ReviewCount {
                            document: scan.document,
                            revision: scan.revision,
                            count: scan.count,
                            catalog: scan.catalog,
                            complete: !scan.failed,
                            truncated: scan.catalog_truncated,
                            pages: scan.pages,
                        },
                    );
                }
            }
            if let Some(page) = annotation_queue.pop_front() {
                let result = annotation_cache
                    .get(&page)
                    .cloned()
                    .map(Ok)
                    .unwrap_or_else(|| crate::editing::annotations(doc, page));
                match result {
                    Ok((annotations, truncated, unsupported)) => {
                        annotation_cache
                            .insert(page, (annotations.clone(), truncated, unsupported));
                        emit(
                            &shared,
                            &events,
                            Event::Annotations {
                                document: document_id,
                                revision: journal.as_ref().map_or(0, |h| h.revision()),
                                page,
                                annotations,
                                truncated,
                                unsupported,
                            },
                        );
                    }
                    Err(message) => {
                        emit(
                            &shared,
                            &events,
                            Event::ReaderError {
                                document: document_id,
                                operation: "annotations",
                                page: Some(page),
                                message,
                            },
                        );
                    }
                }
            }
            if let Some(page) = notes_queue.pop_front() {
                let result = notes_cache
                    .get(&page)
                    .cloned()
                    .map(Ok)
                    .unwrap_or_else(|| crate::files::notes(doc, page));
                match result {
                    Ok((notes, truncated)) => {
                        notes_cache.insert(page, (notes.clone(), truncated));
                        emit(
                            &shared,
                            &events,
                            Event::Notes {
                                document: document_id,
                                page,
                                notes,
                                truncated,
                            },
                        );
                    }
                    Err(message) => {
                        emit(
                            &shared,
                            &events,
                            Event::ReaderError {
                                document: document_id,
                                operation: "notes",
                                page: Some(page),
                                message,
                            },
                        );
                    }
                }
            }
            while inflight.len() < workers {
                let Some(request) = queue.pop() else {
                    break;
                };
                if !shared.current(request.key.document, request.generation) {
                    continue;
                }
                let page = request.key.page;
                if page >= geometry.len() {
                    continue;
                }
                if let std::collections::hash_map::Entry::Vacant(entry) = lists.entry(page) {
                    let started = Instant::now();
                    let result = backend.load_render_page(page as i32).and_then(|page| {
                        let size = page.bounds()?;
                        let list = page.to_display_list(true)?;
                        Ok((size, list))
                    });
                    match result {
                        Ok((size, list)) => {
                            if geometry[page] != Some(size) {
                                geometry[page] = Some(size);
                                emit(
                                    &shared,
                                    &events,
                                    Event::Geometry {
                                        document: document_id,
                                        pages: vec![(page, size)],
                                    },
                                );
                            }
                            entry.insert(Arc::from(list));
                            emit(
                                &shared,
                                &events,
                                Event::DisplayListReady {
                                    document: document_id,
                                    page,
                                    elapsed: started.elapsed(),
                                },
                            );
                        }
                        Err(error) => {
                            emit(
                                &shared,
                                &events,
                                Event::Error {
                                    document: document_id,
                                    error: EngineError::Render(error.to_string()),
                                },
                            );
                            continue;
                        }
                    }
                }
                if let Some(list) = lists.get(&page) {
                    inflight.insert((request.key, request.generation, false, content));
                    if jobs
                        .send(Job {
                            content,
                            thumbnail: false,
                            request,
                            list: list.clone(),
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            }
            if queue.is_empty()
                && inflight.len() < workers
                && let Some(page) = reader.next_thumbnail()
            {
                if let Some((key, pixels)) = reader.cached_thumbnail(page) {
                    emit(
                        &shared,
                        &events,
                        Event::Thumbnail {
                            key,
                            pixels,
                            elapsed: Duration::ZERO,
                        },
                    );
                    continue;
                }
                let result = backend
                    .load_render_page(page as i32)
                    .and_then(|page_handle| {
                        let bounds = page_handle.bounds()?;
                        let scale = (crate::constants::THUMBNAIL_WIDTH_SCALE / bounds.width)
                            .min(crate::constants::THUMBNAIL_HEIGHT_SCALE / bounds.height)
                            .min(crate::constants::THUMBNAIL_SCALE_MIN);
                        let scale_milli = (scale * crate::constants::SCALE_MILLI_FACTOR)
                            .floor()
                            .max(crate::constants::THUMBNAIL_SCALE_MIN)
                            as u32;
                        let scale = scale_milli as f32 / crate::constants::SCALE_MILLI_FACTOR;
                        let key = viewer_core::TileKey {
                            document: document_id,
                            page,
                            scale_milli,
                            rotation: 0,
                            x: 0,
                            y: 0,
                            width: (bounds.width * scale).ceil().clamp(
                                crate::constants::THUMBNAIL_SCALE_MIN,
                                crate::constants::THUMBNAIL_WIDTH_MAX,
                            ) as u32,
                            height: (bounds.height * scale).ceil().clamp(
                                crate::constants::THUMBNAIL_SCALE_MIN,
                                crate::constants::THUMBNAIL_HEIGHT_MAX,
                            ) as u32,
                        };
                        Ok((key, page_handle.to_display_list(true)?))
                    });
                match result {
                    Ok((key, list)) => {
                        let request = RenderRequest {
                            key,
                            generation: 0,
                            priority: crate::constants::THUMBNAIL_PRIORITY,
                        };
                        inflight.insert((key, 0, true, content));
                        let _ = jobs.send(Job {
                            content,
                            request,
                            list: Arc::from(list),
                            thumbnail: true,
                        });
                    }
                    Err(error) => {
                        emit(
                            &shared,
                            &events,
                            Event::ReaderError {
                                document: document_id,
                                operation: "thumbnail",
                                page: Some(page),
                                message: error.to_string(),
                            },
                        );
                    }
                }
            }
            if let Some(event) = navigation.tick(
                doc,
                document_id,
                journal.as_ref().map_or(0, |h| h.revision()),
                &shared,
            ) {
                emit(&shared, &events, event);
            }
            if let Some(event) = reader.tick(doc, document_id, geometry.len(), can_copy, &shared) {
                emit(&shared, &events, event);
            }
            // One page per iteration bounds background work between user commands.
            while cursor < geometry.len() && geometry[cursor].is_some() {
                cursor += 1;
            }
            if cursor < geometry.len() && queue.is_empty() {
                if let Ok(bounds) = doc.load_page(cursor as i32).and_then(|p| p.bounds()) {
                    let size = PageSize::new(bounds.width(), bounds.height());
                    geometry[cursor] = Some(size);
                    emit(
                        &shared,
                        &events,
                        Event::Geometry {
                            document: document_id,
                            pages: vec![(cursor, size)],
                        },
                    );
                }
                cursor += 1;
            }
        }
        // Keep scanning without sleeping while a page scan is in progress.
        if review_scan.is_none() && check_scan.is_none() && values_scan.is_none() {
            let _ = wake.recv_timeout(Duration::from_millis(
                crate::constants::WAKE_RECV_TIMEOUT_MILLIS,
            ));
        }
    }
    drop(jobs);
    // Dropping the receiver releases workers even if shutdown finds completed tiles queued.
    drop(results);
    for worker in threads {
        let _ = worker.join();
    }
    drop(lists);
    drop(document);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cache_key(byte: u8) -> DetectionCacheKey {
        ([byte; 32], "eng", "test-model".into(), 0, true)
    }

    fn cached_field(page: usize) -> viewer_core::DetectedField {
        let rect = viewer_core::TextRect {
            left: 10.,
            top: 20.,
            right: 110.,
            bottom: 40.,
        };
        viewer_core::DetectedField {
            spec: viewer_core::FieldSpec {
                page,
                name: format!("field_{page}"),
                label: "x".repeat(4096),
                kind: viewer_core::FieldKind::Text,
                rect,
                required: false,
                read_only: false,
                options: vec!["One".into()],
                group: String::new(),
                review: false,
                date_format: "YYYY-MM-DD".into(),
                number_format: "1,234.56".into(),
                currency: "USD".into(),
                decimals: 2,
            },
            confidence: viewer_core::DetectionConfidence {
                score: 0.5,
                origin: rect,
            },
        }
    }

    #[test]
    fn large_source_keeps_all_pages_and_the_memory_limit_evicts_old_pages() {
        let key = cache_key(2);
        let mut cache = DetectionCache::new();
        let mut order = std::collections::VecDeque::new();
        let large = (0..1_000).map(|page| (page, Vec::new())).collect();
        remember_pages(&mut cache, &mut order, key.clone(), &large);
        let pages = cache.get(&key).expect("cached source");
        assert_eq!(pages.len(), 1_000, "a 1,000-page source must stay cached");
        assert!(pages.contains_key(&999));

        // The byte budget, not the page cap, must bound a source that cannot
        // fit. The newest pages stay, so a later run scans the least data.
        let mut cache = DetectionCache::new();
        let mut order = std::collections::VecDeque::new();
        let dense = (0..1_000)
            .map(|page| (page, vec![cached_field(page), cached_field(page)]))
            .collect::<PageResults>();
        let limit = crate::constants::DETECTION_CACHE_FILE_BYTES as usize;
        let before = dense
            .values()
            .map(|fields| estimated_page_bytes(fields))
            .sum::<usize>();
        assert!(before > limit, "the test source must exceed the limit");
        remember_pages(&mut cache, &mut order, key.clone(), &dense);
        let pages = cache.get(&key).expect("cached source");
        assert!(pages.len() < 1_000, "the memory limit must remove pages");
        assert!(!pages.contains_key(&0), "the oldest pages must go first");
        assert!(pages.contains_key(&999), "the newest pages must stay");
        assert!(
            pages
                .values()
                .map(|fields| estimated_page_bytes(fields))
                .sum::<usize>()
                <= limit
        );
    }

    #[test]
    fn an_empty_scan_does_not_create_a_cache_entry() {
        let key = cache_key(3);
        let mut cache = DetectionCache::new();
        let mut order = std::collections::VecDeque::new();
        remember_and_store(
            &mut cache,
            &mut order,
            None,
            key.clone(),
            &PageResults::new(),
        );
        assert!(!cache.contains_key(&key));
        assert!(order.is_empty());
    }

    #[test]
    fn memory_only_cache_results_are_still_reused() {
        let key = cache_key(5);
        let mut cache = DetectionCache::new();
        let mut order = std::collections::VecDeque::new();
        let fresh = PageResults::from([(0, Vec::new())]);
        remember_and_store(&mut cache, &mut order, None, key.clone(), &fresh);
        assert!(
            cache.get(&key).is_some_and(|pages| pages.contains_key(&0)),
            "encrypted documents use memory-only caching rather than no caching"
        );
    }

    #[test]
    fn an_unidentified_runtime_is_memory_only() {
        let mut key = cache_key(6);
        key.4 = false;
        let dir = std::env::temp_dir().join(format!(
            "pdfree-volatile-cache-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |time| time.as_nanos())
        ));
        let disk = DiskCache::new(dir.clone());
        let mut cache = DetectionCache::new();
        let mut order = std::collections::VecDeque::new();
        let fresh = PageResults::from([(0, Vec::new())]);
        remember_and_store(&mut cache, &mut order, Some(&disk), key.clone(), &fresh);
        assert!(
            cache.get(&key).is_some_and(|pages| pages.contains_key(&0)),
            "an unidentified runtime can still use the session memory cache"
        );
        let disk_files = std::fs::read_dir(&dir).map_or(0, |entries| {
            entries
                .flatten()
                .filter(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .starts_with("pdfree-detection-v")
                })
                .count()
        });
        assert_eq!(disk_files, 0, "an unidentified runtime must not persist");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_page_cap_applies_after_merging_new_pages() {
        let key = cache_key(4);
        let mut cache = DetectionCache::new();
        let mut order = std::collections::VecDeque::new();
        let cap = crate::constants::DETECTION_CACHE_PAGES;
        let high = (1..=cap).map(|page| (page, Vec::new())).collect();
        remember_pages(&mut cache, &mut order, key.clone(), &high);
        let low = std::collections::HashMap::from([(0, Vec::new())]);
        remember_pages(&mut cache, &mut order, key.clone(), &low);
        let pages = cache.get(&key).expect("cached source");
        assert_eq!(pages.len(), cap);
        assert!(
            !pages.contains_key(&0),
            "a new low page must not evict the retained high-page tail"
        );
        assert!(pages.contains_key(&1));
        assert!(pages.contains_key(&cap));
    }

    #[test]
    fn encryption_detection_is_conservative() {
        use mupdf::pdf::{Encryption, PdfWriteOptions};

        let mut plain = PdfDocument::new();
        plain.new_page((500., 500.)).unwrap();
        assert!(!pdf_is_encrypted(&plain));
        let mut options = PdfWriteOptions::default();
        options
            .set_encryption(Encryption::Aes256)
            .set_owner_password("owner")
            .set_user_password("reader");
        let mut bytes = vec![];
        plain.write_to_with_options(&mut bytes, options).unwrap();
        let encrypted = PdfDocument::from_bytes(&bytes).unwrap();
        assert!(pdf_is_encrypted(&encrypted));
    }

    #[test]
    fn a_scan_at_an_old_revision_reports_stale_progress_without_reading_more_pages() {
        let doc = PdfDocument::new();
        let mut scan = CheckScan {
            document: 7,
            revision: 3,
            next_page: 2,
            issues: Vec::new(),
            issue_fields: HashSet::new(),
            failed: false,
            truncated: false,
        };
        let event = check_scan_event(&doc, &mut scan, 7, 4, 10).expect("stale event");
        match event {
            Event::FormIssues {
                document,
                revision,
                issues,
                scanned,
                complete,
                truncated,
            } => {
                assert_eq!(document, 7);
                assert_eq!(revision, 3);
                assert!(issues.is_empty());
                assert_eq!(scanned, 2);
                assert!(!complete);
                assert!(!truncated);
            }
            _ => panic!("expected stale form issues"),
        }
        assert_eq!(scan.next_page, 2, "a stale scan must not read another page");
    }
}

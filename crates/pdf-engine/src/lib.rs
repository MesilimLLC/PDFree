//! MuPDF ownership and background rendering boundary.
mod backend;
mod constants;
mod coordinator;
mod detection;
mod detection_cache;
mod digital_signatures;
mod editing;
mod files;
mod forms;
mod ocr_text;
mod signature_cert;
mod visual_signatures;
pub use digital_signatures::{
    SecretPassword, SignatureDetails, SignatureIntegrity, SigningDetails, SigningRequest,
    verify_signature,
};
pub use ocr_text::{write_searchable_copy, write_searchable_copy_with_cancel};
pub use signature_cert::CertificateInfo;
mod navigation;
mod page_raster;
mod raster;
mod reader;

use crossbeam_channel::{Receiver, Sender, bounded};
use std::{
    fmt,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, SystemTime},
};
use viewer_core::{Annotation, PageSize, PageText, PixelTile, RenderRequest, SearchHit, TileKey};

pub const NATIVE_STORE_LIMIT_MIB: usize = 256;

/// Maximum fields accepted by one ConfirmAll or DeleteMany edit.
pub const MAX_FORM_BATCH_FIELDS: usize = constants::MAX_SHEET_FIELDS;

/// Maximum active form pages in the reader layout.
pub const MAX_ACTIVE_FORM_PAGES: usize = constants::MAX_ACTIVE_FORM_PAGES;

/// Maximum form pages accepted by one page request. This leaves room for a
/// pending browser target and the review page beside the active layout.
pub const MAX_FORM_PAGES: usize = constants::MAX_FORM_PAGES;

#[derive(Clone, Debug)]
pub struct DocumentInfo {
    pub can_form: bool,
    /// The catalog has an AcroForm, even if its field tree is damaged.
    pub has_form: bool,
    pub can_edit: bool,
    pub signed: bool,
    pub pages: usize,
    pub first_page: PageSize,
    pub can_copy: bool,
    pub can_annotate: bool,
    pub can_assemble: bool,
}

#[derive(Clone, Debug)]
pub enum EditCommand {
    Form(viewer_core::FormEdit),
    Batch(Vec<EditCommand>),
    Add(Annotation),
    UpdateNote {
        page: usize,
        ordinal: usize,
        text: String,
    },
    Color {
        page: usize,
        ordinal: usize,
        rgb: [f32; 3],
    },
    DeleteAnnotation {
        page: usize,
        ordinal: usize,
    },
    Rotate {
        pages: Vec<usize>,
        degrees: i32,
    },
    Move {
        page: usize,
        to: usize,
    },
    DeletePages {
        pages: Vec<usize>,
    },
    Insert {
        paths: Vec<PathBuf>,
        at: usize,
    },
    Append {
        paths: Vec<PathBuf>,
    },
    Blank {
        at: usize,
    },
    Undo,
    Redo,
}
#[derive(Clone, Debug)]
pub struct NativeAnnotation {
    pub ordinal: usize,
    pub annotation: Annotation,
    pub rgb: [f32; 3],
    pub opacity: f32,
    pub editable: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FileAction {
    SaveAs,
    Rename,
    Save,
    Extract,
    Split,
    Print,
}
struct FileCommand {
    document: u64,
    operation: u64,
    action: FileCommandAction,
}
enum FileCommandAction {
    /// Read-only: verify one signature field of the open, saved file.
    Inspect {
        revision: u64,
        field: i32,
    },
    Sign {
        revision: u64,
        request: SigningRequest,
    },
    Detect {
        revision: u64,
        generation: u64,
        pages: Vec<usize>,
        install: bool,
        language: String,
    },
    PageRaster {
        revision: u64,
        page: usize,
        scale_milli: u32,
        rotation: u16,
    },
    Edit {
        revision: u64,
        generation: u64,
        command: EditCommand,
    },
    Save,
    Extract {
        revision: u64,
        target: PathBuf,
        pages: Vec<usize>,
    },
    PrintCopy {
        revision: u64,
        target: PathBuf,
    },
    Split {
        revision: u64,
        directory: PathBuf,
        after: usize,
    },
    SaveAs {
        target: PathBuf,
        annotations: Vec<Annotation>,
    },
    Rename(String),
    RenameAndSave {
        name: String,
        annotations: Vec<Annotation>,
    },
}

#[derive(Clone, Debug)]
pub enum EngineError {
    PasswordRequired,
    PasswordRejected,
    InvalidDocument(String),
    Render(String),
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PasswordRequired => f.write_str("This PDF requires a password."),
            Self::PasswordRejected => f.write_str("The password was not accepted. Try again."),
            Self::InvalidDocument(s) => write!(f, "Could not open PDF: {s}"),
            Self::Render(s) => write!(f, "Could not render page: {s}"),
        }
    }
}
impl std::error::Error for EngineError {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FormValuesMode {
    /// Rows the values-file writer would emit.
    Export,
    /// All rows the values-file importer may diagnose, including locked ones.
    Import,
    /// Every widget, including signatures, passwords, and radio members.
    Layout,
}
#[derive(Debug)]
pub enum Event {
    SignatureInspected {
        document: u64,
        operation: u64,
        integrity: SignatureIntegrity,
    },
    Signed {
        document: u64,
        operation: u64,
        path: PathBuf,
        integrity: SignatureIntegrity,
    },
    DetectionProgress {
        document: u64,
        operation: u64,
        processed: usize,
        total: usize,
    },
    DetectionCandidates {
        document: u64,
        operation: u64,
        revision: u64,
        generation: u64,
        candidates: Arc<Vec<viewer_core::DetectedField>>,
    },
    DetectionDone {
        document: u64,
        operation: u64,
        count: usize,
        review_pages: Vec<usize>,
        /// Pages answered from unchanged-file cache instead of a new scan.
        cached_pages: usize,
    },
    /// The session and disk detection caches were cleared.
    DetectionCacheCleared {
        files: usize,
        bytes: u64,
        /// Why some files could not be removed, if any.
        error: Option<String>,
    },
    Forms {
        document: u64,
        revision: u64,
        page: usize,
        fields: Vec<viewer_core::FormField>,
    },
    ReviewCount {
        document: u64,
        revision: u64,
        count: usize,
        /// Fields for the form-panel field browser, in document order.
        catalog: Vec<viewer_core::FormField>,
        /// False when a page could not be read, so `count` and `catalog` are
        /// only a lower bound.
        complete: bool,
        /// True when the field catalog exceeded its bounded size.
        truncated: bool,
        /// Pages whose complete field list is represented in `catalog`.
        /// Catalog entries from other pages are only partial.
        pages: Vec<usize>,
    },
    /// Every fillable field of the document, for the values file.
    FormValues {
        document: u64,
        revision: u64,
        fields: Vec<viewer_core::FormField>,
        /// False when a page could not be read, so fields may be missing.
        complete: bool,
        /// True when the field limit stopped the scan.
        truncated: bool,
    },
    FormIssues {
        document: u64,
        revision: u64,
        issues: Vec<viewer_core::FormIssue>,
        /// Number of pages the check read.
        scanned: usize,
        /// False when a page could not be read, so problems may be missing.
        complete: bool,
        /// True when the scan stopped at the issue limit.
        truncated: bool,
    },
    Outlines {
        document: u64,
        revision: u64,
        entries: Vec<viewer_core::OutlineEntry>,
        truncated: bool,
    },
    Links {
        document: u64,
        revision: u64,
        page: usize,
        links: Vec<viewer_core::PageLink>,
        truncated: bool,
    },
    Changed {
        document: u64,
        operation: u64,
        revision: u64,
        generation: u64,
        info: DocumentInfo,
        dirty: bool,
        can_undo: bool,
        can_redo: bool,
        /// Page to show after the change. None for undo and redo and for
        /// form edits, which keep the current view.
        focus_page: Option<usize>,
    },
    Annotations {
        document: u64,
        revision: u64,
        page: usize,
        annotations: Vec<NativeAnnotation>,
        truncated: bool,
        unsupported: usize,
    },
    PageRaster {
        document: u64,
        operation: u64,
        revision: u64,
        page: usize,
        scale_milli: u32,
        rotation: u16,
        pixels: Arc<PixelTile>,
    },
    FileDone {
        document: u64,
        operation: u64,
        path: PathBuf,
        kind: FileAction,
        /// Whether the operation published document bytes at `path`. False for
        /// printing (the copy is transient) and for a rename that resolved to
        /// the existing name, where nothing moved and the previously recorded
        /// stamp still describes the bytes.
        written: bool,
        /// The written file's length and modification time, captured by the
        /// engine immediately after publication. Consumers must adopt this
        /// stamp rather than re-reading metadata themselves: the file can be
        /// modified by another process in the window between publication and
        /// the consumer receiving this event, and a re-read would then adopt
        /// foreign bytes as the clean baseline.
        stamp: Option<(u64, SystemTime)>,
    },
    FileError {
        document: u64,
        operation: u64,
        message: String,
    },
    Notes {
        document: u64,
        page: usize,
        notes: Vec<Annotation>,
        truncated: bool,
    },
    Text {
        document: u64,
        page: usize,
        text: Arc<PageText>,
    },
    SearchPage {
        document: u64,
        search: u64,
        page: usize,
        hits: Vec<SearchHit>,
        scanned: usize,
        total: usize,
        done: bool,
        truncated: bool,
        errors: usize,
    },
    Thumbnail {
        key: TileKey,
        pixels: Arc<PixelTile>,
        elapsed: Duration,
    },
    ReaderError {
        document: u64,
        operation: &'static str,
        page: Option<usize>,
        message: String,
    },
    Opened {
        document: u64,
        info: DocumentInfo,
        elapsed: Duration,
    },
    Geometry {
        document: u64,
        pages: Vec<(usize, PageSize)>,
    },
    DisplayListReady {
        document: u64,
        page: usize,
        elapsed: Duration,
    },
    Tile {
        key: TileKey,
        generation: u64,
        pixels: Arc<PixelTile>,
        elapsed: Duration,
    },
    Error {
        document: u64,
        error: EngineError,
    },
}

struct Open {
    document: u64,
    generation: u64,
    path: Option<PathBuf>,
    password: Option<String>,
}
struct View {
    document: u64,
    generation: u64,
    requests: Vec<RenderRequest>,
    resident: Vec<usize>,
}

#[derive(Default)]
struct Desired {
    forms: Option<(u64, u64, Vec<usize>)>,
    review_count: Option<(u64, u64)>,
    form_check: Option<(u64, u64)>,
    form_values: Option<(u64, u64, FormValuesMode)>,
    outlines: Option<(u64, u64)>,
    links: Option<(u64, u64, Vec<usize>)>,
    annotations: Option<(u64, u64, Vec<usize>)>,
    open: Option<Open>,
    view: Option<View>,
    text: Option<(u64, Vec<usize>)>,
    reading_text: Option<(u64, usize)>,
    thumbnails: Option<(u64, Vec<usize>)>,
    search: Option<(u64, u64, String)>,
    notes: Option<(u64, Vec<usize>)>,
    file: Option<FileCommand>,
    clear_detection_cache: bool,
}

struct Shared {
    sign_cancel: AtomicBool,
    detect_cancel: AtomicBool,
    // Each document owns its own token so opening another document cannot
    // clear a cancellation that an older output request is about to read.
    output_cancel: Mutex<Arc<AtomicBool>>,
    content: AtomicU64,
    desired: Mutex<Desired>,
    document: AtomicU64,
    // False during unload regardless of the caller's document and generation IDs.
    active: AtomicBool,
    generation: AtomicU64,
    search: AtomicU64,
    ocr_language: Mutex<String>,
    ocr_cancel: AtomicBool,
    stopping: AtomicBool,
    file_busy: AtomicBool,
    event_wake: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

impl Shared {
    fn current_content(&self, document: u64, content: u64) -> bool {
        self.current_document(document) && self.content.load(Ordering::Acquire) == content
    }
    fn output_token(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.output_cancel.lock().unwrap())
    }
    fn current_document(&self, document: u64) -> bool {
        !self.stopping.load(Ordering::Acquire)
            && self.active.load(Ordering::Acquire)
            && self.document.load(Ordering::Acquire) == document
    }
    fn current(&self, document: u64, generation: u64) -> bool {
        self.current_document(document) && self.generation.load(Ordering::Acquire) == generation
    }
}

pub struct Engine {
    shared: Arc<Shared>,
    wake: Sender<()>,
    pub events: Receiver<Event>,
    thread: Option<JoinHandle<()>>,
}

/// Detection tuning for one scan: which pages to OCR, which packaged language
/// model to use ("eng" or "spa"), and whether the candidates install as form
/// fields or only preview.
pub struct DetectionRequest {
    pub pages: Vec<usize>,
    pub language: String,
    pub install: bool,
}

fn detect_command(
    document: u64,
    revision: u64,
    operation: u64,
    generation: u64,
    pages: Vec<usize>,
    language: &str,
    install: bool,
) -> FileCommand {
    FileCommand {
        document,
        operation,
        action: FileCommandAction::Detect {
            revision,
            generation,
            pages,
            install,
            language: language.into(),
        },
    }
}

impl Engine {
    /// Register a callback invoked after the coordinator publishes an event.
    /// Callbacks must be fast and non-blocking (for example, posting a wake to a UI loop).
    pub fn set_event_notifier(&self, notifier: impl Fn() + Send + Sync + 'static) {
        *self
            .shared
            .event_wake
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(notifier));
    }

    /// Asks the coordinator to stop without waiting for it to exit.
    pub fn request_shutdown(&self) {
        self.shared.stopping.store(true, Ordering::Release);
        self.shared.ocr_cancel.store(true, Ordering::Release);
        let _ = self.wake.try_send(());
    }

    /// Start the engine without a disk detection cache. Used by tests and by
    /// callers that only want the session cache.
    pub fn spawn(workers: usize) -> Self {
        Self::spawn_with_detection_cache(workers, None)
    }

    /// Start the engine with page results cached under `cache_dir`. The
    /// directory is dedicated to this cache; other files there are ignored.
    pub fn spawn_with_detection_cache(workers: usize, cache_dir: Option<PathBuf>) -> Self {
        let shared = Arc::new(Shared {
            content: AtomicU64::new(0),
            detect_cancel: AtomicBool::new(false),
            sign_cancel: AtomicBool::new(false),
            output_cancel: Mutex::new(Arc::new(AtomicBool::new(false))),
            desired: Mutex::new(Desired::default()),
            document: AtomicU64::new(0),
            active: AtomicBool::new(false),
            generation: AtomicU64::new(0),
            search: AtomicU64::new(0),
            ocr_language: Mutex::new("eng".into()),
            ocr_cancel: AtomicBool::new(false),
            stopping: AtomicBool::new(false),
            file_busy: AtomicBool::new(false),
            event_wake: Mutex::new(None),
        });
        let (wake, receive) = bounded(1);
        let (send, events) = bounded(64);
        let owner = shared.clone();
        let thread = thread::Builder::new()
            .name("pdf-coordinator".into())
            .spawn(move || coordinator::run(owner, receive, send, workers.clamp(1, 4), cache_dir))
            .expect("create PDF coordinator");
        Self {
            shared,
            wake,
            events,
            thread: Some(thread),
        }
    }

    /// Open a document with a fresh document ID, also used to identify its asynchronous events.
    pub fn open(&self, document: u64, generation: u64, path: PathBuf) {
        self.open_with_password(document, generation, path, None);
    }

    /// Like [`Self::open`], this requires a fresh document ID.
    pub fn open_with_password(
        &self,
        document: u64,
        generation: u64,
        path: PathBuf,
        password: Option<String>,
    ) {
        self.replace_document(document, generation, Some(path), password);
    }

    /// Drop the coordinator's native document and invalidate in-flight work,
    /// even if `document` is the ID of the document being unloaded.
    pub fn unload(&self, document: u64) {
        self.replace_document(document, 0, None, None);
    }

    fn replace_document(
        &self,
        document: u64,
        generation: u64,
        path: Option<PathBuf>,
        password: Option<String>,
    ) {
        let mut desired = self.shared.desired.lock().unwrap();
        self.shared.active.store(false, Ordering::Release);
        self.shared.ocr_cancel.store(true, Ordering::Release);
        self.shared.document.store(document, Ordering::Release);
        self.shared.generation.store(generation, Ordering::Release);
        if path.is_some() {
            self.shared.active.store(true, Ordering::Release);
            // A new document starts without a cancelled detection from the
            // previous document. The cancel flag only guards the run that
            // was active when the user requested it.
            self.shared.detect_cancel.store(false, Ordering::Release);
            // Swap in a fresh token; requests already holding the old one keep it.
            *self.shared.output_cancel.lock().unwrap() = Arc::new(AtomicBool::new(false));
        }
        desired.open = Some(Open {
            document,
            generation,
            path,
            password,
        });
        desired.view = None;
        desired.outlines = None;
        desired.links = None;
        desired.text = None;
        desired.reading_text = None;
        desired.thumbnails = None;
        desired.search = None;
        desired.notes = None;
        desired.annotations = None;
        drop(desired);
        let _ = self.wake.try_send(());
    }

    pub fn outlines(&self, document: u64, revision: u64) {
        self.shared.desired.lock().unwrap().outlines = Some((document, revision));
        let _ = self.wake.try_send(());
    }
    pub fn form_pages(&self, document: u64, revision: u64, pages: Vec<usize>) {
        self.shared.desired.lock().unwrap().forms = Some((
            document,
            revision,
            pages
                .into_iter()
                .take(crate::constants::MAX_FORM_PAGES)
                .collect(),
        ));
        let _ = self.wake.try_send(());
    }
    /// Count review-flagged fields and collect the form-panel catalog across
    /// every page at `revision`. The result arrives as `Event::ReviewCount`; a
    /// newer request supersedes an older one.
    pub fn review_count(&self, document: u64, revision: u64) {
        self.shared.desired.lock().unwrap().review_count = Some((document, revision));
        let _ = self.wake.try_send(());
    }
    /// Collect every fillable field of the document at `revision`, for a
    /// values file. The result arrives as `Event::FormValues`.
    pub fn form_values(&self, document: u64, revision: u64) {
        self.form_values_with_mode(document, revision, FormValuesMode::Export);
    }

    /// Request form values with a scan policy suited to the caller.
    pub fn form_values_with_mode(&self, document: u64, revision: u64, mode: FormValuesMode) {
        self.shared.desired.lock().unwrap().form_values = Some((document, revision, mode));
        let _ = self.wake.try_send(());
    }
    /// Check required fields and values across every page at `revision`.
    /// The result arrives as `Event::FormIssues`; a newer request supersedes an older one.
    pub fn check_forms(&self, document: u64, revision: u64) {
        self.shared.desired.lock().unwrap().form_check = Some((document, revision));
        let _ = self.wake.try_send(());
    }
    pub fn links_pages(&self, document: u64, revision: u64, pages: Vec<usize>) {
        self.shared.desired.lock().unwrap().links = Some((
            document,
            revision,
            pages
                .into_iter()
                .take(crate::constants::MAX_LINK_PAGES)
                .collect(),
        ));
        let _ = self.wake.try_send(());
    }
    /// Request a single page for the text reader without replacing the resident selection batch.
    pub fn reading_text(&self, document: u64, page: usize) {
        self.shared.desired.lock().unwrap().reading_text = Some((document, page));
        let _ = self.wake.try_send(());
    }

    /// OCR language for sparse-page search, selection, and copy: "eng" or "spa".
    pub fn set_ocr_language(&self, language: &str) {
        let language = if language == "spa" { "spa" } else { "eng" };
        *self
            .shared
            .ocr_language
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = language.into();
        let _ = self.wake.try_send(());
    }

    pub fn text_pages(&self, document: u64, pages: Vec<usize>) {
        self.shared.desired.lock().unwrap().text = Some((
            document,
            pages
                .into_iter()
                .take(crate::constants::MAX_TEXT_PAGES)
                .collect(),
        ));
        let _ = self.wake.try_send(());
    }

    pub fn note_pages(&self, document: u64, pages: Vec<usize>) {
        self.shared.desired.lock().unwrap().notes = Some((
            document,
            pages
                .into_iter()
                .take(crate::constants::MAX_NOTES_PAGES)
                .collect(),
        ));
        let _ = self.wake.try_send(());
    }
    fn file(&self, command: FileCommand) -> bool {
        if self
            .shared
            .file_busy
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return false;
        }
        if matches!(&command.action, FileCommandAction::Detect { .. }) {
            self.shared.detect_cancel.store(false, Ordering::Release);
        }
        if matches!(&command.action, FileCommandAction::Sign { .. }) {
            self.shared.sign_cancel.store(false, Ordering::Release);
        }
        self.shared.desired.lock().unwrap().file = Some(command);
        let _ = self.wake.try_send(());
        true
    }
    pub fn detect_fields(
        &self,
        document: u64,
        revision: u64,
        operation: u64,
        generation: u64,
        pages: Vec<usize>,
    ) -> bool {
        self.file(detect_command(
            document, revision, operation, generation, pages, "eng", true,
        ))
    }

    /// Detect fields with the OCR model for `language` ("eng" or "spa").
    pub fn detect_fields_in(
        &self,
        document: u64,
        revision: u64,
        operation: u64,
        generation: u64,
        pages: Vec<usize>,
        language: &str,
    ) -> bool {
        self.file(detect_command(
            document, revision, operation, generation, pages, language, true,
        ))
    }

    /// Detect fields with the OCR model for the request's language ("eng" or
    /// "spa"), optionally installing the candidates as form fields.
    pub fn detect_fields_with_mode(
        &self,
        document: u64,
        revision: u64,
        operation: u64,
        generation: u64,
        request: DetectionRequest,
    ) -> bool {
        self.file(detect_command(
            document,
            revision,
            operation,
            generation,
            request.pages,
            &request.language,
            request.install,
        ))
    }

    pub fn page_raster(
        &self,
        document: u64,
        revision: u64,
        operation: u64,
        page: usize,
        scale_milli: u32,
        rotation: u16,
    ) -> bool {
        self.file(FileCommand {
            document,
            operation,
            action: FileCommandAction::PageRaster {
                revision,
                page,
                scale_milli,
                rotation,
            },
        })
    }
    pub fn cancel_detection(&self) {
        self.shared.detect_cancel.store(true, Ordering::Release);
        let _ = self.wake.try_send(());
    }
    /// Remove cached detection pages from memory and disk. The result arrives
    /// as `Event::DetectionCacheCleared`. A running detection finishes first.
    pub fn clear_detection_cache(&self) {
        self.shared.desired.lock().unwrap().clear_detection_cache = true;
        let _ = self.wake.try_send(());
    }
    pub fn sign(
        &self,
        document: u64,
        revision: u64,
        operation: u64,
        request: SigningRequest,
    ) -> bool {
        self.file(FileCommand {
            document,
            operation,
            action: FileCommandAction::Sign { revision, request },
        })
    }
    /// Verify a signature field of the open file without changing it. The
    /// worker owns the document password, so encrypted files work too.
    pub fn inspect_signature(
        &self,
        document: u64,
        revision: u64,
        operation: u64,
        field: i32,
    ) -> bool {
        self.file(FileCommand {
            document,
            operation,
            action: FileCommandAction::Inspect { revision, field },
        })
    }
    pub fn cancel_signing(&self) {
        self.shared.sign_cancel.store(true, Ordering::Release);
    }
    /// Ask in-flight file operations to stop before publishing output.
    /// Operations that already passed the publication gate still complete and
    /// report their committed output; there is no way to retract a published
    /// file. The flag is never reset within a document's lifetime: a
    /// cancelled automation session is poisoned and can issue no further
    /// commands, and opening a new document starts without cancellation.
    pub fn cancel_output(&self) {
        self.shared.output_token().store(true, Ordering::Release);
        let _ = self.wake.try_send(());
    }
    pub fn save_as(
        &self,
        document: u64,
        operation: u64,
        target: PathBuf,
        annotations: Vec<Annotation>,
    ) -> bool {
        self.file(FileCommand {
            document,
            operation,
            action: FileCommandAction::SaveAs {
                target,
                annotations,
            },
        })
    }
    pub fn rename(&self, document: u64, operation: u64, name: String) -> bool {
        self.file(FileCommand {
            document,
            operation,
            action: FileCommandAction::Rename(name),
        })
    }
    pub fn rename_and_save(
        &self,
        document: u64,
        operation: u64,
        name: String,
        annotations: Vec<Annotation>,
    ) -> bool {
        self.file(FileCommand {
            document,
            operation,
            action: FileCommandAction::RenameAndSave { name, annotations },
        })
    }

    pub fn annotation_pages(&self, document: u64, revision: u64, pages: Vec<usize>) {
        self.shared.desired.lock().unwrap().annotations =
            Some((document, revision, pages.into_iter().take(16).collect()));
        let _ = self.wake.try_send(());
    }
    pub fn edit(
        &self,
        document: u64,
        revision: u64,
        operation: u64,
        generation: u64,
        command: EditCommand,
    ) -> bool {
        self.file(FileCommand {
            document,
            operation,
            action: FileCommandAction::Edit {
                revision,
                generation,
                command,
            },
        })
    }
    pub fn save(&self, document: u64, operation: u64) -> bool {
        self.file(FileCommand {
            document,
            operation,
            action: FileCommandAction::Save,
        })
    }
    pub fn extract(
        &self,
        document: u64,
        revision: u64,
        operation: u64,
        target: PathBuf,
        pages: Vec<usize>,
    ) -> bool {
        self.file(FileCommand {
            document,
            operation,
            action: FileCommandAction::Extract {
                revision,
                target,
                pages,
            },
        })
    }
    /// Write a full copy of the current (edited) document for OS printing.
    /// Completion arrives as `Event::FileDone` with `FileAction::Print`;
    /// the open document itself is not switched or marked saved.
    pub fn print_copy(
        &self,
        document: u64,
        revision: u64,
        operation: u64,
        target: PathBuf,
    ) -> bool {
        self.file(FileCommand {
            document,
            operation,
            action: FileCommandAction::PrintCopy { revision, target },
        })
    }
    pub fn split(
        &self,
        document: u64,
        revision: u64,
        operation: u64,
        directory: PathBuf,
        after: usize,
    ) -> bool {
        self.file(FileCommand {
            document,
            operation,
            action: FileCommandAction::Split {
                revision,
                directory,
                after,
            },
        })
    }

    pub fn thumbnails(&self, document: u64, pages: Vec<usize>) {
        self.shared.desired.lock().unwrap().thumbnails = Some((
            document,
            pages
                .into_iter()
                .take(crate::constants::MAX_THUMBNAIL_PAGES)
                .collect(),
        ));
        let _ = self.wake.try_send(());
    }

    pub fn search(&self, document: u64, search: u64, query: impl Into<String>) {
        let mut query = query.into();
        if query.len() > crate::constants::MAX_SEARCH_QUERY_CHARS || query.contains('\0') {
            query.clear();
        }
        self.shared.search.store(search, Ordering::Release);
        self.shared.ocr_cancel.store(true, Ordering::Release);
        self.shared.desired.lock().unwrap().search = Some((document, search, query));
        let _ = self.wake.try_send(());
    }

    pub fn view(
        &self,
        document: u64,
        generation: u64,
        requests: Vec<RenderRequest>,
        resident: Vec<usize>,
    ) {
        self.shared.generation.store(generation, Ordering::Release);
        self.shared.desired.lock().unwrap().view = Some(View {
            document,
            generation,
            requests,
            resident,
        });
        let _ = self.wake.try_send(());
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.request_shutdown();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Validate that every character of a typed visual signature is covered by
/// `font`. Callers validating input ahead of dispatch (automation converting
/// wire operations) use this to fail as input errors instead of mid-edit
/// engine failures; the placement path encodes with the same routine, so the
/// outcomes cannot disagree.
pub fn typed_signature_coverage(
    text: &str,
    font: viewer_core::SignatureFont,
) -> std::result::Result<(), String> {
    let font = mupdf::Font::from_bytes(font.family(), visual_signatures::font_bytes(font))
        .map_err(|error| error.to_string())?;
    visual_signatures::encode_typed(text, &font).map(|_| ())
}

#[cfg(test)]
mod request_tests {
    use super::*;

    // Leave the coordinator absent so queued requests can be examined deterministically.
    fn paused_engine() -> (Engine, Receiver<()>, Sender<Event>) {
        let (wake, receive) = bounded(1);
        let (send, events) = bounded(64);
        let engine = Engine {
            shared: Arc::new(Shared {
                content: AtomicU64::new(0),
                detect_cancel: AtomicBool::new(false),
                sign_cancel: AtomicBool::new(false),
                output_cancel: Mutex::new(Arc::new(AtomicBool::new(false))),
                desired: Mutex::new(Desired::default()),
                document: AtomicU64::new(1),
                active: AtomicBool::new(true),
                generation: AtomicU64::new(1),
                search: AtomicU64::new(0),
                ocr_language: Mutex::new("eng".into()),
                ocr_cancel: AtomicBool::new(false),
                stopping: AtomicBool::new(false),
                file_busy: AtomicBool::new(false),
                event_wake: Mutex::new(None),
            }),
            wake,
            events,
            thread: None,
        };
        (engine, receive, send)
    }

    #[test]
    fn same_id_unload_invalidates_generation_zero_and_releases_queued_save() {
        let (mut engine, receive, send) = paused_engine();
        engine.open(1, 0, PathBuf::from("unused.pdf"));
        assert!(engine.shared.current(1, 0));
        assert!(engine.save(1, 41));
        engine.unload(1);
        assert!(!engine.shared.current(1, 0));
        assert!(!engine.shared.current_document(1));
        let shared = engine.shared.clone();
        engine.thread = Some(thread::spawn(move || {
            coordinator::run(shared, receive, send, 1, None)
        }));
        assert!(matches!(
            engine.events.recv_timeout(Duration::from_secs(5)).unwrap(),
            Event::FileError {
                document: 1,
                operation: 41,
                ..
            }
        ));
        assert!(engine.save(1, 42));
    }

    #[test]
    fn reader_requests_are_bounded_and_replace_pending_work() {
        let (engine, _, _) = paused_engine();
        engine.text_pages(1, (0..10_000).collect());
        engine.reading_text(1, 900);
        engine.thumbnails(1, (0..10_000).collect());
        engine.note_pages(1, (0..10_000).collect());
        engine.links_pages(1, 0, (0..10_000).collect());
        engine.outlines(1, 0);
        {
            let desired = engine.shared.desired.lock().unwrap();
            assert_eq!(desired.text.as_ref().unwrap().1.len(), 16);
            assert_eq!(desired.reading_text, Some((1, 900)));
            assert_eq!(desired.thumbnails.as_ref().unwrap().1.len(), 32);
            assert_eq!(desired.notes.as_ref().unwrap().1.len(), 16);
            assert_eq!(desired.links.as_ref().unwrap().2.len(), 16);
        }
        engine.text_pages(1, vec![99]);
        engine.links_pages(1, 1, vec![97]);
        engine.thumbnails(1, vec![98]);
        engine.search(1, 10, "x".repeat(100_000));
        assert!(engine.rename(1, 1, "first.pdf".into()));
        assert!(!engine.rename(1, 2, "second.pdf".into()));
        assert!(!engine.save_as(1, 3, PathBuf::from("third.pdf"), vec![]));
        let desired = engine.shared.desired.lock().unwrap();
        assert_eq!(desired.text.as_ref().unwrap().1, vec![99]);
        assert_eq!(desired.links.as_ref().unwrap(), &(1, 1, vec![97]));
        assert_eq!(desired.thumbnails.as_ref().unwrap().1, vec![98]);
        assert!(desired.search.as_ref().unwrap().2.is_empty());
    }
}

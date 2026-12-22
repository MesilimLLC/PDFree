use crate::{AutoError, DocumentCapabilities, DocumentInfoResult, PageSizeResult};
use crossbeam_channel::Receiver;
use pdf_engine::{DocumentInfo, Engine, EngineError, Event};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

static DOCUMENT_IDS: AtomicU64 = AtomicU64::new(1);

pub(crate) fn deadline_after(timeout: Duration) -> Result<Instant, AutoError> {
    Instant::now()
        .checked_add(timeout)
        .ok_or_else(|| AutoError::invalid_input("timeout is too large"))
}

pub(crate) fn dispose_engine_async(engine: Engine) {
    let engine = Arc::new(Mutex::new(Some(engine)));
    let cleanup = Arc::clone(&engine);
    let worker = std::thread::Builder::new()
        .name("pdfree-engine-cleanup".into())
        .spawn(move || {
            let engine = cleanup.lock().ok().and_then(|mut engine| engine.take());
            drop(engine);
        });
    if worker.is_ok() {
        drop(engine);
    } else {
        // Preserve the nonblocking timeout contract if the OS cannot start a
        // cleanup thread: request shutdown without joining, then detach the
        // handle so the coordinator exits on its own.
        let taken = engine.lock().ok().and_then(|mut slot| slot.take());
        if let Some(engine) = taken {
            engine.request_shutdown();
            std::mem::forget(engine);
        }
    }
}

#[derive(Clone)]
pub struct OpenOptions {
    pub path: PathBuf,
    pub password: Option<String>,
    /// Deadline applied to every engine operation once the session is open.
    pub timeout: Duration,
    /// Deadline for the open handshake itself, when it should differ from the
    /// operation timeout. Opening a large or encrypted document has different
    /// latency characteristics than routine operations; `None` uses `timeout`.
    pub open_timeout: Option<Duration>,
}

impl std::fmt::Debug for OpenOptions {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("OpenOptions")
            .field("path", &self.path)
            .field("password", &self.password.as_ref().map(|_| "[REDACTED]"))
            .field("timeout", &self.timeout)
            .field("open_timeout", &self.open_timeout)
            .finish()
    }
}

pub(crate) struct SessionState {
    pub info: DocumentInfo,
    pub path: PathBuf,
    /// The file as this session last read or wrote it. Saving in place would
    /// otherwise silently erase what another program wrote since.
    on_disk: Option<FileStamp>,
    pub revision: u64,
    pub dirty: bool,
    pub can_undo: bool,
    pub can_redo: bool,
}

impl SessionState {
    /// Record a completed write. `stamp` is the engine-captured publication
    /// metadata, which is authoritative: the engine reads it microseconds
    /// after writing. When it is missing there is no safe fallback — a
    /// filesystem that cannot report times fails the same calls here, so a
    /// re-read only ever succeeds in the dangerous case, adopting whatever
    /// external modification landed in the delivery window as the clean
    /// baseline. Unknown stays unknown instead; a baseline that cannot be
    /// trusted protects nothing.
    pub fn saved_to(&mut self, path: PathBuf, stamp: Option<FileStamp>) {
        self.on_disk = stamp;
        self.path = path;
        self.dirty = false;
    }

    /// Fail if the file is not the one this session last read or wrote.
    pub fn ensure_unchanged_on_disk(&self) -> Result<(), AutoError> {
        match self.on_disk {
            Some(stamp) if file_stamp(&self.path) == Some(stamp) => Ok(()),
            Some(_) => Err(AutoError::stale_revision(
                "The file changed on disk after it was opened, so nothing was saved. Open it again, or save to a new file.",
            )),
            // A missing stamp is an unsafe baseline, not a passing one:
            // whatever made the capture fail — a transient error after a
            // successful write is the realistic case — must not silently
            // retire the stale-write protection for the rest of the session.
            // Filesystems with no meaningful times can still save to a new
            // file, which never needs this check.
            None => Err(AutoError::stale_revision(
                "Whether the file changed on disk cannot be determined, so nothing was saved. Open it again, or save to a new file.",
            )),
        }
    }
}

type FileStamp = (u64, std::time::SystemTime);

/// The terminal result of an engine file operation. `written` distinguishes a
/// rename that published bytes from one that resolved to the existing name
/// and changed nothing; `stamp` is the engine-captured publication metadata.
pub(crate) struct FileCompletion {
    pub path: PathBuf,
    pub written: bool,
    pub stamp: Option<FileStamp>,
}

fn file_stamp(path: &std::path::Path) -> Option<FileStamp> {
    let metadata = std::fs::metadata(path).ok()?;
    Some((metadata.len(), metadata.modified().ok()?))
}

pub(crate) struct SessionInner {
    /// Optional only so the close can take the original reference: cloning
    /// it onto the cleanup thread would leave the field itself to drop last
    /// here, and the join would land on the caller after all — or the lock
    /// could release before it, letting another writer in while a timed-out
    /// write can still land. Every use goes through `engine()`.
    engine: Option<Arc<Engine>>,
    pub events: Receiver<Event>,
    pub state: Mutex<SessionState>,
    pub request: Mutex<()>,
    pub cancelled: AtomicBool,
    pub outcome_unknown: AtomicBool,
    pub document: u64,
    pub generation: AtomicU64,
    pub operation: AtomicU64,
    pub search: AtomicU64,
    /// Set for sessions whose caller reports and exits rather than waiting:
    /// the close must not synchronously join work that outlived its deadline.
    pub detached: AtomicBool,
    /// A save lock whose operation ended without a known outcome. Its release
    /// must happen only after the engine is joined, whether that happens here
    /// or on the cleanup thread of a detached close: no write can still land
    /// once it is gone.
    pub retained_save_lock: Mutex<Option<crate::save_lock::SaveLock>>,
}

impl SessionInner {
    /// The engine is present for the session's whole life; only the close
    /// takes it, and no operation can still be running then.
    pub(crate) fn engine(&self) -> &Arc<Engine> {
        self.engine
            .as_ref()
            .expect("the engine lives until the session closes")
    }
}

/// Fields drop in declaration order on either path: the engine first — its
/// drop is the join — and the retained save lock only after it. Neither field
/// is ever read; dropping them in this order is the entire point.
#[allow(dead_code)]
struct CloseOut {
    engine: Arc<Engine>,
    lock: Option<crate::save_lock::SaveLock>,
}

impl Drop for SessionInner {
    fn drop(&mut self) {
        if !self.detached.load(Ordering::Acquire) {
            return;
        }
        let lock = self
            .retained_save_lock
            .lock()
            .ok()
            .and_then(|mut retained| retained.take());
        let Some(engine) = self.engine.take() else {
            return;
        };
        // The original reference moves onto the cleanup thread, so the join
        // cannot land back on this caller whichever side finishes first. The
        // engine's own drop still requests shutdown and joins the coordinator
        // — a detached close abandons nothing — but the caller, typically a
        // process that reports and exits, is not held up by work that already
        // outlived the deadline it was given. If no thread can be spawned the
        // CloseOut drops right here, which joins synchronously and is always
        // correct, and its field order still keeps the lock held past the join.
        let close = CloseOut { engine, lock };
        let _ = std::thread::Builder::new()
            .name("pdfree-session-close".into())
            .spawn(move || drop(close));
    }
}

#[derive(Clone)]
pub struct AutomationSession {
    pub(crate) inner: Arc<SessionInner>,
    /// Deadline for each engine operation started through this handle.
    timeout: Duration,
}

impl std::fmt::Debug for AutomationSession {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut debug = formatter.debug_struct("AutomationSession");
        debug.field("document", &self.inner.document);
        if let Ok(state) = self.inner.state.lock() {
            debug
                .field("path", &state.path)
                .field("revision", &state.revision);
        }
        debug.finish()
    }
}

impl AutomationSession {
    pub fn open(options: OpenOptions) -> Result<Self, AutoError> {
        if options.timeout.is_zero() {
            return Err(AutoError::invalid_input("timeout must be non-zero"));
        }
        if options
            .open_timeout
            .is_some_and(|timeout| timeout.is_zero())
        {
            return Err(AutoError::invalid_input("open_timeout must be non-zero"));
        }
        // Both durations must be usable deadlines before any work starts:
        // operations dispatch engine commands before computing their own
        // deadlines, so an overflowing operation timeout discovered later
        // would strand in-flight work the caller believes failed.
        deadline_after(options.timeout)?;
        let deadline = deadline_after(options.open_timeout.unwrap_or(options.timeout))?;
        let path = std::fs::canonicalize(&options.path).map_err(|error| {
            AutoError::invalid_input(format!(
                "Input PDF {} is unavailable: {error}",
                options.path.display()
            ))
        })?;
        if !path.is_file() {
            return Err(AutoError::invalid_input("input path is not a regular file"));
        }
        let path = conventional_path(path);
        // Taken before the engine reads the file, so a later change always shows.
        let on_disk = file_stamp(&path);
        let engine = Engine::spawn(1);
        let events = engine.events.clone();
        let document = DOCUMENT_IDS.fetch_add(1, Ordering::Relaxed);
        let generation = 1;
        engine.open_with_password(document, generation, path.clone(), options.password);
        let info = loop {
            let event = match receive_event(&events, document, deadline, &AtomicBool::new(false)) {
                Ok(event) => event,
                Err(error) => {
                    dispose_engine_async(engine);
                    return Err(error);
                }
            };
            match event {
                Event::Opened {
                    document: id, info, ..
                } if id == document => break info,
                Event::Error {
                    document: id,
                    error,
                } if id == document => {
                    let error = match error {
                        EngineError::PasswordRequired => AutoError::password_required(),
                        EngineError::PasswordRejected => AutoError::password_rejected(),
                        EngineError::InvalidDocument(message) | EngineError::Render(message) => {
                            AutoError::engine_message(message)
                        }
                    };
                    dispose_engine_async(engine);
                    return Err(error);
                }
                _ => {}
            }
        };
        Ok(Self {
            inner: Arc::new(SessionInner {
                engine: Some(Arc::new(engine)),
                events,
                state: Mutex::new(SessionState {
                    info,
                    path,
                    on_disk,
                    revision: 0,
                    dirty: false,
                    can_undo: false,
                    can_redo: false,
                }),
                request: Mutex::new(()),
                cancelled: AtomicBool::new(false),
                outcome_unknown: AtomicBool::new(false),
                document,
                generation: AtomicU64::new(generation),
                operation: AtomicU64::new(1),
                search: AtomicU64::new(1),
                detached: AtomicBool::new(false),
                retained_save_lock: Mutex::new(None),
            }),
            timeout: options.timeout,
        })
    }

    /// The same session with a different deadline for the operations started
    /// through the returned handle. A long-lived session needs this because
    /// one OCR scan can take far longer than every other operation.
    pub fn with_timeout(&self, timeout: Duration) -> Result<Self, AutoError> {
        if timeout.is_zero() {
            return Err(AutoError::invalid_input("timeout must be non-zero"));
        }
        deadline_after(timeout)?;
        Ok(Self {
            inner: Arc::clone(&self.inner),
            timeout,
        })
    }

    pub fn revision(&self) -> u64 {
        self.inner
            .state
            .lock()
            .map(|state| state.revision)
            .unwrap_or(0)
    }

    /// Whether the document has edits that no save has written yet. It
    /// matters beyond display: writing or moving a dirty document publishes
    /// those edits, so policies that distinguish the two need to know.
    pub fn is_dirty(&self) -> bool {
        self.inner
            .state
            .lock()
            .map(|state| state.dirty)
            .unwrap_or(false)
    }

    pub fn path(&self) -> PathBuf {
        self.inner
            .state
            .lock()
            .map(|state| state.path.clone())
            .unwrap_or_default()
    }

    pub fn cancel(&self) {
        self.inner.cancelled.store(true, Ordering::Release);
        self.inner.engine().cancel_detection();
        self.inner.engine().cancel_signing();
        self.inner.engine().cancel_output();
    }

    pub fn is_cancelled(&self) -> bool {
        self.inner.cancelled.load(Ordering::Acquire)
    }

    pub fn info(&self) -> Result<DocumentInfoResult, AutoError> {
        self.ensure_active()?;
        let state = self.lock_state()?;
        Ok(document_info_result(&state))
    }

    pub(crate) fn lock_state(&self) -> Result<MutexGuard<'_, SessionState>, AutoError> {
        self.inner.state.lock().map_err(|_| {
            AutoError::engine("automation session state is unavailable after a prior panic")
        })
    }

    pub(crate) fn lock_request(&self) -> Result<MutexGuard<'_, ()>, AutoError> {
        self.inner.request.lock().map_err(|_| {
            AutoError::engine("automation request queue is unavailable after a prior panic")
        })
    }

    pub(crate) fn ensure_active(&self) -> Result<(), AutoError> {
        if self.is_cancelled() {
            Err(AutoError::cancelled())
        } else if self.inner.outcome_unknown.load(Ordering::Acquire) {
            Err(AutoError::new(
                pdfree_protocol::ERR_STALE_REVISION,
                "A prior operation's outcome is unknown; close and reopen the document before continuing.",
                false,
            ))
        } else {
            Ok(())
        }
    }

    pub(crate) fn outcome_unknown_error(&self, mut error: AutoError, operation: &str) -> AutoError {
        self.inner.outcome_unknown.store(true, Ordering::Release);
        error.retryable = false;
        error.message = format!(
            "{}; the {operation} outcome is unknown. Close and reopen the document before retrying.",
            error.message
        );
        error
    }

    /// Whether an operation has ended without a known outcome. Callers use it
    /// rather than error codes, because timeout, disconnect and recovery
    /// failures all poison the session but keep their own codes.
    pub fn is_outcome_unknown(&self) -> bool {
        self.inner.outcome_unknown.load(Ordering::Acquire)
    }

    /// Close without synchronously joining the engine when the last reference
    /// ends. Callers that report a result and exit — instead of waiting on
    /// the session — use this so a timeout is not nullified by a close that
    /// blocks on the very work that outlived its deadline. Shutdown is still
    /// requested and the engine still finishes on a cleanup thread; only the
    /// waiting moves.
    pub fn detach_on_close(&self) {
        self.inner.detached.store(true, Ordering::Release);
    }

    /// Keep a save lock until the session ends. A save whose outcome is
    /// unknown can still be published by the engine after the wait fails;
    /// releasing the lock then would let another process pass its file check
    /// before that write lands and have its own write erased by it. The lock
    /// outlives the engine because of the field order in `SessionInner`.
    pub(crate) fn retain_save_lock(&self, lock: crate::save_lock::SaveLock) {
        if let Ok(mut retained) = self.inner.retained_save_lock.lock() {
            *retained = Some(lock);
        }
    }

    pub(crate) fn next_operation(&self) -> u64 {
        self.inner.operation.fetch_add(1, Ordering::Relaxed)
    }

    pub(crate) fn next_generation(&self) -> u64 {
        self.inner.generation.fetch_add(1, Ordering::Relaxed) + 1
    }

    pub(crate) fn next_search(&self) -> u64 {
        self.inner.search.fetch_add(1, Ordering::Relaxed)
    }

    pub(crate) fn recv_event(&self, deadline: Instant) -> Result<Event, AutoError> {
        receive_event(
            &self.inner.events,
            self.inner.document,
            deadline,
            &self.inner.cancelled,
        )
    }

    pub(crate) fn deadline(&self) -> Result<Instant, AutoError> {
        deadline_after(self.timeout)
    }

    /// Consume the remainder of an in-flight forms chunk after one of its
    /// pages failed. Forms events carry no request generation, so events
    /// emitted for the abandoned pages would otherwise wait in the channel
    /// and be indistinguishable from a later same-revision request's own
    /// events — aborting it with an outdated error or handing it stale data
    /// and re-seeding the lag for the request after that. The drain is
    /// bounded by the original deadline: a timed-out drain leaves the
    /// session no worse off than never draining.
    pub(crate) fn drain_form_pages(
        &self,
        deadline: Instant,
        mut pending: std::collections::HashSet<usize>,
    ) {
        let document = self.inner.document;
        while !pending.is_empty() {
            let event = match self.recv_event(deadline) {
                Ok(event) => event,
                Err(_) => break,
            };
            match event {
                Event::Forms {
                    document: id, page, ..
                } if id == document => {
                    pending.remove(&page);
                }
                Event::ReaderError {
                    document: id,
                    operation: "forms",
                    page: Some(page),
                    ..
                } if id == document => {
                    pending.remove(&page);
                }
                _ => {}
            }
        }
    }

    pub(crate) fn wait_file_done(&self, operation: u64) -> Result<FileCompletion, AutoError> {
        let deadline = self.deadline()?;
        // File operations always resolve at the engine's publication gate:
        // either cancellation wins and the operation errors before anything is
        // published, or publication wins and the committed output path exists.
        // Preempting this wait on cancellation would hide that outcome, so the
        // terminal event is always drained; only timeout or disconnect can
        // leave the outcome unknown.
        let never_cancelled = AtomicBool::new(false);
        loop {
            let event = match receive_event(
                &self.inner.events,
                self.inner.document,
                deadline,
                &never_cancelled,
            ) {
                Ok(event) => event,
                Err(error) => {
                    return Err(self.outcome_unknown_error(error, "file operation"));
                }
            };
            match event {
                Event::FileDone {
                    document,
                    operation: id,
                    path,
                    written,
                    stamp,
                    ..
                } if document == self.inner.document && id == operation => {
                    return Ok(FileCompletion {
                        path: conventional_path(path),
                        written,
                        stamp,
                    });
                }
                Event::FileError {
                    document,
                    operation: id,
                    message,
                } if document == self.inner.document && id == operation => {
                    // Every phrase here marks a failure after bytes were
                    // published: the messages are composed in
                    // pdf-engine/src/files.rs, and any new failure that can
                    // leave output behind must join this list.
                    let lower = message.to_ascii_lowercase();
                    if lower.contains("recovery copy")
                        || lower.contains("rollback failed")
                        || lower.contains("file is at")
                        || lower.contains("file remains at")
                        || lower.contains("link remains at")
                    {
                        return Err(self.outcome_unknown_error(
                            AutoError::engine_message(message),
                            "file operation",
                        ));
                    }
                    // Cancellation at the publication gate means nothing was
                    // published: a known outcome. The exact-match
                    // classification inside engine_message reports it as
                    // structured cancellation; substring matching must not be
                    // used here because execution failures like "OCR
                    // cancelled or exceeded its 30-second page limit." are
                    // not user cancellation.
                    return Err(AutoError::engine_message(message));
                }
                _ => {}
            }
        }
    }
}

/// Undo the `\\?\` prefix `canonicalize` adds on Windows. Paths are returned
/// to callers, and many programs do not accept the prefixed form. The prefix
/// stays when the short form is too long or names a different file.
#[cfg(windows)]
fn conventional_path(path: PathBuf) -> PathBuf {
    // Leaves room for the staging names used beside a document.
    const SAFE_LENGTH: usize = 200;
    let short = path
        .to_str()
        .and_then(short_form)
        .filter(|text| text.len() <= SAFE_LENGTH)
        .map(PathBuf::from);
    match short {
        Some(short) if std::fs::canonicalize(&short).is_ok_and(|same| same == path) => short,
        _ => path,
    }
}

#[cfg(windows)]
fn short_form(path: &str) -> Option<String> {
    let rest = path.strip_prefix(r"\\?\")?;
    if let Some(share) = rest.strip_prefix(r"UNC\") {
        return Some(format!(r"\\{share}"));
    }
    (rest.as_bytes().get(1) == Some(&b':')).then(|| rest.to_owned())
}

#[cfg(all(test, windows))]
mod path_tests {
    use super::short_form;

    #[test]
    fn drive_and_share_paths_lose_the_prefix_and_others_keep_it() {
        assert_eq!(short_form(r"\\?\C:\a.pdf").unwrap(), r"C:\a.pdf");
        assert_eq!(
            short_form(r"\\?\UNC\server\share\a.pdf").unwrap(),
            r"\\server\share\a.pdf"
        );
        assert_eq!(short_form(r"\\?\Volume{0}\a.pdf"), None);
        assert_eq!(short_form(r"C:\a.pdf"), None);
    }
}

#[cfg(not(windows))]
fn conventional_path(path: PathBuf) -> PathBuf {
    path
}

pub(crate) fn receive_event(
    events: &Receiver<Event>,
    _document: u64,
    deadline: Instant,
    cancelled: &AtomicBool,
) -> Result<Event, AutoError> {
    loop {
        if cancelled.load(Ordering::Acquire) {
            return Err(AutoError::cancelled());
        }
        let now = Instant::now();
        if now >= deadline {
            return Err(AutoError::timeout("timed out waiting for the PDF engine"));
        }
        let remaining = deadline.saturating_duration_since(now);
        let slice = remaining.min(Duration::from_millis(50));
        match events.recv_timeout(slice) {
            Ok(event) => return Ok(event),
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
            Err(crossbeam_channel::RecvTimeoutError::Disconnected) => {
                return Err(AutoError::engine("PDF engine event channel disconnected"));
            }
        }
    }
}

pub(crate) fn document_info_result(state: &SessionState) -> DocumentInfoResult {
    DocumentInfoResult {
        path: state.path.clone(),
        revision: state.revision,
        pages: state.info.pages as u32,
        signed: state.info.signed,
        first_page: PageSizeResult {
            width: state.info.first_page.width,
            height: state.info.first_page.height,
        },
        capabilities: DocumentCapabilities {
            can_form: state.info.can_form,
            can_edit: state.info.can_edit,
            can_copy: state.info.can_copy,
            can_annotate: state.info.can_annotate,
            can_assemble: state.info.can_assemble,
        },
    }
}

pub(crate) fn external_page(state: &SessionState, page: usize) -> Result<usize, AutoError> {
    if page == 0 || page > state.info.pages {
        return Err(AutoError::invalid_input(format!(
            "page {page} is outside the 1..={} page range",
            state.info.pages
        )));
    }
    Ok(page - 1)
}

pub(crate) fn external_pages(
    state: &SessionState,
    pages: &[usize],
) -> Result<Vec<usize>, AutoError> {
    if pages.is_empty() || pages.len() > state.info.pages {
        return Err(AutoError::invalid_input("select at least one valid page"));
    }
    let mut seen = std::collections::HashSet::new();
    let mut result = Vec::with_capacity(pages.len());
    for page in pages {
        let internal = external_page(state, *page)?;
        if !seen.insert(internal) {
            return Err(AutoError::invalid_input("duplicate pages are not allowed"));
        }
        result.push(internal);
    }
    Ok(result)
}

pub(crate) fn file_size(path: &std::path::Path) -> u64 {
    std::fs::metadata(path)
        .map(|metadata| metadata.len())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn timeout_overflow_is_reported_as_invalid_input() {
        let error = deadline_after(Duration::MAX).unwrap_err();
        assert_eq!(error.code, pdfree_protocol::ERR_INVALID_INPUT);
    }

    #[test]
    fn a_missing_baseline_fails_closed_instead_of_retiring_the_stale_check() {
        let session = open_session();
        session.inner.state.lock().unwrap().on_disk.take();
        let error = session.save().unwrap_err();
        assert_eq!(error.code(), "stale_revision");
        assert!(error.message.contains("cannot be determined"));
    }

    #[test]
    fn open_options_debug_redacts_the_password() {
        let options = OpenOptions {
            path: PathBuf::from("document.pdf"),
            password: Some("sensitive-password".into()),
            timeout: Duration::from_secs(1),
            open_timeout: None,
        };

        let debug = format!("{options:?}");
        assert!(!debug.contains("sensitive-password"));
        assert!(debug.contains("[REDACTED]"));
    }

    fn open_session() -> AutomationSession {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/corpus/blank.pdf");
        AutomationSession::open(OpenOptions {
            path,
            password: None,
            timeout: Duration::from_secs(5),
            open_timeout: None,
        })
        .unwrap()
    }

    #[cfg(windows)]
    #[test]
    fn session_paths_omit_the_verbatim_prefix() {
        let path = open_session().path();
        // The prefix may only survive when the short form would exceed the
        // length budget — a deep enough checkout legitimately hits that
        // fallback, so assert the contract rather than the common case.
        let text = path.to_string_lossy();
        if let Some(stripped) = text.strip_prefix(r"\\?\") {
            assert!(
                stripped.len() > 200,
                "path fits the short form yet keeps the verbatim prefix: {text}"
            );
        }
        assert!(path.is_file());
    }

    #[cfg(windows)]
    #[test]
    fn conventional_path_keeps_the_verbatim_prefix_for_long_paths() {
        // The short form would exceed the length limit, so the prefix stays:
        // without it most Windows programs could not address the file at all.
        let long = PathBuf::from(r"\\?\D:\pdfree\").join("a".repeat(210));
        assert_eq!(conventional_path(long.clone()), long);
    }

    #[cfg(windows)]
    #[test]
    fn output_paths_omit_the_verbatim_prefix() {
        let output =
            std::env::temp_dir().join(format!("pdfree-output-path-{}.pdf", std::process::id()));
        let _ = std::fs::remove_file(&output);
        let result = open_session().save_as(&output).unwrap();
        let text = result.output.to_string_lossy();
        if let Some(stripped) = text.strip_prefix(r"\\?\") {
            assert!(
                stripped.len() > 200,
                "output fits the short form yet keeps the verbatim prefix: {text}"
            );
        }
        assert!(output.is_file());
        let _ = std::fs::remove_file(&output);
    }

    #[test]
    fn cloned_sessions_serialize_engine_event_requests() {
        let session = open_session();
        let request = session.lock_request().unwrap();
        let clone = session.clone();
        let (started, wait_started) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            let _request = clone.lock_request().unwrap();
            started.send(()).unwrap();
        });

        assert!(
            wait_started
                .recv_timeout(Duration::from_millis(50))
                .is_err()
        );
        drop(request);
        wait_started.recv_timeout(Duration::from_secs(1)).unwrap();
        worker.join().unwrap();
    }

    #[test]
    fn an_unknown_edit_outcome_disables_further_requests() {
        let session = open_session();
        session.inner.outcome_unknown.store(true, Ordering::Release);

        let error = session.info().unwrap_err();
        assert_eq!(error.code, pdfree_protocol::ERR_STALE_REVISION);
    }
}

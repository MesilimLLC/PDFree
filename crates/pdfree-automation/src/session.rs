use crate::{AutoError, DocumentCapabilities, DocumentInfoResult, PageSizeResult};
use crossbeam_channel::Receiver;
use pdf_engine::{DocumentInfo, Engine, EngineError, Event, FileAction};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

static DOCUMENT_IDS: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug)]
pub struct OpenOptions {
    pub path: PathBuf,
    pub password: Option<String>,
    pub timeout: Duration,
}

pub(crate) struct SessionState {
    pub info: DocumentInfo,
    pub path: PathBuf,
    pub revision: u64,
    pub dirty: bool,
    pub can_undo: bool,
    pub can_redo: bool,
}

pub(crate) struct SessionInner {
    pub engine: Engine,
    pub events: Receiver<Event>,
    pub state: Mutex<SessionState>,
    pub cancelled: AtomicBool,
    pub document: u64,
    pub generation: AtomicU64,
    pub operation: AtomicU64,
    pub search: AtomicU64,
    pub timeout: Duration,
}

#[derive(Clone)]
pub struct AutomationSession {
    pub(crate) inner: Arc<SessionInner>,
}

impl AutomationSession {
    pub fn open(options: OpenOptions) -> Result<Self, AutoError> {
        if options.timeout.is_zero() {
            return Err(AutoError::invalid_input("timeout must be non-zero"));
        }
        let path = std::fs::canonicalize(&options.path).map_err(|error| {
            AutoError::invalid_input(format!(
                "Input PDF {} is unavailable: {error}",
                options.path.display()
            ))
        })?;
        if !path.is_file() {
            return Err(AutoError::invalid_input("input path is not a regular file"));
        }
        let engine = Engine::spawn(1);
        let events = engine.events.clone();
        let document = DOCUMENT_IDS.fetch_add(1, Ordering::Relaxed);
        let generation = 1;
        engine.open_with_password(document, generation, path.clone(), options.password);
        let deadline = Instant::now() + options.timeout;
        let info = loop {
            let event = receive_event(&events, document, deadline, &AtomicBool::new(false))?;
            match event {
                Event::Opened {
                    document: id,
                    info,
                    ..
                } if id == document => break info,
                Event::Error {
                    document: id,
                    error,
                } if id == document => {
                    return Err(match error {
                        EngineError::PasswordRequired => AutoError::password_required(),
                        EngineError::PasswordRejected => AutoError::password_rejected(),
                        EngineError::InvalidDocument(message) | EngineError::Render(message) => {
                            AutoError::engine_message(message)
                        }
                    });
                }
                _ => {}
            }
        };
        Ok(Self {
            inner: Arc::new(SessionInner {
                engine,
                events,
                state: Mutex::new(SessionState {
                    info,
                    path,
                    revision: 0,
                    dirty: false,
                    can_undo: false,
                    can_redo: false,
                }),
                cancelled: AtomicBool::new(false),
                document,
                generation: AtomicU64::new(generation),
                operation: AtomicU64::new(1),
                search: AtomicU64::new(1),
                timeout: options.timeout,
            }),
        })
    }

    pub fn revision(&self) -> u64 {
        self.inner
            .state
            .lock()
            .map(|state| state.revision)
            .unwrap_or(0)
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
        self.inner.engine.cancel_detection();
        self.inner.engine.cancel_signing();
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

    pub(crate) fn ensure_active(&self) -> Result<(), AutoError> {
        if self.is_cancelled() {
            Err(AutoError::cancelled())
        } else {
            Ok(())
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

    pub(crate) fn deadline(&self) -> Instant {
        Instant::now() + self.inner.timeout
    }

    pub(crate) fn wait_file_done(&self, operation: u64) -> Result<(PathBuf, FileAction), AutoError> {
        let deadline = self.deadline();
        loop {
            match self.recv_event(deadline)? {
                Event::FileDone {
                    document,
                    operation: id,
                    path,
                    kind,
                } if document == self.inner.document && id == operation => {
                    return Ok((path, kind));
                }
                Event::FileError {
                    document,
                    operation: id,
                    message,
                } if document == self.inner.document && id == operation => {
                    return Err(AutoError::engine_message(message));
                }
                _ => {}
            }
        }
    }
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
    std::fs::metadata(path).map(|metadata| metadata.len()).unwrap_or(0)
}

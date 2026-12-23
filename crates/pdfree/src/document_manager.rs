//! DocumentManager: document identity, path, and open timing.

use crate::AppWindow;
use pdf_engine::Engine;

pub struct DocumentManager {
    pub document: u64,
    pub path: Option<std::path::PathBuf>,
    pub open_started: std::time::Instant,
}

impl DocumentManager {
    pub fn new() -> Self {
        Self {
            document: 0,
            path: None,
            open_started: std::time::Instant::now(),
        }
    }

    /// Begin opening a document on the background engine without touching UI widgets.
    /// Returns the new document id.
    pub fn start_open(
        &mut self,
        engine: &Engine,
        path: std::path::PathBuf,
        password: Option<String>,
    ) -> u64 {
        self.path = Some(path.clone());
        self.document += 1;
        let doc = self.document;
        self.open_started = std::time::Instant::now();
        engine.open_with_password(doc, 0, path, password);
        doc
    }

    /// Update the window header and status copy for the currently opening document.
    pub fn apply_open_ui(&self, ui: &AppWindow) {
        ui.set_status("Opening PDF…".into());
        ui.set_detail("Preparing the first page".into());
        if let Some(path) = &self.path {
            ui.set_document_name(
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .as_ref()
                    .into(),
            );
        }
    }

    /// Open a document with an optional password.
    /// Returns the new document id.
    pub fn open_password(
        &mut self,
        ui: &AppWindow,
        engine: &Engine,
        path: std::path::PathBuf,
        password: Option<String>,
    ) -> u64 {
        let doc = self.start_open(engine, path, password);
        self.apply_open_ui(ui);
        doc
    }

    /// Invalidate the current document (e.g. password cancelled).
    pub fn invalidate(&mut self) {
        self.document += 1;
        self.path = None;
    }
}

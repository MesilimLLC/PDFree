//! Form detection with preview/install semantics over the engine's
//! coordinator-owned scan. Detection never mutates the document in preview
//! mode; install mode applies one `CreateDetected` edit before the session
//! saves to the required output artifact.

use crate::{
    AutoError, AutomationSession, DetectFormsResult, DetectedFieldResult,
    DetectionConfidenceResult, external_pages,
};
use pdf_engine::Event;
use pdfree_protocol::FieldSpecWire;
use std::path::Path;

/// OCR languages with models packaged alongside PDFree. Keep in sync with
/// `language_model` in `crates/pdf-engine/src/detection.rs`, which is the
/// authoritative validation point inside the engine.
pub const PACKAGED_OCR_LANGUAGES: [&str; 2] = ["eng", "spa"];

/// Pages detection scans, in external 1-based numbering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DetectScope {
    Pages(Vec<usize>),
    Document,
}

impl AutomationSession {
    /// Scan for form fields and save the outcome to `output`.
    ///
    /// With `confirm` false the scan is preview-only: no fields are installed
    /// and the output is a copy without detection edits. With `confirm` true
    /// the candidates install as one undoable `CreateDetected` edit before
    /// saving. Either way the session continues on the saved output file,
    /// matching `save_as` semantics.
    pub fn detect_forms(
        &self,
        pages: DetectScope,
        confirm: bool,
        language: &str,
        output: &Path,
    ) -> Result<DetectFormsResult, AutoError> {
        if !PACKAGED_OCR_LANGUAGES.contains(&language) {
            return Err(AutoError::invalid_input(format!(
                "OCR language {language:?} is not packaged; use one of: {}",
                PACKAGED_OCR_LANGUAGES.join(", ")
            )));
        }
        crate::validate_new_output(output, "pdf")?;
        let _request = self.lock_request()?;
        self.ensure_active()?;
        let state = self.lock_state()?;
        let external_scope = match &pages {
            DetectScope::Pages(external) => external.clone(),
            DetectScope::Document => (1..=state.info.pages).collect(),
        };
        let internal = external_pages(&state, &external_scope)?;
        let document = self.inner.document;
        let generation = self.next_generation();
        let operation = self.next_operation();
        let revision = state.revision;
        // The state guard must not live across the OCR event loop — a scan
        // can take seconds and read-only queries on a cloned session would
        // otherwise block for its whole duration. The install handler
        // re-acquires the lock to apply its state update.
        drop(state);
        if !self.inner.engine.detect_fields_with_mode(
            document,
            revision,
            operation,
            generation,
            pdf_engine::DetectionRequest {
                pages: internal,
                language: language.to_owned(),
                install: confirm,
            },
        ) {
            return Err(AutoError::busy("PDF engine is busy"));
        }
        // The engine clears its detection cancel flag when accepting the
        // command, which swallows any cancel() that landed before dispatch.
        // Because cancel() raises the session flag first, re-asserting here
        // closes that window; a cancel landing afterwards sets the engine
        // flag directly and nothing clears it mid-scan.
        if self.is_cancelled() {
            self.inner.engine.cancel_detection();
        }

        let mut candidates = Vec::new();
        let mut saw_install_change = false;
        let deadline = self.deadline()?;
        // Detection resolves atomically in the engine: either the scan fails
        // or is cancelled (no fields are ever created) or completion emits
        // DetectionDone — after the one atomic install edit when installing.
        // A terminal event always arrives, so drain it even after the session
        // cancel flag rises; preempting would misreport a clean cancellation
        // as outcome-unknown.
        let never_cancelled = std::sync::atomic::AtomicBool::new(false);
        let (count, review_pages, cached_pages) = loop {
            let event = match crate::session::receive_event(
                &self.inner.events,
                self.inner.document,
                deadline,
                &never_cancelled,
            ) {
                Ok(event) => event,
                Err(error) => {
                    return Err(self.outcome_unknown_error(error, "detection"));
                }
            };
            match event {
                Event::DetectionCandidates {
                    document: id,
                    operation: event_operation,
                    candidates: found,
                    ..
                } if id == document && event_operation == operation => {
                    candidates = found
                        .iter()
                        .map(|field| DetectedFieldResult {
                            spec: FieldSpecWire::from(&field.spec),
                            confidence: DetectionConfidenceResult {
                                score: field.confidence.score,
                                origin: field.confidence.origin.into(),
                            },
                        })
                        .collect();
                }
                Event::Changed {
                    document: id,
                    operation: event_operation,
                    revision: new_revision,
                    info,
                    dirty,
                    can_undo,
                    can_redo,
                    ..
                } if id == document && event_operation == operation => {
                    if !confirm {
                        return Err(AutoError::engine(
                            "detection preview unexpectedly installed fields",
                        ));
                    }
                    saw_install_change = true;
                    let mut state = self.lock_state()?;
                    state.info = info;
                    state.revision = new_revision;
                    state.dirty = dirty;
                    state.can_undo = can_undo;
                    state.can_redo = can_redo;
                }
                Event::DetectionDone {
                    document: id,
                    operation: event_operation,
                    count,
                    review_pages,
                    cached_pages,
                    ..
                } if id == document && event_operation == operation => {
                    break (count, review_pages, cached_pages);
                }
                Event::FileError {
                    document: id,
                    operation: event_operation,
                    message,
                } if id == document && event_operation == operation => {
                    // engine_message exact-matches the genuine cancellation
                    // messages; substring matching would misclassify OCR
                    // execution failures ("OCR cancelled or exceeded its
                    // 30-second page limit.") as user cancellation.
                    return Err(AutoError::engine_message(message));
                }
                _ => {}
            }
        };

        if confirm && count > 0 && !saw_install_change && !self.is_cancelled() {
            return Err(self.outcome_unknown_error(
                AutoError::engine(
                    "detection completed without the atomic install edit the engine guarantees",
                ),
                "detection",
            ));
        }
        if self.is_cancelled() {
            // The scan itself finished, but the caller asked to abort before
            // the output artifact was produced; do not publish anything.
            return Err(AutoError::cancelled());
        }

        // Detection is done; the CLI contract requires an output artifact.
        // Save-as publishes through the same cancellation-aware output gate as
        // every other file operation and moves the session onto the output.
        let save_operation = self.next_operation();
        if !self
            .inner
            .engine
            .save_as(document, save_operation, output.to_path_buf(), vec![])
        {
            return Err(AutoError::busy("PDF engine is busy"));
        }
        let (path, _) = self.wait_file_done(save_operation)?;
        let revision = {
            let mut state = self.lock_state()?;
            state.path = path.clone();
            state.dirty = false;
            state.revision
        };

        let mut review_pages_external: Vec<u32> =
            review_pages.iter().map(|page| *page as u32 + 1).collect();
        review_pages_external.sort_unstable();
        review_pages_external.dedup();
        Ok(DetectFormsResult {
            revision,
            candidates,
            installed: confirm && count > 0,
            review_pages: review_pages_external,
            processed_pages: external_scope.iter().map(|page| *page as u32).collect(),
            cached_pages: cached_pages as u32,
            cancelled: false,
            output: path,
        })
    }
}

/// Validate the OCR language code before any document work. Kept as a small
/// helper so the CLI can prevalidate flags without opening a document.
pub fn validate_ocr_language(language: &str) -> Result<(), AutoError> {
    if PACKAGED_OCR_LANGUAGES.contains(&language) {
        Ok(())
    } else {
        Err(AutoError::invalid_input(format!(
            "OCR language {language:?} is not packaged; use one of: {}",
            PACKAGED_OCR_LANGUAGES.join(", ")
        )))
    }
}

use crate::save_lock::SaveLock;
use crate::{
    AutoError, AutomationSession, MutationResult, OutputResult, SplitFileResult, SplitResult,
    external_pages, file_size,
};
use pdf_engine::{EditCommand, Event};
use pdfree_protocol::{
    Diagnostic, EditOp, OpBatch, SignatureMarkWire, parse_annotation_id, parse_field_id,
};
use std::path::Path;
use viewer_core::{
    Annotation, FieldRef, FormEdit, HIGHLIGHT_DEFAULT_OPACITY, HIGHLIGHT_DEFAULT_RGB,
    SignatureFont, SignatureMark, TextRect, validate_pdf_name,
};

pub fn validate_new_output(path: &Path, extension: &str) -> Result<(), AutoError> {
    if !path.is_absolute() {
        return Err(AutoError::invalid_input(format!(
            "output path must be absolute: {}",
            path.display()
        )));
    }
    let actual = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or("");
    if !actual.eq_ignore_ascii_case(extension) {
        return Err(AutoError::invalid_input(format!(
            "output path must use the .{extension} extension"
        )));
    }
    let parent = path
        .parent()
        .ok_or_else(|| AutoError::invalid_input("output path has no parent directory"))?;
    if !parent.is_dir() {
        return Err(AutoError::invalid_input(format!(
            "output parent directory does not exist: {}",
            parent.display()
        )));
    }
    match std::fs::symlink_metadata(path) {
        Ok(_) => Err(AutoError::output_exists(format!(
            "output already exists: {}",
            path.display()
        ))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(AutoError::invalid_input(format!(
            "could not inspect output path {}: {error}",
            path.display()
        ))),
    }
}

fn not_secure_redaction_warning() -> Diagnostic {
    Diagnostic::warning(
        "not_secure_redaction",
        "Removing or extracting pages does not securely redact their content or metadata.",
    )
}

fn require_absolute_file(path: &Path, extension: &str, what: &str) -> Result<(), AutoError> {
    if !path.is_absolute() {
        return Err(AutoError::invalid_input(format!(
            "{what} path must be absolute: {}",
            path.display()
        )));
    }
    if !path.is_file() {
        return Err(AutoError::invalid_input(format!(
            "{what} file does not exist: {}",
            path.display()
        )));
    }
    if !path
        .extension()
        .and_then(|value| value.to_str())
        .is_some_and(|value| value.eq_ignore_ascii_case(extension))
    {
        return Err(AutoError::invalid_input(format!(
            "{what} path must use the .{extension} extension"
        )));
    }
    Ok(())
}

pub(crate) fn field_ref(text: &str) -> Result<FieldRef, AutoError> {
    let (page, field, widget) = parse_field_id(text)
        .map_err(|error| AutoError::invalid_input(format!("invalid field_id: {error}")))?;
    Ok(FieldRef {
        field: i32::try_from(field)
            .map_err(|_| AutoError::invalid_input("field ID exceeds the supported range"))?,
        widget: i32::try_from(widget)
            .map_err(|_| AutoError::invalid_input("widget ID exceeds the supported range"))?,
        page: (page - 1) as usize,
    })
}

fn annotation_target(text: &str, pages: Option<usize>) -> Result<(usize, usize, u32), AutoError> {
    let (page, ordinal) = parse_annotation_id(text)
        .map_err(|error| AutoError::invalid_input(format!("invalid annotation_id: {error}")))?;
    if pages.is_some_and(|pages| page as usize > pages) {
        return Err(AutoError::invalid_input(format!(
            "annotation page {page} is outside the document"
        )));
    }
    Ok(((page - 1) as usize, ordinal as usize, page))
}

fn checked_external_pages(
    pages: &[u32],
    total: Option<usize>,
    operation: &str,
) -> Result<(Vec<usize>, Vec<u32>), AutoError> {
    if pages.is_empty() {
        return Err(AutoError::invalid_input(format!(
            "{operation} requires at least one page"
        )));
    }
    let mut seen = std::collections::HashSet::new();
    let mut internal = Vec::new();
    let mut external = Vec::new();
    for page in pages {
        if *page == 0 || total.is_some_and(|total| *page as usize > total) {
            let range = total.map_or_else(
                || "the document's current page range".to_owned(),
                |total| format!("the 1..={total} page range"),
            );
            return Err(AutoError::invalid_input(format!(
                "{operation} page {page} is outside {range}"
            )));
        }
        if !seen.insert(*page) {
            return Err(AutoError::invalid_input(format!(
                "{operation} contains duplicate page {page}"
            )));
        }
        internal.push((*page - 1) as usize);
        external.push(*page);
    }
    Ok((internal, external))
}

fn signature_mark(mark: &SignatureMarkWire) -> Result<SignatureMark, AutoError> {
    match mark {
        // The v1 wire op does not expose font choice; typed marks always use
        // the default font (Caveat). Glyph coverage is validated here so an
        // unsupported character is a structured invalid_input rejection before
        // dispatch rather than a mid-edit engine failure; the placement path
        // encodes with the same routine, so the outcomes cannot disagree.
        SignatureMarkWire::Typed { text } => {
            let font = SignatureFont::default();
            pdf_engine::typed_signature_coverage(text, font).map_err(AutoError::invalid_input)?;
            Ok(SignatureMark::Typed(text.clone(), font))
        }
        SignatureMarkWire::Strokes { strokes } => Ok(SignatureMark::Strokes(strokes.clone())),
        SignatureMarkWire::Clear => Ok(SignatureMark::Empty),
        SignatureMarkWire::ImagePath { path } => {
            require_absolute_file(path, "png", "signature image").or_else(|_| {
                require_absolute_file(path, "jpg", "signature image")
                    .or_else(|_| require_absolute_file(path, "jpeg", "signature image"))
            })?;
            let length = std::fs::metadata(path)
                .map_err(|error| {
                    AutoError::invalid_input(format!("signature image unavailable: {error}"))
                })?
                .len();
            if length > 4 * 1024 * 1024 {
                return Err(AutoError::invalid_input(
                    "signature image exceeds the 4 MiB limit",
                ));
            }
            let bytes = std::fs::read(path).map_err(|error| {
                AutoError::invalid_input(format!("signature image could not be read: {error}"))
            })?;
            viewer_core::signature_image_size(&bytes).map_err(AutoError::invalid_input)?;
            Ok(SignatureMark::Image(bytes))
        }
    }
}

fn convert_operation(
    operation: &EditOp,
    pages: Option<usize>,
) -> Result<(EditCommand, Vec<u32>, bool), AutoError> {
    // The boolean is true for annotation/form permission and false for assembly permission.
    match operation {
        EditOp::AddNote { page, x, y, text } => {
            if *page == 0 || pages.is_some_and(|pages| *page as usize > pages) {
                return Err(AutoError::invalid_input(format!(
                    "add_note page {page} is outside the document"
                )));
            }
            Ok((
                EditCommand::Add(Annotation::Note {
                    page: (*page - 1) as usize,
                    x: *x,
                    y: *y,
                    text: text.clone(),
                }),
                vec![*page],
                true,
            ))
        }
        EditOp::UpdateNote {
            annotation_id,
            text,
        } => {
            let (page, ordinal, external) = annotation_target(annotation_id, pages)?;
            Ok((
                EditCommand::UpdateNote {
                    page,
                    ordinal,
                    text: text.clone(),
                },
                vec![external],
                true,
            ))
        }
        EditOp::DeleteAnnotation { annotation_id } => {
            let (page, ordinal, external) = annotation_target(annotation_id, pages)?;
            Ok((
                EditCommand::DeleteAnnotation { page, ordinal },
                vec![external],
                true,
            ))
        }
        EditOp::AddHighlight {
            page,
            rects,
            rgb,
            opacity,
        } => {
            if *page == 0 || pages.is_some_and(|pages| *page as usize > pages) {
                return Err(AutoError::invalid_input(format!(
                    "add_highlight page {page} is outside the document"
                )));
            }
            Ok((
                EditCommand::Add(Annotation::Highlight {
                    page: (*page - 1) as usize,
                    // Color and opacity are creation-time state: embedding them
                    // here keeps a colored highlight one undo entry instead of
                    // chaining a recolor edit. Omitted values use the viewer
                    // defaults; set_highlight_color recolors afterwards.
                    rgb: rgb
                        .map(|color| {
                            [
                                color[0] as f32 / 255.0,
                                color[1] as f32 / 255.0,
                                color[2] as f32 / 255.0,
                            ]
                        })
                        .unwrap_or(HIGHLIGHT_DEFAULT_RGB),
                    opacity: opacity.unwrap_or(HIGHLIGHT_DEFAULT_OPACITY),
                    rects: rects
                        .iter()
                        .copied()
                        .map(TextRect::try_from)
                        .collect::<Result<Vec<_>, _>>()
                        .map_err(|error| AutoError::invalid_input(error.to_string()))?,
                }),
                vec![*page],
                true,
            ))
        }
        EditOp::SetHighlightColor { annotation_id, rgb } => {
            let (page, ordinal, external) = annotation_target(annotation_id, pages)?;
            Ok((
                EditCommand::Color {
                    page,
                    ordinal,
                    rgb: [
                        rgb[0] as f32 / 255.0,
                        rgb[1] as f32 / 255.0,
                        rgb[2] as f32 / 255.0,
                    ],
                },
                vec![external],
                true,
            ))
        }
        EditOp::SetFieldValue { field_id, value } => {
            let reference = field_ref(field_id)?;
            if pages.is_some_and(|pages| reference.page >= pages) {
                return Err(AutoError::invalid_input(
                    "field page is outside the document",
                ));
            }
            Ok((
                EditCommand::Form(FormEdit::SetValue {
                    id: reference,
                    value: value.clone().into(),
                }),
                vec![reference.page as u32 + 1],
                true,
            ))
        }
        EditOp::CreateField { spec } => {
            let spec = viewer_core::FieldSpec::try_from(spec.clone())
                .map_err(|error| AutoError::invalid_input(error.to_string()))?;
            if pages.is_some_and(|pages| spec.page >= pages) {
                return Err(AutoError::invalid_input(
                    "created field page is outside the document",
                ));
            }
            let external = spec.page as u32 + 1;
            Ok((
                EditCommand::Form(FormEdit::Create(vec![spec])),
                vec![external],
                true,
            ))
        }
        EditOp::UpdateField { field_id, spec } => {
            let reference = field_ref(field_id)?;
            let spec = viewer_core::FieldSpec::try_from(spec.clone())
                .map_err(|error| AutoError::invalid_input(error.to_string()))?;
            if pages.is_some_and(|pages| reference.page >= pages || spec.page >= pages) {
                return Err(AutoError::invalid_input(
                    "field page is outside the document",
                ));
            }
            Ok((
                EditCommand::Form(FormEdit::Update {
                    id: reference,
                    spec,
                }),
                vec![reference.page as u32 + 1],
                true,
            ))
        }
        EditOp::DeleteField { field_id } => {
            let reference = field_ref(field_id)?;
            if pages.is_some_and(|pages| reference.page >= pages) {
                return Err(AutoError::invalid_input(
                    "field page is outside the document",
                ));
            }
            Ok((
                EditCommand::Form(FormEdit::Delete(reference)),
                vec![reference.page as u32 + 1],
                true,
            ))
        }
        EditOp::ConfirmField { field_id } => {
            let reference = field_ref(field_id)?;
            if pages.is_some_and(|pages| reference.page >= pages) {
                return Err(AutoError::invalid_input(
                    "field page is outside the document",
                ));
            }
            Ok((
                EditCommand::Form(FormEdit::Confirm(reference)),
                vec![reference.page as u32 + 1],
                true,
            ))
        }
        EditOp::RotatePages {
            pages: selected,
            degrees,
        } => {
            let (internal, external) = checked_external_pages(selected, pages, "rotate_pages")?;
            Ok((
                EditCommand::Rotate {
                    pages: internal,
                    degrees: *degrees,
                },
                external,
                false,
            ))
        }
        EditOp::MovePage { page, to } => {
            let (mut source, _) = checked_external_pages(&[*page], pages, "move_page")?;
            let (mut target, _) = checked_external_pages(&[*to], pages, "move_page")?;
            Ok((
                EditCommand::Move {
                    page: source.remove(0),
                    to: target.remove(0),
                },
                vec![*page, *to],
                false,
            ))
        }
        EditOp::DeletePages { pages: selected } => {
            let (internal, external) = checked_external_pages(selected, pages, "delete_pages")?;
            if pages.is_some_and(|pages| internal.len() == pages) {
                return Err(AutoError::invalid_input(
                    "a PDF must keep at least one page",
                ));
            }
            Ok((
                EditCommand::DeletePages { pages: internal },
                external,
                false,
            ))
        }
        EditOp::InsertBlank { after_page } => {
            if pages.is_some_and(|pages| *after_page as usize > pages) {
                return Err(AutoError::invalid_input(
                    "insert_blank after_page is outside the document",
                ));
            }
            Ok((
                EditCommand::Blank {
                    at: *after_page as usize,
                },
                vec![after_page.saturating_add(1).max(1)],
                false,
            ))
        }
        EditOp::InsertPdf { after_page, paths } => {
            if pages.is_some_and(|pages| *after_page as usize > pages) {
                return Err(AutoError::invalid_input(
                    "insert_pdf after_page is outside the document",
                ));
            }
            for path in paths {
                require_absolute_file(path, "pdf", "inserted PDF")?;
            }
            Ok((
                EditCommand::Insert {
                    paths: paths.clone(),
                    at: *after_page as usize,
                },
                vec![],
                false,
            ))
        }
        EditOp::MergePdf { paths } => {
            for path in paths {
                require_absolute_file(path, "pdf", "merged PDF")?;
            }
            Ok((
                EditCommand::Append {
                    paths: paths.clone(),
                },
                vec![],
                false,
            ))
        }
        EditOp::PlaceVisualSignature { field_id, mark } => {
            let reference = field_ref(field_id)?;
            if pages.is_some_and(|pages| reference.page >= pages) {
                return Err(AutoError::invalid_input(
                    "field page is outside the document",
                ));
            }
            Ok((
                EditCommand::Form(FormEdit::SetVisualSignature {
                    id: reference,
                    mark: signature_mark(mark)?,
                }),
                vec![reference.page as u32 + 1],
                true,
            ))
        }
        EditOp::Undo | EditOp::Redo => {
            unreachable!("history operations are handled before conversion")
        }
    }
}

impl AutomationSession {
    pub fn apply_ops(&self, batch: &OpBatch) -> Result<MutationResult, AutoError> {
        batch
            .validate()
            .map_err(|error| AutoError::invalid_input(error.to_string()))?;
        let _request = self.lock_request()?;
        self.ensure_active()?;
        let state = self.lock_state()?;
        let operation_count = batch.operations.len();
        let diagnostics = if batch
            .operations
            .iter()
            .any(|operation| matches!(operation, EditOp::DeletePages { .. }))
        {
            vec![not_secure_redaction_warning()]
        } else {
            Vec::new()
        };
        let (command, mut changed_pages) = if operation_count == 1 {
            match &batch.operations[0] {
                EditOp::Undo => (EditCommand::Undo, vec![]),
                EditOp::Redo => (EditCommand::Redo, vec![]),
                operation => {
                    let (command, changed, form_or_annotation) =
                        convert_operation(operation, Some(state.info.pages))?;
                    if form_or_annotation {
                        if !state.info.can_annotate && !state.info.can_form {
                            return Err(AutoError::permission_denied(
                                "This PDF does not permit annotation or form editing",
                            ));
                        }
                    } else if !state.info.can_assemble {
                        return Err(AutoError::permission_denied(
                            "This PDF does not permit page assembly",
                        ));
                    }
                    (EditCommand::Batch(vec![command]), changed)
                }
            }
        } else {
            let mut commands = Vec::with_capacity(operation_count);
            let mut changed_pages = Vec::new();
            let mut needs_form_or_annotation = false;
            let mut needs_assembly = false;
            for operation in &batch.operations {
                let (command, changed, form_or_annotation) = convert_operation(operation, None)?;
                commands.push(command);
                changed_pages.extend(changed);
                needs_form_or_annotation |= form_or_annotation;
                needs_assembly |= !form_or_annotation;
            }
            if needs_form_or_annotation && !state.info.can_annotate && !state.info.can_form {
                return Err(AutoError::permission_denied(
                    "This PDF does not permit annotation or form editing",
                ));
            }
            if needs_assembly && !state.info.can_assemble {
                return Err(AutoError::permission_denied(
                    "This PDF does not permit page assembly",
                ));
            }
            (EditCommand::Batch(commands), changed_pages)
        };
        changed_pages.sort_unstable();
        changed_pages.dedup();
        let document = self.inner.document;
        let revision = state.revision;
        let operation = self.next_operation();
        let generation = self.next_generation();
        // The state guard must not live across the edit event loop; read-only
        // queries on a cloned session would otherwise block for the whole
        // mutation. The Changed handler re-acquires the lock to apply its
        // state update.
        drop(state);
        if !self
            .inner
            .engine()
            .edit(document, revision, operation, generation, command)
        {
            return Err(AutoError::busy("PDF engine is busy"));
        }
        let deadline = self.deadline()?;
        loop {
            let event = match self.recv_event(deadline) {
                Ok(event) => event,
                Err(error) => {
                    return Err(self.outcome_unknown_error(error, "edit"));
                }
            };
            match event {
                Event::Changed {
                    document: id,
                    operation: event_operation,
                    revision: new_revision,
                    info,
                    dirty,
                    can_undo,
                    can_redo,
                    focus_page,
                    ..
                } if id == document && event_operation == operation => {
                    {
                        let mut state = self.lock_state()?;
                        state.info = info;
                        state.revision = new_revision;
                        state.dirty = dirty;
                        state.can_undo = can_undo;
                        state.can_redo = can_redo;
                    }
                    return Ok(MutationResult {
                        revision: new_revision,
                        dirty,
                        can_undo,
                        can_redo,
                        focus_page: focus_page.map(|p| p as u32 + 1),
                        changed_pages,
                        operation_count,
                        diagnostics,
                    });
                }
                Event::FileError {
                    document: id,
                    operation: event_operation,
                    message,
                } if id == document && event_operation == operation => {
                    return Err(AutoError::engine_message(message));
                }
                _ => {}
            }
        }
    }

    pub fn undo(&self) -> Result<MutationResult, AutoError> {
        self.apply_ops(&OpBatch {
            schema_version: pdfree_protocol::OP_SCHEMA_VERSION,
            operations: vec![EditOp::Undo],
        })
    }

    pub fn redo(&self) -> Result<MutationResult, AutoError> {
        self.apply_ops(&OpBatch {
            schema_version: pdfree_protocol::OP_SCHEMA_VERSION,
            operations: vec![EditOp::Redo],
        })
    }

    pub fn save(&self) -> Result<OutputResult, AutoError> {
        let _request = self.lock_request()?;
        self.ensure_active()?;
        // Brief lock only: the guard must not live across wait_file_done,
        // or read-only queries on a cloned session would block for the whole
        // file operation. State updates re-acquire it after completion.
        // Held until the new file's stamp is recorded, so that no other process
        // can write between the check and the save.
        let saving = SaveLock::acquire(&self.path(), self.deadline()?, &self.inner.cancelled)?;
        let revision = {
            let state = self.lock_state()?;
            state.ensure_unchanged_on_disk()?;
            state.revision
        };
        let document = self.inner.document;
        let operation = self.next_operation();
        if !self.inner.engine().save(document, operation) {
            return Err(AutoError::busy("PDF engine is busy"));
        }
        // Once the operation is dispatched the lock must stay held until the
        // engine reaches a terminal state. On success that is the recorded
        // stamp below. On failure the lock moves into the session — but only
        // when the outcome is unknown, because then a write can still land.
        // A known failure has no write left to land, and keeping the lock
        // would make this session's own retry contend with itself.
        let done = match self.wait_file_done(operation) {
            Ok(done) => done,
            Err(error) => {
                if self.is_outcome_unknown() {
                    self.retain_save_lock(saving);
                }
                return Err(error);
            }
        };
        // A clean document saved under its own name writes nothing, so the
        // recorded stamp stays as it is: re-reading metadata here would adopt
        // any external modification as the clean baseline.
        if done.written {
            let mut state = self.lock_state()?;
            state.saved_to(done.path.clone(), done.stamp);
        }
        drop(saving);
        let path = done.path;
        Ok(OutputResult {
            bytes: file_size(&path),
            output: path,
            action: "save".into(),
            revision,
            diagnostics: Vec::new(),
        })
    }

    pub fn save_as(&self, output: &Path) -> Result<OutputResult, AutoError> {
        validate_new_output(output, "pdf")?;
        let _request = self.lock_request()?;
        self.ensure_active()?;
        // Brief lock only: the guard must not live across wait_file_done,
        // or read-only queries on a cloned session would block for the whole
        // file operation. State updates re-acquire it after completion.
        let revision = self.lock_state()?.revision;
        let document = self.inner.document;
        let operation = self.next_operation();
        if !self
            .inner
            .engine()
            .save_as(document, operation, output.to_path_buf(), vec![])
        {
            return Err(AutoError::busy("PDF engine is busy"));
        }
        let done = self.wait_file_done(operation)?;
        {
            let mut state = self.lock_state()?;
            state.saved_to(done.path.clone(), done.stamp);
        }
        let path = done.path;
        Ok(OutputResult {
            bytes: file_size(&path),
            output: path,
            action: "save_as".into(),
            revision,
            diagnostics: Vec::new(),
        })
    }

    pub fn rename(&self, name: &str) -> Result<OutputResult, AutoError> {
        self.rename_impl(name, false)
    }

    /// Rename the document, failing while it still has unsaved edits. The
    /// dirty check runs under the same request lock that serializes every
    /// mutation, immediately before dispatch: a concurrent `apply_ops` either
    /// completed first (and the edit is visible here) or queues behind this
    /// rename. Checking before taking the lock — as callers otherwise must —
    /// leaves a window where an in-flight edit lands after the check and is
    /// published by the rename unnoticed.
    pub fn rename_if_clean(&self, name: &str) -> Result<OutputResult, AutoError> {
        self.rename_impl(name, true)
    }

    fn rename_impl(&self, name: &str, require_clean: bool) -> Result<OutputResult, AutoError> {
        let valid_name = validate_pdf_name(name).map_err(AutoError::invalid_input)?;
        let _request = self.lock_request()?;
        self.ensure_active()?;
        // A rename publishes the session's bytes and destroys the file as it
        // exists on disk, so it needs the same stale gate and interprocess
        // lock as a save: another program's changes since the load must never
        // be erased silently, and no other writer may slip between the check
        // and the publication. The lock discipline matches save() — held
        // across the operation, retained only when the outcome is unknown.
        // The dirty check is session-internal state, serialized by the
        // request lock alone — running it before lock acquisition keeps a
        // refusal from waiting on (or creating) the interprocess lock at all.
        if require_clean {
            let state = self.lock_state()?;
            if state.dirty {
                return Err(AutoError::invalid_input(
                    "the document has unsaved edits; save or discard them before renaming",
                ));
            }
        }
        let saving = SaveLock::acquire(&self.path(), self.deadline()?, &self.inner.cancelled)?;
        let revision = {
            let state = self.lock_state()?;
            state.ensure_unchanged_on_disk()?;
            state.revision
        };
        let document = self.inner.document;
        let operation = self.next_operation();
        if !self.inner.engine().rename(document, operation, valid_name) {
            return Err(AutoError::busy("PDF engine is busy"));
        }
        let done = match self.wait_file_done(operation) {
            Ok(done) => done,
            Err(error) => {
                if self.is_outcome_unknown() {
                    self.retain_save_lock(saving);
                }
                return Err(error);
            }
        };
        // A rename that resolves to the existing name writes nothing. The
        // engine reports written=false then, and the previously recorded
        // stamp is left in place: re-reading metadata here would adopt any
        // external modification as the clean baseline.
        if done.written {
            let mut state = self.lock_state()?;
            state.saved_to(done.path.clone(), done.stamp);
        }
        let path = done.path;
        Ok(OutputResult {
            bytes: file_size(&path),
            output: path,
            action: "rename".into(),
            revision,
            diagnostics: Vec::new(),
        })
    }

    pub fn extract(&self, pages: &[usize], output: &Path) -> Result<OutputResult, AutoError> {
        validate_new_output(output, "pdf")?;
        let _request = self.lock_request()?;
        self.ensure_active()?;
        let state = self.lock_state()?;
        if !(state.info.can_copy && state.info.can_assemble) {
            return Err(AutoError::permission_denied(
                "This PDF does not permit page extraction",
            ));
        }
        let internal = external_pages(&state, pages)?;
        let revision = state.revision;
        let document = self.inner.document;
        drop(state);
        let operation = self.next_operation();
        if !self.inner.engine().extract(
            document,
            revision,
            operation,
            output.to_path_buf(),
            internal,
        ) {
            return Err(AutoError::busy("PDF engine is busy"));
        }
        let done = self.wait_file_done(operation)?;
        let path = done.path;
        Ok(OutputResult {
            bytes: file_size(&path),
            output: path,
            action: "extract".into(),
            revision,
            diagnostics: vec![not_secure_redaction_warning()],
        })
    }

    pub fn split(&self, after_page: usize, directory: &Path) -> Result<SplitResult, AutoError> {
        if !directory.is_absolute() || !directory.is_dir() {
            return Err(AutoError::invalid_input(
                "split directory must be an existing absolute directory",
            ));
        }
        let _request = self.lock_request()?;
        self.ensure_active()?;
        let state = self.lock_state()?;
        if !(state.info.can_copy && state.info.can_assemble) {
            return Err(AutoError::permission_denied(
                "This PDF does not permit page splitting",
            ));
        }
        if after_page == 0 || after_page >= state.info.pages {
            return Err(AutoError::invalid_input(
                "split after_page must leave pages in both output PDFs",
            ));
        }
        let revision = state.revision;
        // The part-2 page range describes the document as dispatched, so the
        // page count is captured here rather than re-read after the split.
        let total_pages = state.info.pages;
        let stem = state
            .path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .ok_or_else(|| AutoError::invalid_input("input PDF filename is not valid Unicode"))?
            .to_owned();
        let files = vec![
            directory.join(format!("{stem}-part-1.pdf")),
            directory.join(format!("{stem}-part-2.pdf")),
        ];
        for file in &files {
            validate_new_output(file, "pdf")?;
        }
        let document = self.inner.document;
        drop(state);
        let operation = self.next_operation();
        if !self.inner.engine().split(
            document,
            revision,
            operation,
            directory.to_path_buf(),
            after_page - 1,
        ) {
            return Err(AutoError::busy("PDF engine is busy"));
        }
        self.wait_file_done(operation)?;
        let files = files
            .iter()
            .map(|path| {
                let first = if path == &files[0] { 1 } else { after_page + 1 };
                let last = if path == &files[0] {
                    after_page
                } else {
                    total_pages
                };
                SplitFileResult {
                    path: path.clone(),
                    bytes: file_size(path),
                    pages: (first..=last).map(|page| page as u32).collect(),
                }
            })
            .collect();
        Ok(SplitResult {
            directory: directory.to_path_buf(),
            files,
            revision,
            diagnostics: vec![not_secure_redaction_warning()],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::Duration;

    fn fixture(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/corpus")
            .join(name)
    }

    fn session() -> AutomationSession {
        AutomationSession::open(crate::OpenOptions {
            path: fixture("blank.pdf"),
            password: None,
            timeout: Duration::from_secs(5),
            open_timeout: None,
        })
        .unwrap()
    }

    #[test]
    fn merge_batch_appends_in_sequence_and_accepts_later_new_page_edits() {
        let pdf = fixture("blank.pdf");
        let session = session();
        let result = session
            .apply_ops(&OpBatch {
                schema_version: pdfree_protocol::OP_SCHEMA_VERSION,
                operations: vec![
                    EditOp::MergePdf {
                        paths: vec![pdf.clone()],
                    },
                    EditOp::MergePdf { paths: vec![pdf] },
                    EditOp::AddNote {
                        page: 3,
                        x: 10.0,
                        y: 10.0,
                        text: "appended page".into(),
                    },
                ],
            })
            .unwrap();

        assert_eq!(session.info().unwrap().pages, 3);
        assert_eq!(result.changed_pages, vec![3]);

        let rotated = session
            .apply_ops(&OpBatch {
                schema_version: pdfree_protocol::OP_SCHEMA_VERSION,
                operations: vec![EditOp::RotatePages {
                    pages: vec![3, 1],
                    degrees: 90,
                }],
            })
            .unwrap();
        assert_eq!(rotated.changed_pages, vec![1, 3]);

        let deleted = session
            .apply_ops(&OpBatch {
                schema_version: pdfree_protocol::OP_SCHEMA_VERSION,
                operations: vec![EditOp::DeletePages { pages: vec![3] }],
            })
            .unwrap();
        assert_eq!(deleted.diagnostics[0].code, "not_secure_redaction");
    }

    #[test]
    fn an_edit_timeout_invalidates_the_session() {
        let session = session();
        let error = session.outcome_unknown_error(
            AutoError::timeout("timed out waiting for the PDF engine"),
            "edit",
        );

        assert_eq!(error.code, pdfree_protocol::ERR_TIMEOUT);
        assert!(!error.retryable);
        let recovery = session.info().unwrap_err();
        assert_eq!(recovery.code, pdfree_protocol::ERR_STALE_REVISION);
        assert!(!recovery.retryable);
    }

    #[test]
    fn field_xrefs_above_i32_are_rejected_as_invalid_input() {
        assert_eq!(
            field_ref("1:2147483648:1").unwrap_err().code,
            pdfree_protocol::ERR_INVALID_INPUT
        );
    }

    #[test]
    fn standalone_note_and_highlight_reject_pages_outside_the_document() {
        let note = EditOp::AddNote {
            page: 2,
            x: 1.0,
            y: 1.0,
            text: "note".into(),
        };
        let highlight = EditOp::AddHighlight {
            page: 2,
            rects: vec![],
            rgb: None,
            opacity: None,
        };
        assert_eq!(
            convert_operation(&note, Some(1)).unwrap_err().code,
            pdfree_protocol::ERR_INVALID_INPUT
        );
        assert_eq!(
            convert_operation(&highlight, Some(1)).unwrap_err().code,
            pdfree_protocol::ERR_INVALID_INPUT
        );
    }
}

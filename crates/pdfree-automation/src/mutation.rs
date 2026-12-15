use crate::{
    AutoError, AutomationSession, MutationResult, OutputResult, SplitResult, external_pages,
    file_size,
};
use pdf_engine::{EditCommand, Event, FileAction};
use pdfree_protocol::{
    EditOp, OpBatch, SignatureMarkWire, parse_annotation_id, parse_field_id,
};
use std::path::{Path, PathBuf};
use viewer_core::{Annotation, FieldRef, FormEdit, SignatureMark, TextRect, validate_pdf_name};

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

fn field_ref(text: &str) -> Result<FieldRef, AutoError> {
    let (page, field, widget) = parse_field_id(text).map_err(|error| {
        AutoError::invalid_input(format!("invalid field_id: {error}"))
    })?;
    Ok(FieldRef {
        field: field as i32,
        widget: widget as i32,
        page: (page - 1) as usize,
    })
}

fn annotation_target(text: &str, pages: usize) -> Result<(usize, usize, u32), AutoError> {
    let (page, ordinal) = parse_annotation_id(text).map_err(|error| {
        AutoError::invalid_input(format!("invalid annotation_id: {error}"))
    })?;
    if page as usize > pages {
        return Err(AutoError::invalid_input(format!(
            "annotation page {page} is outside the document"
        )));
    }
    Ok(((page - 1) as usize, ordinal as usize, page))
}

fn checked_external_pages(
    pages: &[u32],
    total: usize,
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
        if *page == 0 || *page as usize > total {
            return Err(AutoError::invalid_input(format!(
                "{operation} page {page} is outside the 1..={total} page range"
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
        SignatureMarkWire::Typed { text } => Ok(SignatureMark::Typed(text.clone())),
        SignatureMarkWire::Strokes { strokes } => Ok(SignatureMark::Strokes(strokes.clone())),
        SignatureMarkWire::Clear => Ok(SignatureMark::Empty),
        SignatureMarkWire::ImagePath { path } => {
            require_absolute_file(path, "png", "signature image").or_else(|_| {
                require_absolute_file(path, "jpg", "signature image").or_else(|_| {
                    require_absolute_file(path, "jpeg", "signature image")
                })
            })?;
            let length = std::fs::metadata(path)
                .map_err(|error| AutoError::invalid_input(format!("signature image unavailable: {error}")))?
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
    pages: usize,
) -> Result<(EditCommand, Vec<u32>, bool), AutoError> {
    // The boolean is true for annotation/form permission and false for assembly permission.
    match operation {
        EditOp::AddNote { page, x, y, text } => Ok((
            EditCommand::Add(Annotation::Note {
                page: (*page - 1) as usize,
                x: *x,
                y: *y,
                text: text.clone(),
            }),
            vec![*page],
            true,
        )),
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
        EditOp::AddHighlight { page, rects } => Ok((
            EditCommand::Add(Annotation::Highlight {
                page: (*page - 1) as usize,
                rects: rects
                    .iter()
                    .copied()
                    .map(TextRect::try_from)
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|error| AutoError::invalid_input(error.to_string()))?,
            }),
            vec![*page],
            true,
        )),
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
            if reference.page >= pages {
                return Err(AutoError::invalid_input("field page is outside the document"));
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
            if spec.page >= pages {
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
            if reference.page >= pages || spec.page >= pages {
                return Err(AutoError::invalid_input("field page is outside the document"));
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
            if reference.page >= pages {
                return Err(AutoError::invalid_input("field page is outside the document"));
            }
            Ok((
                EditCommand::Form(FormEdit::Delete(reference)),
                vec![reference.page as u32 + 1],
                true,
            ))
        }
        EditOp::ConfirmField { field_id } => {
            let reference = field_ref(field_id)?;
            if reference.page >= pages {
                return Err(AutoError::invalid_input("field page is outside the document"));
            }
            Ok((
                EditCommand::Form(FormEdit::Confirm(reference)),
                vec![reference.page as u32 + 1],
                true,
            ))
        }
        EditOp::RotatePages { pages: selected, degrees } => {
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
            if internal.len() == pages {
                return Err(AutoError::invalid_input(
                    "a PDF must keep at least one page",
                ));
            }
            Ok((EditCommand::DeletePages { pages: internal }, external, false))
        }
        EditOp::InsertBlank { after_page } => {
            if *after_page as usize > pages {
                return Err(AutoError::invalid_input(
                    "insert_blank after_page is outside the document",
                ));
            }
            Ok((
                EditCommand::Blank {
                    at: *after_page as usize,
                },
                vec![(*after_page + 1).max(1)],
                false,
            ))
        }
        EditOp::InsertPdf { after_page, paths } => {
            if *after_page as usize > pages {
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
                EditCommand::Insert {
                    paths: paths.clone(),
                    at: pages,
                },
                vec![],
                false,
            ))
        }
        EditOp::PlaceVisualSignature { field_id, mark } => {
            let reference = field_ref(field_id)?;
            if reference.page >= pages {
                return Err(AutoError::invalid_input("field page is outside the document"));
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
        EditOp::Undo | EditOp::Redo => unreachable!("history operations are handled before conversion"),
    }
}

impl AutomationSession {
    pub fn apply_ops(&self, batch: &OpBatch) -> Result<MutationResult, AutoError> {
        self.ensure_active()?;
        batch
            .validate()
            .map_err(|error| AutoError::invalid_input(error.to_string()))?;
        let mut state = self.lock_state()?;
        let operation_count = batch.operations.len();
        let (command, changed_pages) = if operation_count == 1 {
            match &batch.operations[0] {
                EditOp::Undo => (EditCommand::Undo, vec![]),
                EditOp::Redo => (EditCommand::Redo, vec![]),
                operation => {
                    let (command, changed, form_or_annotation) =
                        convert_operation(operation, state.info.pages)?;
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
                let (command, changed, form_or_annotation) =
                    convert_operation(operation, state.info.pages)?;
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
            changed_pages.sort_unstable();
            changed_pages.dedup();
            (EditCommand::Batch(commands), changed_pages)
        };
        let document = self.inner.document;
        let revision = state.revision;
        let operation = self.next_operation();
        let generation = self.next_generation();
        if !self
            .inner
            .engine
            .edit(document, revision, operation, generation, command)
        {
            return Err(AutoError::busy("PDF engine is busy"));
        }
        let deadline = self.deadline();
        loop {
            match self.recv_event(deadline)? {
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
                    state.info = info;
                    state.revision = new_revision;
                    state.dirty = dirty;
                    state.can_undo = can_undo;
                    state.can_redo = can_redo;
                    return Ok(MutationResult {
                        revision: new_revision,
                        dirty,
                        can_undo,
                        can_redo,
                        focus_page: Some(focus_page as u32 + 1),
                        changed_pages,
                        operation_count,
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
        self.ensure_active()?;
        let mut state = self.lock_state()?;
        let document = self.inner.document;
        let revision = state.revision;
        let operation = self.next_operation();
        if !self.inner.engine.save(document, operation) {
            return Err(AutoError::busy("PDF engine is busy"));
        }
        let (path, _) = self.wait_file_done(operation)?;
        state.dirty = false;
        Ok(OutputResult {
            bytes: file_size(&path),
            output: path,
            action: "save".into(),
            revision,
        })
    }

    pub fn save_as(&self, output: &Path) -> Result<OutputResult, AutoError> {
        self.ensure_active()?;
        validate_new_output(output, "pdf")?;
        let mut state = self.lock_state()?;
        let document = self.inner.document;
        let revision = state.revision;
        let operation = self.next_operation();
        if !self
            .inner
            .engine
            .save_as(document, operation, output.to_path_buf(), vec![])
        {
            return Err(AutoError::busy("PDF engine is busy"));
        }
        let (path, _) = self.wait_file_done(operation)?;
        state.path = path.clone();
        state.dirty = false;
        Ok(OutputResult {
            bytes: file_size(&path),
            output: path,
            action: "save_as".into(),
            revision,
        })
    }

    pub fn rename(&self, name: &str) -> Result<OutputResult, AutoError> {
        self.ensure_active()?;
        let valid_name = validate_pdf_name(name).map_err(AutoError::invalid_input)?;
        let mut state = self.lock_state()?;
        let document = self.inner.document;
        let revision = state.revision;
        let operation = self.next_operation();
        if !self.inner.engine.rename(document, operation, valid_name) {
            return Err(AutoError::busy("PDF engine is busy"));
        }
        let (path, _) = self.wait_file_done(operation)?;
        state.path = path.clone();
        state.dirty = false;
        Ok(OutputResult {
            bytes: file_size(&path),
            output: path,
            action: "rename".into(),
            revision,
        })
    }

    pub fn extract(&self, pages: &[usize], output: &Path) -> Result<OutputResult, AutoError> {
        self.ensure_active()?;
        validate_new_output(output, "pdf")?;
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
        if !self
            .inner
            .engine
            .extract(document, revision, operation, output.to_path_buf(), internal)
        {
            return Err(AutoError::busy("PDF engine is busy"));
        }
        let (path, _) = self.wait_file_done(operation)?;
        Ok(OutputResult {
            bytes: file_size(&path),
            output: path,
            action: "extract".into(),
            revision,
        })
    }

    pub fn split(&self, after_page: usize, directory: &Path) -> Result<SplitResult, AutoError> {
        self.ensure_active()?;
        if !directory.is_absolute() || !directory.is_dir() {
            return Err(AutoError::invalid_input(
                "split directory must be an existing absolute directory",
            ));
        }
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
        if !self.inner.engine.split(
            document,
            revision,
            operation,
            directory.to_path_buf(),
            after_page - 1,
        ) {
            return Err(AutoError::busy("PDF engine is busy"));
        }
        self.wait_file_done(operation)?;
        Ok(SplitResult {
            directory: directory.to_path_buf(),
            files,
            revision,
        })
    }
}

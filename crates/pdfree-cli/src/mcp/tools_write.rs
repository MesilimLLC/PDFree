//! Editing documents and writing files.

use super::config::Gate;
use super::tools::{Call, Effect, ToolSpec};
use super::tools_read::require_absolute;
use super::types::{
    ApplyOpsInput, DocumentInput, ExtractInput, OutputInput, RenameInput, SplitInput,
};
use crate::input::{batch_from_value, batch_paths, select_pages};
use pdfree_automation::{AutoError, MutationResult, OutputResult, SplitResult};

pub fn tools() -> Vec<ToolSpec> {
    vec![
        ToolSpec::new(
            "pdfree_apply_ops",
            "Apply a batch of operations to the open document, completely or not at all. Changes stay in memory until a save tool writes them. The resource pdfree://schema/ops describes every operation.",
            apply_ops,
        )
        .gate(Gate::Writes)
        .effect(Effect::Replaces)
        .with_task(),
        ToolSpec::new(
            "pdfree_undo",
            "Undo the last batch of operations.",
            undo,
        )
        .gate(Gate::Writes)
        .effect(Effect::Adds),
        ToolSpec::new("pdfree_redo", "Redo the last undone batch.", redo)
            .gate(Gate::Writes)
            .effect(Effect::Adds),
        ToolSpec::new(
            "pdfree_save_as",
            "Write the document to a new PDF. The handle then refers to the new file.",
            save_as,
        )
        .gate(Gate::Writes)
        .effect(Effect::Adds)
        .with_task(),
        ToolSpec::new(
            "pdfree_extract",
            "Copy pages to a new PDF. This is not secure redaction: removed content can survive in the file.",
            extract,
        )
        .gate(Gate::Writes)
        .effect(Effect::Adds)
        .with_task(),
        ToolSpec::new(
            "pdfree_split",
            "Split the document into two new PDFs in an existing folder. This is not secure redaction.",
            split,
        )
        .gate(Gate::Writes)
        .effect(Effect::Adds)
        .with_task(),
        ToolSpec::new(
            "pdfree_save",
            "Replace the file the document was opened from, or last saved to, with the edited document. Use it only when the user asked to change that file.",
            save,
        )
        .gate(Gate::InPlaceSave)
        .effect(Effect::Replaces),
        ToolSpec::new(
            "pdfree_rename",
            "Rename the document's file within its folder. An existing file is never replaced.",
            rename,
        )
        .gate(Gate::Rename)
        .effect(Effect::Replaces),
    ]
}

fn apply_ops(call: &Call, input: ApplyOpsInput) -> Result<MutationResult, AutoError> {
    let mut batch = batch_from_value(input.batch)?;
    for path in batch_paths(&mut batch) {
        require_absolute(path)?;
    }
    call.session(&input.document)?.apply_ops(&batch)
}

fn undo(call: &Call, input: DocumentInput) -> Result<MutationResult, AutoError> {
    call.session(&input.document)?.undo()
}

fn redo(call: &Call, input: DocumentInput) -> Result<MutationResult, AutoError> {
    call.session(&input.document)?.redo()
}

fn save_as(call: &Call, input: OutputInput) -> Result<OutputResult, AutoError> {
    call.session(&input.document)?.save_as(&input.output)
}

fn extract(call: &Call, input: ExtractInput) -> Result<OutputResult, AutoError> {
    let session = call.session(&input.document)?;
    session.extract(&select_pages(&session, &input.pages)?, &input.output)
}

fn split(call: &Call, input: SplitInput) -> Result<SplitResult, AutoError> {
    call.session(&input.document)?
        .split(input.after_page as usize, &input.output_dir)
}

fn save(call: &Call, input: DocumentInput) -> Result<OutputResult, AutoError> {
    call.session(&input.document)?.save()
}

fn rename(call: &Call, input: RenameInput) -> Result<OutputResult, AutoError> {
    call.session(&input.document)?.rename(&input.name)
}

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
            "Rename the document's file within its folder. No other file is replaced, but unsaved edits are written by the rename, so discard or save them first if they are not meant to be kept.",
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
    let session = call.session(&input.document)?;
    // Renaming a document with unsaved edits writes them: the coordinator
    // turns the rename into a rename-and-save, and when the name is unchanged
    // that save lands back on the file the document came from — an in-place
    // save in everything but name, available even where pdfree_save is not
    // offered. Either way the original bytes exist nowhere afterwards, so a
    // dirty rename needs the in-place-save policy, not just rename.
    if call.shared.policy.allow_in_place_save {
        return session.rename(&input.name);
    }
    // The fast-path check produces the policy-specific guidance, but it is
    // racy on its own: an in-flight edit can land between this read and the
    // rename dispatch. `rename_if_clean` re-checks under the session's
    // request lock, atomically with dispatch, closing that window.
    if session.is_dirty() {
        return Err(AutoError::permission_denied(
            "renaming a document with unsaved edits writes them, so it needs the in-place-save policy; save the edits to a new file first or close without saving",
        ));
    }
    // The atomic backstop's own message already tells the agent what to do
    // (save or discard before renaming); the policy-specific phrasing above
    // covers the common case, so errors pass through untranslated.
    session.rename_if_clean(&input.name)
}

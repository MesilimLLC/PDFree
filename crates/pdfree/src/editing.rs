use super::State;
use crate::{AnnotationItem, AnnotationSurface, AppWindow};
use pdf_engine::{EditCommand, Event, FileAction, NativeAnnotation};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::{collections::BTreeMap, path::PathBuf};
use viewer_core::{
    Annotation, HIGHLIGHT_DEFAULT_OPACITY, HIGHLIGHT_DEFAULT_RGB, Layout, parse_pages,
    validate_pdf_name,
};

#[derive(Clone, Copy)]
pub enum ToolDialog {
    Insert,
    Merge,
    Extract,
    Split,
}

pub(super) fn page_ranges(pages: &[usize]) -> String {
    let mut out = Vec::new();
    let mut pages = pages.iter().copied().peekable();
    while let Some(first) = pages.next() {
        let mut last = first;
        while pages.next_if_eq(&(last + 1)).is_some() {
            last += 1;
        }
        out.push(if first == last {
            (first + 1).to_string()
        } else {
            format!("{}–{}", first + 1, last + 1)
        });
    }
    out.join(", ")
}
#[derive(Default)]
pub(crate) struct Editor {
    pub(crate) revision: u64,
    dirty: bool,
    pub(super) operation: u64,
    wanted: Vec<usize>,
    pub(super) notes: BTreeMap<usize, Vec<NativeAnnotation>>,
    pub(super) annotation_pages: std::collections::BTreeSet<usize>,
    note_target: Option<(usize, f32, f32, Option<usize>)>,
    selected: Option<(usize, usize)>,
    pending_open: Option<PathBuf>,
    pending_close: bool,
    pending_unload: bool,
    continue_after_save: bool,
    pub(super) pending_rename: Option<String>,
    save_dialog: bool,
    tool_dialog: Option<ToolDialog>,
    dialog_pages: Vec<usize>,
    dialog_page: usize,
    page_tool_operation: Option<u64>,
    page_tool_summary: Option<String>,
    delete_preview: Option<(u64, u64, Vec<usize>)>,
    close: bool,
    // Print copies actually handed to the OS printer (recorded under tests).
    #[cfg(test)]
    pub(super) printed: Vec<PathBuf>,
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    pub(crate) print_target: Option<pdfree_automation::PrintCopyTarget>,
}
impl State {
    pub(super) fn reset_editor(&mut self, ui: &AppWindow) {
        self.editor = Editor::default();
        ui.set_annotations(ModelRc::default());
        ui.set_annotation_items(ModelRc::default());
        ui.set_can_annotate(false);
        ui.set_can_assemble(false);
        ui.set_file_busy(false);
        ui.set_rename_active(false);
        ui.set_file_message("".into());
        ui.set_note_visible(false);
        ui.set_note_placement(false);
        ui.set_note_anchor_visible(false);
        ui.set_page_tools_message("".into());
        ui.set_page_tools_error(false);
        ui.set_pending_open(false);
        ui.set_pending_close(false);
        ui.set_pending_unload(false);
        ui.set_page_tools_visible(false);
        ui.set_delete_pages_preview("".into());
        ui.set_annotation_list_visible(false);
        ui.set_highlight_visible(false);
        ui.set_dirty_document(false);
        ui.set_can_undo(false);
        ui.set_can_redo(false);
    }
    fn edit_blocked(&self, ui: &AppWindow) -> bool {
        if ui.get_file_busy() || self.dialog_open {
            true
        } else if ui.get_note_visible() && !ui.get_note_read_only() {
            ui.set_file_message("Save or cancel the open note first.".into());
            true
        } else {
            false
        }
    }
    /// Returns false when nothing was opened and nothing will be.
    pub fn request_open(&mut self, ui: &AppWindow, path: PathBuf) -> bool {
        if self.form_before_open(ui, &path) {
            // An accepted edit is being saved, and the open follows it.
            return ui.get_file_busy();
        }
        if self.edit_blocked(ui) {
            return false;
        }
        if self.editor.dirty {
            self.prepare_pending(ui);
            self.editor.pending_open = Some(path);
            self.editor.pending_close = false;
            ui.set_pending_close(false);
            ui.set_pending_open(true);
        } else {
            self.open(ui, path);
        }
        true
    }
    pub fn request_close(&mut self, ui: &AppWindow) -> bool {
        self.request_close_kind(ui, false)
    }
    pub(super) fn request_close_kind(&mut self, ui: &AppWindow, unload: bool) -> bool {
        if ui.get_pending_open() || ui.get_signature_visible() || ui.get_digital_visible() {
            return false;
        }
        if self.form_before_close_kind(ui, unload) {
            return false;
        }
        if self.edit_blocked(ui) {
            return false;
        }
        if !self.editor.dirty {
            if unload {
                self.unload(ui);
            }
            return !unload;
        }
        self.editor.pending_open = None;
        self.editor.pending_close = !unload;
        self.editor.pending_unload = unload;
        self.prepare_pending(ui);
        ui.set_pending_open(true);
        ui.set_pending_close(!unload);
        ui.set_pending_unload(unload);
        false
    }
    fn prepare_pending(&self, ui: &AppWindow) {
        ui.set_page_tools_visible(false);
        ui.set_annotation_list_visible(false);
        ui.set_highlight_visible(false);
        ui.set_highlight_options_visible(false);
        ui.set_note_visible(false);
        ui.set_note_placement(false);
        ui.set_settings_visible(false);
        ui.invoke_clear_settings_return();
        ui.set_help_title("".into());
        ui.set_rename_active(false);
        ui.invoke_focus_modal();
    }
    pub(super) fn resume_window_close(&mut self) {
        self.editor.close = true;
    }
    pub fn take_close_request(&mut self) -> bool {
        std::mem::take(&mut self.editor.close)
    }
    pub fn take_save_dialog(&mut self) -> Option<(u64, PathBuf)> {
        if !std::mem::take(&mut self.editor.save_dialog) {
            return None;
        }
        self.document.path.as_ref().map(|p| {
            (
                self.document.document,
                p.with_file_name(format!(
                    "{} copy.pdf",
                    p.file_stem().unwrap_or_default().to_string_lossy()
                )),
            )
        })
    }
    pub fn save_dialog_result(&mut self, ui: &AppWindow, document: u64, path: Option<PathBuf>) {
        if document != self.document.document {
            return;
        }
        if let Some(path) = path {
            self.save_as(ui, path);
        } else {
            self.editor.continue_after_save = false;
            ui.invoke_focus_document();
        }
    }
    pub fn take_tool_dialog(&mut self) -> Option<(u64, ToolDialog, PathBuf)> {
        self.editor.tool_dialog.take().map(|kind| {
            (
                self.document.document,
                kind,
                self.document.path.clone().unwrap_or_default(),
            )
        })
    }
    pub fn tool_dialog_result(
        &mut self,
        ui: &AppWindow,
        document: u64,
        kind: ToolDialog,
        paths: Vec<PathBuf>,
    ) {
        if document != self.document.document || paths.is_empty() {
            return;
        }
        match kind {
            ToolDialog::Insert | ToolDialog::Merge => {
                let at = if matches!(kind, ToolDialog::Merge) {
                    self.viewport.sizes.len()
                } else {
                    self.editor.dialog_page + 1
                };
                self.editor.page_tool_summary = Some(if matches!(kind, ToolDialog::Merge) {
                    format!(
                        "Merged PDF after page {at}. {}",
                        crate::shortcuts::save_hint()
                    )
                } else {
                    format!(
                        "Inserted PDF after page {at}. {}",
                        crate::shortcuts::save_hint()
                    )
                });
                self.submit_edit(ui, EditCommand::Insert { paths, at });
            }
            ToolDialog::Extract | ToolDialog::Split => {
                self.editor.operation += 1;
                let path = paths.into_iter().next().unwrap();
                let ok = match kind {
                    ToolDialog::Extract => self.engine.extract(
                        self.document.document,
                        self.editor.revision,
                        self.editor.operation,
                        path,
                        self.editor.dialog_pages.clone(),
                    ),
                    _ => self.engine.split(
                        self.document.document,
                        self.editor.revision,
                        self.editor.operation,
                        path,
                        self.editor.dialog_page,
                    ),
                };
                self.page_tool_started(ui, ok, "Exporting pages…");
            }
        }
    }
    fn page_tool_notice(
        &self,
        ui: &AppWindow,
        message: impl Into<slint::SharedString>,
        error: bool,
    ) {
        if ui.get_page_tools_visible() {
            ui.set_page_tools_message(message.into());
            ui.set_page_tools_error(error);
        } else {
            ui.set_file_message(message.into());
        }
    }
    fn page_tool_message(&self, ui: &AppWindow, message: impl Into<slint::SharedString>) {
        self.page_tool_notice(ui, message, true);
    }
    fn page_tool_started(&mut self, ui: &AppWindow, ok: bool, message: &str) {
        if ok {
            self.editor.page_tool_operation = Some(self.editor.operation);
            ui.set_file_busy(true);
            self.page_tool_notice(ui, message, false);
        } else {
            self.editor.page_tool_summary = None;
            self.page_tool_notice(ui, "A file operation is already running. Try again.", true);
        }
    }
    fn file_started(&self, ui: &AppWindow, ok: bool, message: &str) {
        if ok {
            ui.set_file_busy(true);
            ui.set_file_message(message.into());
        } else {
            ui.set_file_message("A file operation is already running. Try again.".into());
        }
    }
    pub fn save_as(&mut self, ui: &AppWindow, path: PathBuf) {
        if !ui.get_ready() || self.edit_blocked(ui) {
            return;
        }
        self.editor.operation += 1;
        self.file_started(
            ui,
            self.engine
                .save_as(self.document.document, self.editor.operation, path, vec![]),
            "Saving PDF copy…",
        );
    }
    fn save(&mut self, ui: &AppWindow) {
        if !ui.get_ready() || self.edit_blocked(ui) {
            return;
        }
        self.editor.operation += 1;
        self.file_started(
            ui,
            self.engine
                .save(self.document.document, self.editor.operation),
            "Saving PDF…",
        );
    }
    fn print(&mut self, ui: &AppWindow) {
        if !ui.get_ready() || self.edit_blocked(ui) {
            return;
        }
        self.editor.operation += 1;
        let stem = self
            .document
            .path
            .as_ref()
            .and_then(|p| p.file_stem())
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "document".into());
        // Target construction, platform handoff, and cleanup are shared with
        // automation through pdfree-automation's print primitives so behavior
        // stays single-sourced.
        let target = match pdfree_automation::create_print_target(&stem, self.editor.operation) {
            Ok(target) => target,
            Err(error) => {
                ui.set_file_message(error.message.into());
                return;
            }
        };
        let started = self.engine.print_copy(
            self.document.document,
            self.editor.revision,
            self.editor.operation,
            target.path().to_path_buf(),
        );
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            // The private print directory must be cleaned up exactly once,
            // after lp resolves or after any failure terminal event.
            if started {
                self.editor.print_target = Some(target);
            } else {
                pdfree_automation::cleanup_print_target(target);
            }
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        let _ = target;
        self.file_started(ui, started, "Preparing to print…");
    }
    #[cfg(any(test, not(any(target_os = "linux", target_os = "macos"))))]
    fn invoke_print(&mut self, path: &std::path::Path) -> Result<(), String> {
        #[cfg(test)]
        {
            self.editor.printed.push(path.to_path_buf());
            Ok(())
        }
        #[cfg(all(not(test), any(target_os = "linux", target_os = "macos")))]
        {
            let _ = path;
            // CUPS submission is handled asynchronously from FileDone.
            Ok(())
        }
        #[cfg(all(not(test), not(any(target_os = "linux", target_os = "macos"))))]
        {
            pdfree_automation::invoke_system_print(path)
                .map(|_| ())
                .map_err(|error| error.message)
        }
    }
    pub fn rename(&mut self, ui: &AppWindow, name: String) {
        if !ui.get_ready() || self.edit_blocked(ui) || !ui.get_rename_active() {
            return;
        }
        let name = match validate_pdf_name(&name) {
            Ok(n) => n,
            Err(m) => {
                ui.set_file_message(m.into());
                return;
            }
        };
        self.editor.pending_rename = Some(name);
        if !self.form_gate(ui, "rename") {
            let name = self.editor.pending_rename.take().unwrap_or_default();
            self.perform_rename(ui, name);
        }
    }
    fn perform_rename(&mut self, ui: &AppWindow, name: String) {
        self.editor.operation += 1;
        self.file_started(
            ui,
            self.engine
                .rename(self.document.document, self.editor.operation, name),
            "Saving edits and renaming PDF…",
        );
    }
    pub(super) fn submit_edit(&mut self, ui: &AppWindow, command: EditCommand) {
        let page_tool = matches!(
            &command,
            EditCommand::Rotate { .. }
                | EditCommand::Move { .. }
                | EditCommand::DeletePages { .. }
                | EditCommand::Insert { .. }
                | EditCommand::Blank { .. }
        );
        self.editor.operation += 1;
        let ok = self.engine.edit(
            self.document.document,
            self.editor.revision,
            self.editor.operation,
            self.viewport.generation + 1,
            command,
        );
        if page_tool {
            self.page_tool_started(ui, ok, "Applying change…");
        } else {
            self.file_started(ui, ok, "Applying change…");
        }
        if ok {
            ui.set_highlight_visible(false);
            ui.set_annotation_list_visible(false);
        }
    }
    fn finish_pending(&mut self, ui: &AppWindow) {
        ui.set_pending_open(false);
        ui.set_pending_close(false);
        ui.set_pending_unload(false);
        if std::mem::take(&mut self.editor.pending_unload) {
            self.unload(ui);
        } else if std::mem::take(&mut self.editor.pending_close) {
            self.editor.close = true;
        } else if let Some(path) = self.editor.pending_open.take() {
            self.open(ui, path);
        }
    }
    fn page_now(&self) -> usize {
        if self.viewport.sizes.is_empty() {
            0
        } else {
            self.viewport
                .current_page
                .min(self.viewport.sizes.len() - 1)
        }
    }
    pub(super) fn erase_highlights_in_doc_rect(
        &mut self,
        ui: &AppWindow,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
    ) -> bool {
        if !x0.is_finite() || !y0.is_finite() || !x1.is_finite() || !y1.is_finite() {
            return false;
        }
        let doc_left = x0.min(x1) - 2.0;
        let doc_right = x0.max(x1) + 2.0;
        let doc_top = y0.min(y1) - 2.0;
        let doc_bottom = y0.max(y1) + 2.0;
        let scale = 72.0 / (96.0 * self.viewport.zoom.max(0.01));
        let mut commands = Vec::new();
        for (page, rect) in self.viewport.layout.pages.iter().enumerate() {
            if rect.width <= 0.0 || rect.height <= 0.0 {
                continue;
            }
            if rect.x + rect.width < doc_left
                || rect.x > doc_right
                || rect.y + rect.height < doc_top
                || rect.y > doc_bottom
            {
                continue;
            }
            let Some(items) = self.editor.notes.get(&page) else {
                continue;
            };
            let left = (doc_left - rect.x).max(0.0) * scale - 2.0;
            let right = (doc_right - rect.x).min(rect.width) * scale + 2.0;
            let top = (doc_top - rect.y).max(0.0) * scale - 2.0;
            let bottom = (doc_bottom - rect.y).min(rect.height) * scale + 2.0;
            let mut ordinals: Vec<usize> = items
                .iter()
                .filter(|item| item.editable)
                .filter_map(|item| match &item.annotation {
                    Annotation::Highlight { rects, .. }
                        if rects.iter().any(|r| {
                            r.right >= left && r.left <= right && r.bottom >= top && r.top <= bottom
                        }) =>
                    {
                        Some(item.ordinal)
                    }
                    _ => None,
                })
                .collect();
            // Delete higher ordinals first so lower ordinal indices stay valid.
            ordinals.sort_unstable_by(|a, b| b.cmp(a));
            ordinals.dedup();
            for ordinal in ordinals {
                commands.push(EditCommand::DeleteAnnotation { page, ordinal });
            }
        }
        if commands.is_empty() {
            return false;
        }
        let command = if commands.len() == 1 {
            commands.pop().unwrap()
        } else {
            EditCommand::Batch(commands)
        };
        self.submit_edit(ui, command);
        true
    }
    pub(super) fn apply_selected_highlight(&mut self, ui: &AppWindow) -> bool {
        // Color and opacity stay configurable in the compact toolbar through
        // the highlight-options popover, so the same choices apply at every width.
        let Some(Annotation::Highlight {
            page,
            mut rects,
            rgb,
            opacity,
        }) = self.tools.selected_highlight(
            highlight_rgb(ui.get_highlight_color()),
            highlight_opacity(ui.get_highlight_opacity()),
        )
        else {
            return false;
        };
        let Some(size) = self.viewport.sizes.get(page) else {
            return false;
        };
        for r in &mut rects {
            r.left = r.left.max(0.0);
            r.top = r.top.max(0.0);
            r.right = r.right.min(size.width);
            r.bottom = r.bottom.min(size.height);
        }
        rects.retain(|r| r.right > r.left && r.bottom > r.top);
        if rects.is_empty() {
            return false;
        }
        self.submit_edit(
            ui,
            EditCommand::Add(Annotation::Highlight {
                page,
                rects,
                rgb,
                opacity,
            }),
        );
        self.tools.clear_selection(ui);
        true
    }
    pub(super) fn edit_action(&mut self, ui: &AppWindow, action: &str) -> bool {
        if !matches!(
            action,
            "annotate-highlight"
                | "toggle-highlight"
                | "annotate-note"
                | "undo"
                | "redo"
                | "save"
                | "save-as"
                | "print"
                | "rename"
                | "rename-start"
                | "rename-cancel"
                | "cancel-note"
                | "pending-save"
                | "pending-discard"
                | "pending-cancel"
                | "page-tools"
                | "close-page-tools"
                | "annotation-list"
                | "close-annotations"
                | "cancel-highlight"
                | "delete-annotation"
                | "highlight-yellow"
                | "highlight-green"
                | "highlight-blue"
                | "highlight-pink"
                | "rotate-left"
                | "rotate-right"
                | "move-page"
                | "delete-pages"
                | "confirm-delete-pages"
                | "cancel-delete-pages"
                | "insert-pdf"
                | "merge-pdf"
                | "blank-page"
                | "extract-pages"
                | "split-pdf"
        ) {
            return false;
        }
        // Prompt cancel/discard and rename cancel must stay live while a
        // completion check is running; otherwise the held action fires later.
        let prompt_control = matches!(action, "pending-cancel" | "pending-save" | "rename-cancel")
            || (action == "pending-discard" && self.completion_check_running());
        if (ui.get_file_busy() || self.dialog_open) && !prompt_control {
            return true;
        }
        match action {
            "cancel-note" => {
                ui.set_note_visible(false);
                ui.set_note_placement(false);
                ui.set_note_anchor_visible(false);
                self.editor.note_target = None;
                ui.invoke_focus_document();
            }
            "close-page-tools" => {
                self.editor.delete_preview = None;
                self.editor.page_tool_summary = None;
                ui.set_delete_pages_preview("".into());
                ui.set_page_tools_visible(false);
                ui.set_page_tools_message("".into());
                ui.set_page_tools_error(false);
                ui.invoke_focus_document();
            }
            "cancel-delete-pages" => {
                self.editor.delete_preview = None;
                ui.set_delete_pages_preview("".into());
                ui.invoke_focus_delete_trigger();
            }
            "confirm-delete-pages" => {
                let preview = self.editor.delete_preview.take();
                ui.set_delete_pages_preview("".into());
                if let Some((document, revision, pages)) = preview {
                    if self.document.document == document
                        && self.editor.revision == revision
                        && ui.get_ready()
                        && ui.get_can_assemble()
                        && !self.edit_blocked(ui)
                    {
                        let count = pages.len();
                        self.editor.page_tool_summary = Some(format!(
                            "Deleted {count} {}. {}",
                            if count == 1 { "page" } else { "pages" },
                            crate::shortcuts::save_hint()
                        ));
                        self.submit_edit(ui, EditCommand::DeletePages { pages });
                    } else {
                        self.page_tool_message(
                            ui,
                            "The document changed. Review the page range again.",
                        );
                    }
                }
                if ui.get_page_tools_visible() {
                    ui.invoke_focus_delete_trigger();
                } else {
                    ui.invoke_focus_document();
                }
            }
            "close-annotations" => {
                ui.set_annotation_list_visible(false);
                ui.invoke_focus_document();
            }
            "cancel-highlight" => {
                ui.set_highlight_visible(false);
                ui.invoke_focus_document();
            }
            "pending-cancel" | "pending-discard" => {
                self.cancel_held_action();
                if action == "pending-discard" {
                    self.finish_pending(ui);
                } else {
                    self.editor.pending_open = None;
                    self.editor.pending_close = false;
                    self.editor.pending_unload = false;
                    ui.set_pending_unload(false);
                    self.editor.continue_after_save = false;
                    ui.set_pending_open(false);
                    ui.set_pending_close(false);
                }
            }
            "rename" => {
                if let Some(name) = self.editor.pending_rename.take() {
                    self.perform_rename(ui, name);
                }
            }
            // pending-discard is handled together with pending-cancel above.
            // The unsaved-changes prompt acts on the reader'"'"'s explicit
            // choice. Save must not open the completion review behind the
            // modal; regular Save/Save As still run the check.
            "pending-save" => {
                self.editor.continue_after_save = true;
                self.save(ui);
            }
            "rename-cancel" => {
                self.cancel_held_action();
                self.editor.pending_rename = None;
                ui.set_rename_active(false);
                ui.set_file_message("".into());
                ui.invoke_focus_document();
            }
            "delete-annotation" if ui.get_annotation_editable() => {
                if let Some((page, ordinal)) = self.editor.selected {
                    self.submit_edit(ui, EditCommand::DeleteAnnotation { page, ordinal });
                    ui.set_note_visible(false);
                }
            }
            a if a.starts_with("highlight-") && ui.get_annotation_editable() => {
                if let Some((page, ordinal)) = self.editor.selected {
                    let rgb = match a {
                        "highlight-green" => highlight_rgb(1),
                        "highlight-blue" => highlight_rgb(2),
                        "highlight-pink" => highlight_rgb(3),
                        _ => highlight_rgb(0),
                    };
                    self.submit_edit(ui, EditCommand::Color { page, ordinal, rgb });
                }
            }
            _ if self.edit_blocked(ui) => {}
            "rename-start" if ui.get_ready() => {
                ui.set_rename_text(ui.get_document_name());
                ui.set_rename_active(true);
                ui.set_file_message("Enter to save and rename • Escape to cancel".into());
                ui.invoke_focus_rename();
            }
            // Save, save as, and print wait for the form completion check.
            // A complete form, or a document without fields, runs the action
            // when the check result arrives.
            "save" => {
                if !self.form_gate(ui, "save") {
                    self.save(ui);
                }
            }
            "save-as" if ui.get_ready() => {
                if !self.form_gate(ui, "save-as") {
                    self.editor.save_dialog = true;
                }
            }
            "print" if ui.get_ready() => {
                if !self.form_gate(ui, "print") {
                    self.print(ui);
                }
            }
            // Undo and redo keep the reader where it is. The engine reports
            // no focus page for history steps.
            "undo" if ui.get_can_undo() => self.submit_edit(ui, EditCommand::Undo),
            "redo" if ui.get_can_redo() => self.submit_edit(ui, EditCommand::Redo),
            "page-tools" if ui.get_ready() && !ui.get_note_visible() => {
                ui.set_note_placement(false);
                ui.set_note_anchor_visible(false);
                ui.set_highlight_mode(false);
                if !ui.get_page_tools_visible() {
                    ui.set_page_tools_message("".into());
                    ui.set_page_tools_error(false);
                    ui.set_page_range((self.page_now() + 1).to_string().into());
                    ui.set_move_to((self.page_now() + 1).to_string().into());
                    ui.set_page_tools_visible(true);
                }
                ui.invoke_focus_page_tools();
            }
            "annotation-list" if ui.get_ready() && !ui.get_note_visible() => {
                ui.set_note_placement(false);
                ui.set_note_anchor_visible(false);
                ui.set_highlight_mode(false);
                ui.set_annotation_list_visible(true);
                self.edit_overlays(ui);
                ui.invoke_focus_modal();
            }
            "annotate-note" if ui.get_can_annotate() => {
                ui.set_highlight_mode(false);
                ui.set_note_placement(true);
                ui.set_note_anchor_visible(false);
                ui.invoke_focus_document();
            }
            "toggle-highlight" if ui.get_can_annotate() => {
                if ui.get_highlight_mode() {
                    ui.set_highlight_mode(false);
                    ui.set_file_message("".into());
                } else if ui.get_highlight_color() == 4 {
                    ui.set_note_placement(false);
                    ui.set_note_anchor_visible(false);
                    ui.set_highlight_mode(true);
                    ui.set_file_message(
                        "Highlight eraser on — click or drag over highlights to erase. Click Erase or press Esc to stop.".into(),
                    );
                    ui.invoke_focus_document();
                } else {
                    ui.set_note_placement(false);
                    ui.set_note_anchor_visible(false);
                    ui.set_highlight_mode(true);
                    ui.set_file_message(
                        "Highlighter on — drag across text to highlight. Click Highlight or press Esc to stop.".into(),
                    );
                    ui.invoke_focus_document();
                }
            }
            "annotate-highlight" if ui.get_can_annotate() => {
                if ui.get_highlight_color() == 4 {
                    ui.set_file_message(
                        "Choose a highlight color in Options before highlighting a selection."
                            .into(),
                    );
                } else if !self.apply_selected_highlight(ui) {
                    ui.set_file_message("Select text on a page, then choose Highlight.".into());
                }
            }
            "rotate-left" | "rotate-right" | "delete-pages" | "extract-pages" => {
                match parse_pages(ui.get_page_range().as_str(), self.viewport.sizes.len()) {
                    Err(m) => self.page_tool_message(ui, m),
                    Ok(pages) => match action {
                        "extract-pages" if ui.get_can_copy() && ui.get_can_assemble() => {
                            self.editor.dialog_pages = pages;
                            self.editor.tool_dialog = Some(ToolDialog::Extract);
                        }
                        "delete-pages" if ui.get_can_assemble() => {
                            if pages.len() == self.viewport.sizes.len() {
                                self.page_tool_message(ui, "Keep at least one page in the PDF.");
                            } else {
                                ui.set_page_tools_message("".into());
                                ui.set_page_tools_error(false);
                                ui.set_delete_pages_count(pages.len() as i32);
                                ui.set_delete_pages_preview(page_ranges(&pages).into());
                                self.editor.delete_preview =
                                    Some((self.document.document, self.editor.revision, pages));
                                ui.set_page_tools_visible(true);
                                ui.invoke_focus_delete_cancel();
                                // The range field can reclaim focus while the dialog is relaid out.
                                let weak = ui.as_weak();
                                slint::Timer::single_shot(std::time::Duration::ZERO, move || {
                                    if let Some(ui) = weak.upgrade()
                                        && !ui.get_delete_pages_preview().is_empty()
                                        && ui.get_page_tools_visible()
                                    {
                                        ui.invoke_focus_delete_cancel();
                                    }
                                });
                            }
                        }
                        "rotate-left" | "rotate-right" if ui.get_can_assemble() => {
                            let direction = if action == "rotate-left" {
                                "left"
                            } else {
                                "right"
                            };
                            let range = page_ranges(&pages);
                            let noun = if pages.len() == 1 { "page" } else { "pages" };
                            self.editor.page_tool_summary = Some(format!(
                                "Rotated {noun} {range} {direction}. {}",
                                crate::shortcuts::save_hint()
                            ));
                            self.submit_edit(
                                ui,
                                EditCommand::Rotate {
                                    pages,
                                    degrees: if action == "rotate-left" { -90 } else { 90 },
                                },
                            );
                        }
                        _ => self.page_tool_message(ui, "This PDF does not allow that operation."),
                    },
                }
            }
            "move-page" if ui.get_can_assemble() => {
                match ui.get_move_to().trim().parse::<usize>() {
                    Ok(to) if to > 0 && to <= self.viewport.sizes.len() => {
                        let from = self.page_now() + 1;
                        if to == from {
                            self.page_tool_message(ui, "Page is already at that position.");
                        } else {
                            self.editor.page_tool_summary = Some(format!(
                                "Moved page {from} to {to}. {}",
                                crate::shortcuts::save_hint()
                            ));
                            self.submit_edit(
                                ui,
                                EditCommand::Move {
                                    page: from - 1,
                                    to: to - 1,
                                },
                            );
                        }
                    }
                    _ => self.page_tool_message(ui, "Enter a page number in this PDF."),
                }
            }
            "blank-page" if ui.get_can_assemble() => {
                let after = self.page_now() + 1;
                self.editor.page_tool_summary = Some(format!(
                    "Inserted blank page after page {after}. {}",
                    crate::shortcuts::save_hint()
                ));
                self.submit_edit(ui, EditCommand::Blank { at: after });
            }
            "insert-pdf" | "merge-pdf" if ui.get_can_assemble() => {
                self.editor.dialog_page = self.page_now();
                self.editor.tool_dialog = Some(if action == "insert-pdf" {
                    ToolDialog::Insert
                } else {
                    ToolDialog::Merge
                });
            }
            "split-pdf" if ui.get_can_copy() && ui.get_can_assemble() => {
                let page = self.page_now();
                if page + 1 >= self.viewport.sizes.len() {
                    self.page_tool_message(ui, "Navigate to a page before the last page to split.");
                } else {
                    self.editor.dialog_page = page;
                    self.editor.tool_dialog = Some(ToolDialog::Split);
                }
            }
            _ => {}
        }
        true
    }
    pub fn page_point(&mut self, ui: &AppWindow, page: usize, x: f32, y: f32) {
        if ui.get_pending_open()
            || !ui.get_note_placement()
            || !ui.get_can_annotate()
            || self.edit_blocked(ui)
        {
            return;
        }
        let scale = self.viewport.zoom * 96.0 / 72.0;
        let (x, y) = (x / scale, y / scale);
        if let Some(size) = self.viewport.sizes.get(page)
            && x.is_finite()
            && y.is_finite()
            && x >= 0.0
            && y >= 0.0
            && x < size.width
            && y < size.height
        {
            self.editor.note_target = Some((page, x, y, None));
            self.editor.selected = None;
            ui.set_note_placement(false);
            ui.set_note_read_only(false);
            ui.set_annotation_editable(false);
            ui.set_note_text("".into());
            if let Some(rect) = self.viewport.layout.pages.get(page) {
                ui.set_note_anchor_x(rect.x + x * scale);
                ui.set_note_anchor_y(rect.y + y * scale);
                ui.set_note_anchor_visible(true);
            }
            ui.set_note_visible(true);
            ui.invoke_focus_note();
        }
    }
    /// Keep the note marker on its PDF point when the page layout moves under
    /// it (window resize or zoom). `note_target` stores page-local points; the
    /// marker is projected through the current page rectangle and zoom.
    pub(super) fn refresh_note_anchor(&self, ui: &AppWindow) {
        if !ui.get_note_anchor_visible() {
            return;
        }
        let Some((page, x, y, _)) = self.editor.note_target else {
            return;
        };
        let scale = self.viewport.zoom * 96.0 / 72.0;
        if let Some(rect) = self.viewport.layout.pages.get(page) {
            ui.set_note_anchor_x(rect.x + x * scale);
            ui.set_note_anchor_y(rect.y + y * scale);
        }
    }
    pub fn annotation_click(&mut self, ui: &AppWindow, index: i32) {
        if ui.get_pending_open() || self.edit_blocked(ui) || index < 0 {
            return;
        }
        let Some(a) = self
            .editor
            .notes
            .values()
            .flatten()
            .nth(index as usize)
            .cloned()
        else {
            return;
        };
        ui.set_note_anchor_visible(false);
        self.editor.selected = Some((a.annotation.page(), a.ordinal));
        let editable = a.editable && ui.get_can_annotate();
        ui.set_annotation_editable(editable);
        ui.set_annotation_list_visible(false);
        match a.annotation {
            Annotation::Note { page, x, y, text } => {
                self.editor.note_target = Some((page, x, y, Some(a.ordinal)));
                ui.set_note_text(text.into());
                ui.set_note_read_only(!editable);
                ui.set_note_visible(true);
                ui.invoke_focus_note();
            }
            Annotation::Highlight { rgb, opacity, .. } => {
                ui.set_highlight_current(highlight_index(rgb));
                ui.set_highlight_current_opacity((opacity * 100.0).round() as i32);
                ui.set_highlight_visible(true);
                ui.invoke_focus_modal();
            }
        }
    }
    pub fn note_submit(&mut self, ui: &AppWindow, text: String) {
        if ui.get_note_read_only() || ui.get_file_busy() || !ui.get_can_annotate() {
            return;
        }
        if text.trim().is_empty() || text.len() > 16384 || text.contains('\0') {
            ui.set_file_message(
                "Notes require nonempty text, at most 16,384 UTF-8 bytes, and no null characters."
                    .into(),
            );
            return;
        }
        if let Some((page, x, y, ordinal)) = self.editor.note_target {
            let command = if let Some(ordinal) = ordinal {
                EditCommand::UpdateNote {
                    page,
                    ordinal,
                    text,
                }
            } else {
                EditCommand::Add(Annotation::Note { page, x, y, text })
            };
            self.submit_edit(ui, command);
        }
    }
    pub(super) fn edit_event(&mut self, ui: &AppWindow, event: &Event) -> bool {
        match event {
            Event::Annotations {
                document,
                revision,
                page,
                annotations,
                truncated,
                unsupported: _,
            } if *document == self.document.document
                && *revision == self.editor.revision
                && self.editor.wanted.contains(page) =>
            {
                if annotations.is_empty() {
                    self.editor.annotation_pages.remove(page);
                } else {
                    self.editor.annotation_pages.insert(*page);
                }
                self.editor.notes.insert(*page, annotations.clone());
                if *truncated {
                    ui.set_file_message("Some annotations exceed the page preview limit.".into());
                }
                true
            }
            Event::Changed {
                document,
                operation,
                revision,
                generation,
                info,
                dirty,
                can_undo,
                can_redo,
                focus_page,
            } if *document == self.document.document && *operation == self.editor.operation => {
                self.editor.revision = *revision;
                self.editor.dirty = *dirty;
                self.editor.notes.clear();
                self.editor.annotation_pages.clear();
                self.editor.wanted.clear();
                self.editor.note_target = None;
                self.editor.selected = None;
                ui.set_file_busy(false);
                ui.set_dirty_document(*dirty);
                ui.set_can_undo(*can_undo);
                ui.set_can_redo(*can_redo);
                ui.set_note_visible(false);
                ui.set_note_anchor_visible(false);
                ui.set_highlight_visible(false);
                if self.editor.page_tool_operation.take() == Some(*operation) {
                    let message = self.editor.page_tool_summary.take().unwrap_or_else(|| {
                        if *dirty {
                            format!("Change applied. {}", crate::shortcuts::save_hint())
                        } else {
                            String::new()
                        }
                    });
                    self.page_tool_notice(ui, message, false);
                } else {
                    self.editor.page_tool_summary = None;
                    if ui.get_page_tools_visible() {
                        let message = if *dirty {
                            format!("Change applied. {}", crate::shortcuts::save_hint())
                        } else {
                            String::new()
                        };
                        self.page_tool_notice(ui, message, false);
                    } else if matches!(ui.get_file_message().as_str(), "Applying change…" | "")
                        || ui
                            .get_file_message()
                            .contains(&format!("{}+S", crate::shortcuts::modifier_name()))
                    {
                        ui.set_file_message("".into());
                    }
                }
                self.viewport.generation = self.viewport.generation.max(*generation);
                let old_anchor = self.viewport.layout.anchor(-ui.get_scroll_y());
                self.viewport.sizes = vec![info.first_page; info.pages];
                self.tools.reset(ui);
                ui.set_can_copy(info.can_copy);
                ui.set_can_form(info.can_form);
                ui.set_has_form(info.has_form);
                ui.set_document_signed(info.signed);
                ui.set_can_edit_forms(info.can_edit);
                ui.set_can_annotate(info.can_annotate);
                ui.set_can_assemble(info.can_assemble);
                ui.set_page_count(info.pages as i32);
                ui.set_page_numbers(ModelRc::new(VecModel::from(
                    (1..=info.pages as i32).collect::<Vec<i32>>(),
                )));
                self.render.cache.clear();
                self.render.images.clear();
                self.render.previews.clear();
                ui.set_tiles(ModelRc::default());
                ui.set_previews(ModelRc::default());
                ui.set_annotations(ModelRc::default());
                self.viewport.layout = Layout::with_mode(
                    &self.viewport.sizes,
                    self.viewport.zoom,
                    (ui.get_view_width() - 14.0).max(1.0),
                    self.viewport.mode,
                    self.viewport.reading_page,
                );
                if let Some(focus_page) = focus_page {
                    self.navigate(ui, (*focus_page).min(info.pages - 1));
                } else {
                    // History and form edits keep the reader'"'"'s place. The
                    // replacement layout may have different page sizes, so
                    // restore the old page/fraction instead of reusing pixels.
                    // If the edit removed the page under the reader (an
                    // appended page on undo), keep the last remaining page
                    // rather than resolving an out-of-range anchor to page 0.
                    let anchor = (old_anchor.0.min(info.pages.saturating_sub(1)), old_anchor.1);
                    let y = self.viewport.layout.resolve_anchor(anchor);
                    let max_scroll = (self.viewport.layout.height - ui.get_view_height()).max(0.);
                    ui.set_scroll_y(-y.clamp(0., max_scroll));
                }
                self.viewport.previous_view = None;
                self.viewport.dirty = true;
                self.render.render_error = None;
                if ui.get_page_tools_visible() {
                    ui.invoke_focus_page_tools();
                } else if ui.get_highlight_options_visible() {
                    ui.invoke_focus_highlight_options();
                } else {
                    ui.invoke_focus_document_programmatic();
                }
                true
            }
            Event::FileDone {
                document,
                operation,
                path,
                kind,
                ..
            } if *document == self.document.document && *operation == self.editor.operation => {
                ui.set_file_busy(false);
                if *kind == FileAction::Print {
                    #[cfg(all(not(test), any(target_os = "linux", target_os = "macos")))]
                    {
                        ui.set_file_message("Submitting PDF to CUPS…".into());
                        let target = self.editor.print_target.take();
                        if let Err(error) = submit_print_to_cups(ui.as_weak(), path.clone(), target)
                        {
                            ui.set_file_message(error.into());
                        }
                    }
                    #[cfg(any(test, not(any(target_os = "linux", target_os = "macos"))))]
                    ui.set_file_message(match self.invoke_print(path) {
                        Ok(()) => "Sent to the default printer.".into(),
                        Err(message) => message.into(),
                    });
                } else if matches!(
                    kind,
                    FileAction::Save | FileAction::SaveAs | FileAction::Rename
                ) {
                    self.editor.pending_rename = None;
                    self.document.path = Some(path.clone());
                    ui.set_document_name(
                        path.file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .as_ref()
                            .into(),
                    );
                    self.editor.dirty = false;
                    ui.set_dirty_document(false);
                    ui.set_rename_active(false);
                    ui.set_file_message(
                        if *kind == FileAction::Rename {
                            "PDF saved and renamed."
                        } else {
                            "PDF saved."
                        }
                        .into(),
                    );
                    if std::mem::take(&mut self.editor.continue_after_save) {
                        self.finish_pending(ui);
                    }
                } else {
                    let message = format!("Pages exported to {}", path.display());
                    if self.editor.page_tool_operation.take() == Some(*operation) {
                        self.page_tool_notice(ui, message, false);
                    } else {
                        ui.set_file_message(message.into());
                    }
                }
                if ui.get_page_tools_visible() {
                    ui.invoke_focus_page_tools();
                } else {
                    ui.invoke_focus_document_programmatic();
                }
                true
            }
            Event::FileError {
                document,
                operation,
                message,
            } if *document == self.document.document && *operation == self.editor.operation => {
                ui.set_file_busy(false);
                self.editor.continue_after_save = false;
                if self.editor.page_tool_operation.take() == Some(*operation) {
                    self.editor.page_tool_summary = None;
                    self.page_tool_message(ui, message.as_str());
                } else if self.forms.detection_scope.is_none() {
                    self.editor.page_tool_summary = None;
                    ui.set_file_message(message.as_str().into());
                }
                self.editor.pending_rename = None;
                #[cfg(any(target_os = "linux", target_os = "macos"))]
                if let Some(target) = self.editor.print_target.take() {
                    pdfree_automation::cleanup_print_target(target);
                }
                true
            }
            _ => false,
        }
    }
    pub(super) fn edit_refresh(&mut self, ui: &AppWindow, resident: &[usize]) {
        let wanted: Vec<_> = resident.iter().copied().take(16).collect();
        if self.editor.wanted != wanted {
            self.editor.notes.retain(|p, _| wanted.contains(p));
            self.editor.wanted = wanted.clone();
            self.engine
                .annotation_pages(self.document.document, self.editor.revision, wanted);
        }
        self.edit_overlays(ui);
    }
    fn edit_overlays(&self, ui: &AppWindow) {
        let scale = self.viewport.zoom * 96.0 / 72.0;
        let mut surfaces = Vec::new();
        let mut items = Vec::new();
        for (index, a) in self.editor.notes.values().flatten().enumerate() {
            let p = a.annotation.page();
            let Some(page) = self.viewport.layout.pages.get(p) else {
                continue;
            };
            let label = match &a.annotation {
                Annotation::Highlight { rgb, opacity, .. } => {
                    format!(
                        "Highlight · {} · {}%",
                        highlight_color_name(*rgb),
                        (opacity * 100.0).round() as i32
                    )
                }
                Annotation::Note { x, y, text, .. } => {
                    surfaces.push(AnnotationSurface {
                        x: page.x + x * scale,
                        y: page.y + y * scale,
                        w: 20.0 * scale,
                        h: 20.0 * scale,
                        kind: 2,
                        label: "Note".into(),
                        index: index as i32,
                    });
                    format!("Note: {}", text.chars().take(70).collect::<String>())
                }
            };
            if p == self.page_now() {
                items.push(AnnotationItem {
                    index: index as i32,
                    label: label.into(),
                    editable: a.editable && ui.get_can_annotate(),
                });
            }
        }
        ui.set_annotations(ModelRc::new(VecModel::from(surfaces)));
        ui.set_annotation_items(ModelRc::new(VecModel::from(items)));
    }
}

#[cfg(all(any(target_os = "linux", target_os = "macos"), not(test)))]
fn submit_print_to_cups(
    ui: slint::Weak<AppWindow>,
    path: PathBuf,
    target: Option<pdfree_automation::PrintCopyTarget>,
) -> Result<(), String> {
    let Some(target) = target else {
        return Err("Print folder is unavailable".into());
    };
    // Keep normal window close blocked until lp accepts or rejects the job.
    if let Some(ui) = ui.upgrade() {
        ui.set_file_busy(true);
    }
    let worker_path = path.clone();
    let worker_ui = ui.clone();
    let worker = std::thread::Builder::new()
        .name("pdfree-cups-submit".into())
        .spawn(move || {
            let result = pdfree_automation::invoke_system_print(&worker_path)
                .map(|_| ())
                .map_err(|error| error.message);
            pdfree_automation::cleanup_print_target(target);
            let message = match result {
                Ok(()) => "Sent to the default printer.".to_owned(),
                Err(error) => error,
            };
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = worker_ui.upgrade() {
                    ui.set_file_busy(false);
                    // Report the print result even if a reader warning replaced
                    // the transient "Submitting…" text while lp was running.
                    ui.set_file_message(message.into());
                }
            });
        });
    if let Err(error) = worker {
        // The unspawned closure (and the print target inside it) is dropped
        // here; PrintCopyTarget's Drop removes the private copy.
        if let Some(ui) = ui.upgrade() {
            ui.set_file_busy(false);
        }
        return Err(format!("Could not start the CUPS submission: {error}"));
    }
    Ok(())
}

/// Highlight palette shared by the toolbar swatches and the recolor dialog:
/// 0 yellow, 1 green, 2 blue, 3 pink. Unknown indices fall back to yellow.
fn highlight_rgb(index: i32) -> [f32; 3] {
    match index {
        1 => [0.3, 1.0, 0.3],
        2 => [0.3, 0.6, 1.0],
        3 => [1.0, 0.4, 0.7],
        _ => HIGHLIGHT_DEFAULT_RGB,
    }
}

fn highlight_color_name(rgb: [f32; 3]) -> &'static str {
    match highlight_index(rgb) {
        1 => "green",
        2 => "blue",
        3 => "pink",
        0 => "yellow",
        _ => "custom",
    }
}

/// Opacity presets for the toolbar button: 25%, 40% (default), 60% and 100%.
/// Unknown indices fall back to the default.
fn highlight_opacity(index: i32) -> f32 {
    match index {
        0 => 0.25,
        2 => 0.6,
        3 => 1.0,
        _ => HIGHLIGHT_DEFAULT_OPACITY,
    }
}

/// Palette index for a stored highlight color, or -1 for a custom color.
fn highlight_index(rgb: [f32; 3]) -> i32 {
    (0..4)
        .find(|&i| {
            highlight_rgb(i)
                .iter()
                .zip(rgb)
                .all(|(a, b)| (a - b).abs() < 0.01)
        })
        .unwrap_or(-1)
}

#[cfg(test)]
mod highlight_palette_tests {
    use super::{
        HIGHLIGHT_DEFAULT_OPACITY, HIGHLIGHT_DEFAULT_RGB, highlight_opacity, highlight_rgb,
    };

    #[test]
    fn opacity_presets_are_ordered_valid_and_default_to_forty_percent() {
        let steps: Vec<_> = (0..4).map(highlight_opacity).collect();
        assert!(steps.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(
            steps
                .iter()
                .all(|v| viewer_core::HIGHLIGHT_OPACITY_RANGE.contains(v))
        );
        assert_eq!(steps[1], HIGHLIGHT_DEFAULT_OPACITY);
        assert_eq!(highlight_opacity(-1), HIGHLIGHT_DEFAULT_OPACITY);
        assert_eq!(highlight_opacity(99), HIGHLIGHT_DEFAULT_OPACITY);
    }

    #[test]
    fn palette_indices_map_to_distinct_colors_and_default_to_yellow() {
        let colors: Vec<_> = (0..4).map(highlight_rgb).collect();
        assert_eq!(colors[0], HIGHLIGHT_DEFAULT_RGB);
        for (i, a) in colors.iter().enumerate() {
            assert!(a.iter().all(|v| (0.0..=1.0).contains(v)));
            assert!(colors[i + 1..].iter().all(|b| a != b));
        }
        assert_eq!(highlight_rgb(-1), HIGHLIGHT_DEFAULT_RGB);
        assert_eq!(highlight_rgb(99), HIGHLIGHT_DEFAULT_RGB);
    }

    #[test]
    fn stored_colors_map_back_to_palette_indices() {
        use super::highlight_index;
        for i in 0..4 {
            assert_eq!(highlight_index(highlight_rgb(i)), i);
        }
        assert_eq!(highlight_index([0.5, 0.5, 0.5]), -1);
    }
}

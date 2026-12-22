//! What an agent may learn about the window without looking at it.

/// Longest text returned for one field.
const MAX_TEXT_CHARS: usize = 256;

/// Enough to find one's way around, and nothing that was typed or copied:
/// no search text, note text, field values, page text or passwords.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct GuiStateSnapshot {
    pub document_name: String,
    pub status: String,
    pub ready: bool,
    pub loading: bool,
    pub password_required: bool,
    /// 1-based.
    pub current_page_number: i32,
    pub page_count: i32,
    pub zoom_percent: i32,
    /// `continuous`, `single` or `facing`.
    pub reading_mode: &'static str,
    pub dirty_document: bool,
    pub file_busy: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    pub can_copy: bool,
    pub can_annotate: bool,
    pub can_assemble: bool,
    pub can_form: bool,
    pub can_edit_forms: bool,
    pub form_mode: i32,
    pub form_detecting: bool,
    pub document_signed: bool,
    pub search_visible: bool,
    pub search_status: String,
    pub sidebar_visible: bool,
    pub bookmarks_visible: bool,
    pub page_tools_visible: bool,
    pub annotation_list_visible: bool,
    pub note_visible: bool,
    pub note_placement: bool,
    pub pending_open: bool,
    pub pending_close: bool,
    pub deck_visible: bool,
    pub more_menu_visible: bool,
    pub view_menu_visible: bool,
    pub context_visible: bool,
    pub page_text_visible: bool,
    pub signature_visible: bool,
    pub digital_visible: bool,
    pub recents_enabled: bool,
    pub dark_mode: bool,
    pub reduced_motion: bool,
}

/// Shorten text that comes from the document or the file system.
pub fn bounded(text: &str) -> String {
    text.chars().take(MAX_TEXT_CHARS).collect()
}

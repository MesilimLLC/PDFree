//! Local command routing and coarse document markers. No independent PDF index.
use super::State;
use crate::{AppWindow, DeckRow, MapTick, agent_ipc, settings};
use slint::{Model, ModelRc, SharedString, VecModel};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

pub(super) enum Command {
    Action(&'static str),
    Page(usize),
    Hit { search: u64, index: usize },
    Recent(SharedString),
    Disabled,
}

// Keep these actions on the same dispatch path as their toolbar equivalents.
const ACTIONS: &[(&str, &str, &str)] = &[
    ("Open PDF", "open", "Ctrl+O"),
    ("Go to page", "page-picker", ""),
    ("Read page text", "read-page-text", ""),
    ("Find in document", "find", "Ctrl+F"),
    ("Save", "save", "Ctrl+S"),
    ("Save as copy", "save-as", "Ctrl+Shift+S"),
    ("Close document", "close-document", "Ctrl+W"),
    ("Print", "print", "Ctrl+P"),
    ("Pages", "thumbnails", ""),
    ("Bookmarks", "bookmarks", ""),
    ("Form", "form-fill", ""),
    ("Manage pages", "page-tools", ""),
    ("Notes and highlights on this page", "annotation-list", ""),
    ("Highlight selection", "annotate-highlight", ""),
    ("Add note", "annotate-note", ""),
    ("Undo", "undo", "Ctrl+Z"),
    ("Redo", "redo", "Ctrl+Y"),
    ("Zoom in", "zoom-in", "Ctrl++"),
    ("Zoom out", "zoom-out", "Ctrl+-"),
    ("Fit width", "fit-width", "Ctrl+0"),
    ("Fit page", "fit-page", ""),
    ("Continuous view", "view-continuous", ""),
    ("Single page view", "view-single", ""),
    ("Facing pages", "view-facing", ""),
    ("Toggle light or dark mode", "toggle-theme", ""),
    ("Animation settings…", "motion-settings", ""),
    ("Agent control…", "agent-settings", ""),
    ("Keyboard shortcuts", "keyboard-help", ""),
    ("About PDFree", "about", ""),
    ("Toggle recent files", "toggle-recents", ""),
    ("Clear recent files", "clear-recents", ""),
];

fn rank(label: &str, query: &str) -> Option<usize> {
    let label = label.to_lowercase();
    if let Some(index) = label.find(query) {
        return Some(index);
    }
    let mut chars = label.chars();
    let mut score = 100;
    for c in query.chars().filter(|c| !c.is_whitespace()) {
        score += chars.position(|candidate| candidate == c)?;
    }
    Some(score)
}

fn page_number(input: &str, count: usize) -> Option<usize> {
    let input = input.trim();
    if !input.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    input
        .parse::<usize>()
        .ok()
        .filter(|page| (1..=count).contains(page))
}

impl State {
    pub fn workbench_blocked(&self, ui: &AppWindow) -> bool {
        self.dialog_open
            || ui.get_file_busy()
            || ui.get_pending_open()
            || ui.get_rename_active()
            || ui.get_note_visible()
            || (ui.get_page_tools_visible() && !ui.get_delete_pages_preview().is_empty())
            || ui.get_annotation_list_visible()
            || ui.get_highlight_visible()
            || ui.get_signature_visible()
            || ui.get_digital_visible()
            || ui.get_page_text_visible()
            || ui.get_motion_settings_visible()
    }

    fn command_reason(&self, ui: &AppWindow, command: &str) -> &'static str {
        if self.workbench_blocked(ui) {
            return "Finish the current task";
        }
        match command {
            "open" | "toggle-theme" | "keyboard-help" | "about" | "toggle-recents"
            | "motion-settings" | "agent-settings" => "",
            "clear-recents" => {
                if ui.get_recent_paths().row_count() == 0 {
                    "No recent files"
                } else {
                    ""
                }
            }
            "close-document" if self.document.path.is_some() => "",
            _ if !ui.get_ready() => "Open a PDF first",
            "page-tools" if !ui.get_can_assemble() => "Page editing not permitted",
            "annotate-note" | "annotate-highlight" if !ui.get_can_annotate() => {
                "Annotations not permitted"
            }
            "annotate-highlight"
                if !ui.get_selection_single_page() || ui.get_selection_text().is_empty() =>
            {
                "Select text on one page"
            }
            "undo" if !ui.get_can_undo() => "Nothing to undo",
            "redo" if !ui.get_can_redo() => "Nothing to redo",
            _ => "",
        }
    }

    pub(super) fn workbench_action(&mut self, ui: &AppWindow, action: &str) -> bool {
        match action {
            "read-page-text" => {
                if ui.get_ready() && !self.workbench_blocked(ui) {
                    self.show_page_text(ui, (ui.get_current_page_number() - 1).max(0) as usize);
                    ui.invoke_focus_page_text();
                }
            }
            "page-text-previous" | "page-text-next" => {
                if ui.get_page_text_visible() {
                    let delta = if action == "page-text-next" { 1 } else { -1 };
                    let page = ui.get_page_text_number() - 1 + delta;
                    if (0..ui.get_page_count()).contains(&page) {
                        self.navigate(ui, page as usize);
                        self.show_page_text(ui, page as usize);
                        ui.invoke_focus_page_text();
                    }
                }
            }
            "close-page-text" => {
                self.tools.close_page_text(ui);
                ui.invoke_focus_document();
            }
            "command-deck" => {
                if !self.workbench_blocked(ui) && ui.get_help_title().is_empty() {
                    // The deck takes focus. A delayed form focus restore must
                    // not pull it back when an in-flight edit finishes.
                    self.form_browser_focus_left();
                    self.form_focus_left();
                    ui.invoke_remember_deck_focus();
                    ui.set_more_menu_visible(false);
                    ui.set_context_visible(false);
                    ui.set_page_menu_visible(false);
                    ui.set_deck_query("".into());
                    self.update_deck(ui, "");
                    ui.set_deck_visible(true);
                    ui.invoke_focus_deck();
                } else {
                    ui.set_deck_from_toolbar(false);
                    ui.set_deck_from_more(false);
                }
            }
            "close-document" => {
                if self.document.path.is_some() && !self.workbench_blocked(ui) {
                    self.request_close_kind(ui, true);
                }
            }
            "page-picker" => {
                if ui.get_ready() && !self.workbench_blocked(ui) {
                    ui.invoke_show_page_picker();
                }
            }
            "toggle-theme" => ui.set_dark_mode(!ui.get_dark_mode()),
            // Both panels share one surface, so they block and close alike.
            // "agent-settings" is left out of the agent's action catalog: an
            // agent cannot open the panel that sets its own access.
            "motion-settings" | "agent-settings" => {
                if !self.workbench_blocked(ui) && ui.get_help_title().is_empty() {
                    ui.set_more_menu_visible(false);
                    let agent = action == "agent-settings";
                    ui.set_settings_page(i32::from(agent));
                    ui.set_motion_settings_visible(true);
                    ui.set_agent_control_unsaved(false);
                    self.show_agent_control(ui);
                    ui.set_help_title(
                        if agent {
                            "Agent control"
                        } else {
                            "Animation settings"
                        }
                        .into(),
                    );
                    ui.invoke_focus_motion_settings();
                } else {
                    ui.set_motion_return_more(false);
                    ui.set_motion_return_find(false);
                }
            }
            "toggle-recents" => {
                if ui.get_recents_enabled() {
                    ui.set_recents_enabled(false);
                    settings::set_recents(ui, Vec::new());
                } else {
                    ui.set_recents_enabled(true);
                }
            }
            "clear-recents" => settings::set_recents(ui, Vec::new()),
            "remove-missing-recent" => {
                // Recents may have been reordered while this help panel stayed open.
                // Remove the unavailable path itself rather than a stale position.
                let missing = ui.get_missing_recent();
                if !missing.is_empty() && !Path::new(missing.as_str()).is_file() {
                    settings::set_recents(
                        ui,
                        ui.get_recent_paths()
                            .iter()
                            .filter(|path| path != &missing)
                            .collect(),
                    );
                }
                ui.set_missing_recent("".into());
                ui.set_help_title("".into());
                ui.invoke_focus_document();
            }
            "keyboard-help" | "about" => {
                let (title, body) = if action == "keyboard-help" {
                    ("Keyboard shortcuts", "")
                } else {
                    (
                        "About PDFree",
                        "PDFree is an offline PDF viewer and editor.\n\nIt requires no account and sends no telemetry. Recent files are optional and stored on this computer.",
                    )
                };
                ui.set_help_title(title.into());
                ui.set_help_body(body.into());
                ui.invoke_focus_help();
            }
            _ => return false,
        }
        true
    }

    /// Show what is saved. Another window may change it while this panel is
    /// open, and a choice that looks selected already cannot be made again.
    pub fn show_agent_control(&self, ui: &AppWindow) {
        if ui.get_motion_settings_visible() && ui.get_settings_page() == 1 {
            let saved = agent_ipc::saved_mode(self.agent_control_file.as_deref());
            ui.set_agent_control_mode(agent_ipc::mode_choice(saved));
        }
    }

    /// Save at once. When that fails, say so and show what still applies.
    pub fn choose_agent_control(&self, ui: &AppWindow, choice: i32) {
        let mode = agent_ipc::mode_from_choice(choice);
        let saved = agent_ipc::save_mode(self.agent_control_file.as_deref(), mode);
        ui.set_agent_control_unsaved(saved.is_err());
        self.show_agent_control(ui);
    }

    pub fn go_to_page(&mut self, ui: &AppWindow, input: &str) -> bool {
        if !ui.get_ready() || self.workbench_blocked(ui) {
            return false;
        }
        let count = self.viewport.sizes.len();
        let Some(page) = page_number(input, count) else {
            ui.set_page_error(format!("Enter a page from 1 to {count}.").into());
            return false;
        };
        ui.set_page_error("".into());
        self.navigate(ui, page - 1);
        true
    }

    pub fn request_drop(&mut self, ui: &AppWindow, path: PathBuf) {
        if !self.workbench_blocked(ui)
            && !ui.get_deck_visible()
            && ui.get_help_title().is_empty()
            && path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
        {
            self.request_open(ui, path);
        }
    }

    pub fn open_recent(&mut self, ui: &AppWindow, index: usize) {
        if !ui.get_recents_enabled() || self.workbench_blocked(ui) {
            return;
        }
        let Some(path) = ui.get_recent_paths().row_data(index) else {
            return;
        };
        self.open_recent_path(ui, path);
    }

    fn open_recent_path(&mut self, ui: &AppWindow, path: SharedString) {
        if !ui.get_recents_enabled() {
            return;
        }
        if Path::new(path.as_str()).is_file() {
            self.request_open(ui, PathBuf::from(path.as_str()));
        } else {
            // Present removal as an explicit action rather than silently losing history.
            ui.set_help_title("Recent file unavailable".into());
            ui.set_help_body(
                "The file may have moved. Use Remove from recent files to take it off the list."
                    .into(),
            );
            ui.set_missing_recent(path);
            ui.invoke_focus_help();
        }
    }

    pub fn update_deck(&mut self, ui: &AppWindow, input: &str) {
        let query = input.trim().to_lowercase();
        let mut rows = Vec::new();
        let mut add = |score, label: String, detail: String, enabled, command| {
            rows.push((
                score,
                DeckRow {
                    label: label.into(),
                    detail: detail.into(),
                    available: enabled,
                },
                command,
            ))
        };
        let count = self.viewport.sizes.len();
        if !query.is_empty() && query.bytes().all(|c| c.is_ascii_digit()) && count > 0 {
            if let Some(page) = page_number(&query, count) {
                add(
                    0,
                    format!("Go to page {page}"),
                    String::new(),
                    true,
                    Command::Page(page),
                );
            } else {
                add(
                    0,
                    "Page out of range".into(),
                    format!("1–{count}"),
                    false,
                    Command::Disabled,
                );
            }
        }
        for &(label, action, hint) in ACTIONS {
            if let Some(score) = rank(label, &query) {
                let reason = self.command_reason(ui, action);
                add(
                    score + 1,
                    label.into(),
                    if reason.is_empty() { hint } else { reason }.into(),
                    reason.is_empty(),
                    Command::Action(action),
                );
            }
        }
        for path in ui.get_recent_paths().iter() {
            let name = Path::new(path.as_str())
                .file_name()
                .unwrap_or_default()
                .to_string_lossy();
            if let Some(score) = rank(&name, &query) {
                add(
                    score + if query.is_empty() { 0 } else { 2 },
                    name.into_owned(),
                    "Recent file".into(),
                    true,
                    Command::Recent(path),
                );
            }
        }
        let find_query = ui.get_search_query().to_lowercase();
        if ui.get_ready() && !find_query.is_empty() {
            // Bound the row model and stop at the first batch of matching hits.
            for (display_n, (i, hit)) in self
                .tools
                .hits()
                .iter()
                .enumerate()
                .filter(|(_, hit)| {
                    query.is_empty()
                        || find_query.contains(&query)
                        || query == "find"
                        || rank(&format!("page {}", hit.page + 1), &query).is_some()
                })
                .take(48)
                .enumerate()
            {
                add(
                    if query.is_empty() { 2 } else { 1 },
                    format!("Find match {} · page {}", display_n + 1, hit.page + 1),
                    "Current search".into(),
                    true,
                    Command::Hit {
                        search: self.tools.search_id(),
                        index: i,
                    },
                );
            }
        }
        rows.sort_by_key(|r| r.0);
        rows.truncate(64);
        let (model, commands): (Vec<_>, Vec<_>) = rows
            .into_iter()
            .map(|(_, row, command)| (row, command))
            .unzip();
        self.deck = commands;
        ui.set_deck_index(
            model
                .iter()
                .position(|row| row.available)
                .map_or(-1, |i| i as i32),
        );
        ui.set_deck_rows(ModelRc::new(VecModel::from(model)));
    }

    pub fn step_deck(&self, ui: &AppWindow, direction: i32) {
        let model = ui.get_deck_rows();
        let index = ui.get_deck_index();
        let next = if direction < 0 {
            (0..index)
                .rev()
                .find(|&i| model.row_data(i as usize).is_some_and(|r| r.available))
        } else {
            (index + 1..model.row_count() as i32)
                .find(|&i| model.row_data(i as usize).is_some_and(|r| r.available))
        };
        if let Some(next) = next {
            ui.set_deck_index(next);
        }
    }

    fn show_page_text(&mut self, ui: &AppWindow, page: usize) {
        self.tools
            .show_page_text(ui, &self.engine, self.document.document, page);
    }

    pub fn accept_deck(&mut self, ui: &AppWindow, index: usize) -> Option<&'static str> {
        if !ui.get_deck_visible()
            || self.workbench_blocked(ui)
            || !ui
                .get_deck_rows()
                .row_data(index)
                .is_some_and(|r| r.available)
        {
            return None;
        }
        match self.deck.get(index)? {
            Command::Action(action) if self.command_reason(ui, action).is_empty() => {
                if matches!(*action, "motion-settings" | "agent-settings") {
                    ui.invoke_remember_motion_focus();
                }
                ui.invoke_dismiss_deck();
                Some(*action)
            }
            Command::Page(page) => {
                ui.invoke_dismiss_deck();
                self.go_to_page(ui, &page.to_string());
                None
            }
            Command::Hit { search, index } if *search == self.tools.search_id() => {
                ui.invoke_dismiss_deck();
                if let Some((page, top)) = self.tools.select_hit(*index) {
                    self.tools.refresh_search_status(ui);
                    self.go_to_hit(ui, page, top);
                }
                None
            }
            Command::Recent(path) => {
                ui.invoke_dismiss_deck();
                self.open_recent_path(ui, path.clone());
                None
            }
            _ => None,
        }
    }

    pub(super) fn update_map(&mut self, ui: &AppWindow) {
        let stamp = (ui.get_map_height(), ui.get_page_count());
        if self.map_stamp == Some(stamp) {
            return;
        }
        self.map_stamp = Some(stamp);
        let (height, pages) = stamp;
        let mut ticks = Vec::new();
        if height > 1 && pages > 0 {
            for (search, mut sources) in [
                (
                    true,
                    Box::new(self.tools.hits().iter().map(|h| h.page))
                        as Box<dyn Iterator<Item = usize>>,
                ),
                (
                    false,
                    Box::new(self.editor.annotation_pages.iter().copied()),
                ),
            ] {
                let mut buckets = BTreeMap::new();
                for page in sources.by_ref().filter(|&p| p < pages as usize) {
                    let position = (page as f32 + 0.5) / pages as f32;
                    buckets
                        .entry((position * height as f32) as usize)
                        .or_insert(position);
                }
                ticks.extend(
                    buckets
                        .into_values()
                        .map(|position| MapTick { search, position }),
                );
            }
        }
        ui.set_map_ticks(ModelRc::new(VecModel::from(ticks)));
    }

    pub fn zoom_at(&mut self, ui: &AppWindow, zoom_in: bool, x: f32, y: f32) {
        self.finish_zoom_motion(ui);
        if ui.get_ready()
            && !self.workbench_blocked(ui)
            && let Some(zoom) = self
                .viewport
                .compute_zoom(ui, if zoom_in { "zoom-in" } else { "zoom-out" })
        {
            self.prepare_zoom(zoom);
            self.viewport.apply_zoom(ui, zoom, x, y);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{page_number, rank};
    #[test]
    fn typed_page_bounds_and_fuzzy_commands() {
        assert_eq!(page_number(" 743 ", 1000), Some(743));
        for value in [
            "0",
            "1001",
            "-1",
            "+2",
            "1.5",
            "",
            "999999999999999999999999",
        ] {
            assert_eq!(page_number(value, 1000), None);
        }
        assert!(rank("Manage pages", "manage").unwrap() < rank("Manage pages", "mnp").unwrap());
        assert_eq!(rank("Manage pages", "zoo"), None);
    }
}

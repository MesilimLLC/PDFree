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
    Setting(i32),
    Disabled,
}

// Keep these actions on the same dispatch path as their toolbar equivalents.
// The last field is the group heading. The empty deck lists the groups in this
// order, the left column first; an action with no group only turns up by typing.
const ACTIONS: &[(&str, &str, &str, &str)] = &[
    ("Open PDF", "open", "Ctrl+O", "File"),
    ("Save", "save", "Ctrl+S", "File"),
    ("Save as copy", "save-as", "Ctrl+Shift+S", "File"),
    ("Print", "print", "Ctrl+P", "File"),
    ("Close document", "close-document", "Ctrl+W", "File"),
    ("Undo", "undo", "Ctrl+Z", "Edit"),
    ("Redo", "redo", "Ctrl+Y", "Edit"),
    ("Highlight", "toggle-highlight", "Ctrl+Shift+H", ""),
    (
        "Highlight selection",
        "annotate-highlight",
        "Ctrl+Shift+H",
        "Edit",
    ),
    ("Add note", "annotate-note", "", "Edit"),
    ("Notes and highlights", "annotation-list", "", "Edit"),
    ("Form", "form-fill", "", "Edit"),
    ("Manage pages", "page-tools", "", "Edit"),
    ("Find in document", "find", "Ctrl+F", "Go to"),
    ("Go to page", "page-picker", "", "Go to"),
    ("Read page text", "read-page-text", "", "Go to"),
    ("Make searchable copy", "make-searchable", "", ""),
    ("Pages", "thumbnails", "", "Go to"),
    ("Bookmarks", "bookmarks", "", "Go to"),
    ("Zoom in", "zoom-in", "Ctrl++", "View"),
    ("Zoom out", "zoom-out", "Ctrl+-", "View"),
    ("Fit width", "fit-width", "Ctrl+0", "View"),
    ("Fit page", "fit-page", "", "View"),
    ("Continuous view", "view-continuous", "", "View"),
    ("Single page view", "view-single", "", "View"),
    ("Facing pages", "view-facing", "", "View"),
    ("Keyboard shortcuts", "keyboard-help", "", ""),
    ("About PDFree", "about", "", ""),
];
const RIGHT_GROUPS: [&str; 2] = ["Go to", "View"];

/// What typing can find on the Settings screen, with the row it opens at.
const SETTINGS: &[(&str, i32)] = &[
    ("Settings", 0),
    ("Dark or light mode", 0),
    ("High contrast", 1),
    ("Animations", 2),
    ("Remember recent files", 3),
    ("Clear recent files", 4),
    ("Clear form detection cache", 5),
    ("Agent control", 6),
];

const HEADING: f32 = 28.;

/// Give each row its column and offset, and return the height of them all.
/// Rows of a group share a column; everything else spans the width.
fn lay_out(rows: &mut [(DeckRow, &str)], two_columns: bool, row_height: f32) -> f32 {
    // Bottom of the left column, the right column and the whole list.
    let (mut left, mut right, mut bottom) = (0f32, 0f32, 0f32);
    let mut previous = "";
    for (row, group) in rows {
        let column = if !two_columns || !ACTIONS.iter().any(|a| !group.is_empty() && a.3 == *group)
        {
            -1
        } else {
            i32::from(RIGHT_GROUPS.contains(group))
        };
        let y = match column {
            0 => &mut left,
            1 => &mut right,
            _ => &mut bottom,
        };
        if !group.is_empty() && previous != *group {
            row.group = (*group).into();
            *y += HEADING;
        }
        previous = *group;
        row.column = column;
        row.top = *y;
        *y += row_height;
        bottom = bottom.max(left).max(right);
    }
    bottom
}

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

fn shortcut_hint(hint: &str) -> String {
    if cfg!(target_os = "macos") {
        hint.replace("Ctrl", "Cmd")
    } else {
        hint.to_owned()
    }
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
            || ui.get_settings_visible()
    }

    fn command_reason(&self, ui: &AppWindow, command: &str) -> &'static str {
        if self.workbench_blocked(ui) {
            return "Finish the current task";
        }
        match command {
            "open" | "keyboard-help" | "about" => "",
            "close-document" if self.document.path.is_some() => "",
            _ if !ui.get_ready() => "Open a PDF first",
            "page-tools" if !ui.get_can_assemble() => "Page editing not permitted",
            "annotate-note" | "annotate-highlight" | "toggle-highlight"
                if !ui.get_can_annotate() =>
            {
                "Annotations not permitted"
            }
            "annotate-highlight" | "toggle-highlight"
                if !ui.get_selection_single_page() || ui.get_selection_text().is_empty() =>
            {
                "Select text on one page"
            }
            "make-searchable" if !ui.get_can_copy() => "Copying is not permitted",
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
            "make-searchable" => {
                if ui.get_ready() && !self.workbench_blocked(ui) {
                    self.make_searchable_copy(ui);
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
                    ui.set_context_visible(false);
                    ui.set_page_menu_visible(false);
                    ui.set_deck_query("".into());
                    self.update_deck(ui, "");
                    ui.set_deck_visible(true);
                    ui.set_deck_focus_pending(true);
                    ui.invoke_focus_deck();
                } else {
                    ui.set_deck_from_toolbar(false);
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

    /// Show the Settings screen with one of its rows focused.
    pub fn open_settings(&mut self, ui: &AppWindow, row: i32) {
        // Already open: keep where focus goes back to.
        if ui.get_settings_visible() {
            return;
        }
        if self.workbench_blocked(ui) || !ui.get_help_title().is_empty() {
            ui.invoke_clear_settings_return();
            return;
        }
        // The gear can be reached behind the Deck, which shares the panel.
        if ui.get_deck_visible() {
            ui.invoke_dismiss_deck();
        }
        // Left open, its next dismissal would pull focus out from the screen.
        ui.set_highlight_options_visible(false);
        ui.set_settings_focus(row);
        ui.set_agent_control_unsaved(false);
        ui.set_settings_visible(true);
        self.show_agent_control(ui);
        ui.set_help_title("Settings".into());
    }

    /// Show what is saved. Another window may change it while this panel is
    /// open, and a choice that looks selected already cannot be made again.
    pub fn show_agent_control(&self, ui: &AppWindow) {
        if ui.get_settings_visible() {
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
        ui.set_deck_searching(!query.is_empty());
        let mut rows = Vec::new();
        let mut add = |score, group: &'static str, label: String, detail: String, on, command| {
            rows.push((
                score,
                group,
                DeckRow {
                    label: label.into(),
                    detail: detail.into(),
                    available: on,
                    ..Default::default()
                },
                command,
            ))
        };
        let count = self.viewport.sizes.len();
        if !query.is_empty() && query.bytes().all(|c| c.is_ascii_digit()) && count > 0 {
            if let Some(page) = page_number(&query, count) {
                add(
                    0,
                    "",
                    format!("Go to page {page}"),
                    String::new(),
                    true,
                    Command::Page(page),
                );
            } else {
                add(
                    0,
                    "",
                    "Page out of range".into(),
                    format!("1–{count}"),
                    false,
                    Command::Disabled,
                );
            }
        }
        for &(label, action, hint, group) in ACTIONS {
            if query.is_empty() && group.is_empty() {
                continue;
            }
            if let Some(score) = rank(label, &query) {
                let reason = self.command_reason(ui, action);
                add(
                    score + 1,
                    if query.is_empty() { group } else { "" },
                    label.into(),
                    if reason.is_empty() {
                        shortcut_hint(hint)
                    } else {
                        reason.to_owned()
                    },
                    reason.is_empty(),
                    Command::Action(action),
                );
            }
        }
        // Settings stay out of the list until someone types for one.
        if !query.is_empty() {
            let reason = if self.workbench_blocked(ui) {
                "Finish the current task"
            } else if !ui.get_help_title().is_empty() {
                "Close the message first"
            } else {
                ""
            };
            for &(label, row) in SETTINGS {
                if let Some(score) = rank(label, &query) {
                    add(
                        score + 1,
                        "",
                        label.into(),
                        if reason.is_empty() {
                            "Settings"
                        } else {
                            reason
                        }
                        .into(),
                        reason.is_empty(),
                        Command::Setting(row),
                    );
                }
            }
        }
        for path in ui.get_recent_paths().iter() {
            let name = Path::new(path.as_str())
                .file_name()
                .unwrap_or_default()
                .to_string_lossy();
            if let Some(score) = rank(&name, &query) {
                add(
                    // With nothing typed, recents follow the commands.
                    if query.is_empty() { 0 } else { score + 2 },
                    if query.is_empty() { "Recent files" } else { "" },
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
                    if query.is_empty() { 0 } else { 1 },
                    if query.is_empty() { "Find matches" } else { "" },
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
        // Stable, so the empty deck keeps the order the rows were added in.
        if !query.is_empty() {
            rows.sort_by_key(|r| r.0);
            rows.truncate(64);
        }
        let (mut model, commands): (Vec<_>, Vec<_>) = rows
            .into_iter()
            .map(|(_, group, row, command)| ((row, group), command))
            .unzip();
        let row_height = if ui.get_high_contrast() { 36. } else { 32. };
        let height = lay_out(&mut model, ui.get_deck_columns() == 2, row_height);
        ui.set_deck_content_height(if model.is_empty() { 24. } else { height });
        let model: Vec<DeckRow> = model.into_iter().map(|(row, _)| row).collect();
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
        let Some(current) = usize::try_from(index).ok().and_then(|i| model.row_data(i)) else {
            return;
        };
        // Stay in the column. A full-width row below leads back up the left one.
        let reachable = |i: i32| {
            model.row_data(i as usize).is_some_and(|row| {
                row.available
                    && (row.column == current.column
                        || row.column < 0
                        || (current.column < 0 && row.column == 0))
            })
        };
        let next = if direction < 0 {
            (0..index).rev().find(|&i| reachable(i))
        } else {
            (index + 1..model.row_count() as i32).find(|&i| reachable(i))
        };
        if let Some(next) = next {
            ui.set_deck_index(next);
        }
    }

    /// Move to the nearest runnable row of the other column.
    pub fn side_deck(&self, ui: &AppWindow, direction: i32) {
        let model = ui.get_deck_rows();
        let Some(current) = usize::try_from(ui.get_deck_index())
            .ok()
            .and_then(|i| model.row_data(i))
        else {
            return;
        };
        if current.column < 0 {
            return;
        }
        let next = model
            .iter()
            .enumerate()
            .filter(|(_, row)| row.available && row.column == current.column + direction.signum())
            .filter(|(_, row)| row.column >= 0)
            .min_by(|(_, a), (_, b)| {
                (a.top - current.top)
                    .abs()
                    .total_cmp(&(b.top - current.top).abs())
            });
        if let Some((next, _)) = next {
            ui.set_deck_index(next as i32);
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
                ui.invoke_dismiss_deck();
                Some(*action)
            }
            // A message over the Deck must be closed first, or nothing opens.
            Command::Setting(row) if ui.get_help_title().is_empty() => {
                ui.invoke_remember_settings_focus();
                ui.invoke_dismiss_deck();
                self.open_settings(ui, *row);
                None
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

    fn make_searchable_copy(&mut self, ui: &AppWindow) {
        let Some(path) = self.document.path.clone() else {
            ui.set_file_message("Open a PDF first.".into());
            return;
        };
        let stem = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("document");
        let output = path.with_file_name(format!("{stem}-searchable.pdf"));
        if output.exists() {
            ui.set_file_message(
                format!(
                    "{} already exists. Choose another name or move that file.",
                    output.display()
                )
                .into(),
            );
            return;
        }
        if !ui.get_can_copy() {
            ui.set_file_message("Copying is not permitted.".into());
            return;
        }
        if self.searchable_rx.is_some() || ui.get_file_busy() {
            ui.set_file_message("A file operation is already running. Try again.".into());
            return;
        }
        let language =
            crate::i18n::ocr_language(crate::i18n::locale_for_index(ui.get_form_locale()));
        self.engine.set_ocr_language(language);
        ui.set_file_busy(true);
        ui.set_file_message("Recognizing sparse pages…".into());
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::channel();
        let worker_cancel = cancel.clone();
        let worker_path = path.clone();
        let worker_output = output.clone();
        let language = language.to_string();
        std::thread::spawn(move || {
            let result = pdfree_automation::write_searchable_copy_with_cancel(
                &worker_path,
                &worker_output,
                &language,
                None,
                &worker_cancel,
            )
            .map(|pages| (worker_output, pages));
            let _ = tx.send(result);
        });
        self.searchable_cancel = Some(cancel);
        self.searchable_rx = Some(rx);
    }

    pub(super) fn finish_searchable_copy(&mut self, ui: &AppWindow) {
        let Some(rx) = self.searchable_rx.as_ref() else {
            return;
        };
        match rx.try_recv() {
            Ok(Ok((output, pages))) => {
                self.searchable_rx = None;
                self.searchable_cancel = None;
                ui.set_file_busy(false);
                ui.set_file_message(
                    format!(
                        "Wrote {} with a searchable text layer on {pages} page{}.",
                        output.display(),
                        if pages == 1 { "" } else { "s" }
                    )
                    .into(),
                );
            }
            Ok(Err(error)) => {
                self.searchable_rx = None;
                self.searchable_cancel = None;
                ui.set_file_busy(false);
                ui.set_file_message(error.into());
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.searchable_rx = None;
                self.searchable_cancel = None;
                ui.set_file_busy(false);
                ui.set_file_message("Searchable copy failed.".into());
            }
        }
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
    use super::{ACTIONS, page_number, rank};

    #[test]
    fn every_deck_command_runs_an_action_the_window_knows() {
        for (label, action, _, _) in ACTIONS {
            // The catalog matches the window file. Agents have no use for the
            // page picker, so the Deck alone starts it.
            assert!(
                *action == "page-picker" || crate::agent_ipc::action_spec(action).is_some(),
                "{label} runs the unknown action {action}"
            );
        }
    }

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

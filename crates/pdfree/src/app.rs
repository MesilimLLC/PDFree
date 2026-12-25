use crate::{AppWindow, trace::Trace};
#[path = "workbench.rs"]
mod workbench;
use benchmark::{BenchmarkAction, BenchmarkManager};
use document_manager::DocumentManager;
use pdf_engine::{Engine, EngineError, Event};
use render_manager::RenderManager;
use slint::{ComponentHandle, ModelRc, VecModel};
use std::{path::PathBuf, time::Duration};
use viewer_core::Viewport;
use viewport::ViewportManager;

#[cfg(test)]
#[path = "reader_tests.rs"]
mod reader_tests;

#[path = "benchmark.rs"]
mod benchmark;
#[path = "document_manager.rs"]
mod document_manager;
#[path = "editing.rs"]
mod editing;
#[path = "forms.rs"]
mod forms;
#[path = "motion.rs"]
mod motion;
#[path = "navigation.rs"]
mod navigation;
#[path = "render_manager.rs"]
mod render_manager;
#[path = "signature_pad.rs"]
mod signature_pad;
#[path = "viewport.rs"]
mod viewport;

pub use editing::ToolDialog;
pub use forms::{FieldMapDialog, ValuesDialog};
pub(crate) use forms::{reveal_browser_row, update_browser_window};

/// A signature detail as it is counted and signed. The note fields wrap, so a
/// paste can carry line breaks or tabs; signing refuses control characters.
/// The editors keep the pasted text, which preserves their caret and undo.
fn one_line(value: &str) -> String {
    value.replace("\r\n", " ").replace(['\r', '\n', '\t'], " ")
}

/// The optional details the signing dialog currently holds.
fn signing_details(ui: &AppWindow) -> pdf_engine::SigningDetails {
    pdf_engine::SigningDetails {
        reason: one_line(&ui.get_digital_reason()),
        location: one_line(&ui.get_digital_location()),
        contact: one_line(&ui.get_digital_contact()),
    }
}

/// Create a window with the English panel copy already applied. Settings can
/// replace it before the first show, and tests get the same defaults.
pub fn new_window() -> Result<AppWindow, slint::PlatformError> {
    let ui = AppWindow::new()?;
    let limit = pdf_engine::SigningDetails::MAX_FIELD_CHARACTERS as i32;
    ui.set_digital_field_limit(limit);
    ui.on_digital_field_count(|value| {
        i32::try_from(pdf_engine::SigningDetails::field_character_count(
            &one_line(&value),
        ))
        .unwrap_or(i32::MAX)
    });
    ui.on_digital_format_overage(move |template, excess| {
        crate::i18n::interpolate_overage(template.as_str(), excess, limit).into()
    });
    crate::i18n::apply_defaults(&ui, viewer_core::Locale::EnUs);
    Ok(ui)
}

pub struct State {
    pub(crate) engine: Engine,
    trace: Trace,
    pub(crate) document: DocumentManager,
    viewport: ViewportManager,
    zoom_motion: Option<motion::ZoomMotion>,
    render: RenderManager,
    benchmark: BenchmarkManager,
    pub(crate) navigation: navigation::Navigation,
    pub(crate) tools: crate::features::ReaderTools,
    pub(crate) editor: editing::Editor,
    pub(crate) forms: forms::Forms,
    pub(crate) dialog_open: bool,
    eraser_origin: Option<(f32, f32)>,
    /// Where the agent control choice is saved. Tests leave it out.
    pub(crate) agent_control_file: Option<PathBuf>,
    deck: Vec<workbench::Command>,
    map_stamp: Option<(i32, i32)>,
    searchable_rx: Option<std::sync::mpsc::Receiver<Result<(PathBuf, usize), String>>>,
    searchable_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
}

impl State {
    #[cfg(test)]
    pub fn new(trace: Trace, benchmark: bool) -> Self {
        Self::new_with_detection_cache(trace, benchmark, None)
    }

    /// `detection_cache` enables page results on disk. Tests and callers that
    /// need isolated state pass None.
    pub fn new_with_detection_cache(
        trace: Trace,
        benchmark: bool,
        detection_cache: Option<PathBuf>,
    ) -> Self {
        let workers = std::thread::available_parallelism()
            .map(usize::from)
            .unwrap_or(2)
            .saturating_sub(1)
            .clamp(1, 4);
        Self {
            engine: Engine::spawn_with_detection_cache(workers, detection_cache),
            trace,
            document: DocumentManager::new(),
            viewport: ViewportManager::new(),
            zoom_motion: None,
            render: RenderManager::new(),
            benchmark: BenchmarkManager::new(benchmark),
            navigation: Default::default(),
            tools: Default::default(),
            editor: Default::default(),
            forms: Default::default(),
            dialog_open: false,
            eraser_origin: None,
            agent_control_file: None,
            deck: Vec::new(),
            map_stamp: None,
            searchable_rx: None,
            searchable_cancel: None,
        }
    }

    pub fn set_event_notifier(&self, notifier: impl Fn() + Send + Sync + 'static) {
        self.engine.set_event_notifier(notifier);
    }

    pub fn prefetch_open(&mut self, path: PathBuf) {
        let doc = self.document.start_open(&self.engine, path, None);
        self.trace.event(
            "document_open_started",
            serde_json::json!({"document": doc}),
        );
    }

    pub fn finish_prefetch_open(&mut self, ui: &AppWindow) {
        self.viewport.generation += 1;
        self.document.apply_open_ui(ui);
        ui.set_loading(true);
        self.benchmark.reset_zoom_timer();
        self.tick(ui);
    }

    pub fn open(&mut self, ui: &AppWindow, path: PathBuf) {
        self.open_password(ui, path, None);
    }

    pub fn open_started_at(&self) -> std::time::Instant {
        self.document.open_started
    }

    fn open_password(&mut self, ui: &AppWindow, path: PathBuf, password: Option<String>) {
        self.reset_document_ui(ui);
        let doc = self
            .document
            .open_password(ui, &self.engine, path, password);
        ui.set_loading(true);
        self.benchmark.reset_zoom_timer();
        self.trace.event(
            "document_open_started",
            serde_json::json!({"document": doc}),
        );
    }

    fn reset_document_ui(&mut self, ui: &AppWindow) {
        if let Some(cancel) = &self.searchable_cancel {
            cancel.store(true, std::sync::atomic::Ordering::Release);
        }
        self.finish_zoom_motion(ui);
        self.reset_forms(ui);
        self.reset_editor(ui);
        self.tools.reset(ui);
        self.navigation.reset(ui);
        self.viewport.reset_for_open();
        self.eraser_origin = None;
        self.viewport.generation += 1;
        self.engine.cancel_detection();
        self.render.reset_for_open();
        self.map_stamp = None;
        ui.set_tiles(ModelRc::default());
        ui.set_previews(ModelRc::default());
        ui.set_pages(ModelRc::default());
        ui.set_page_numbers(ModelRc::default());
        ui.set_map_ticks(ModelRc::default());
        ui.set_render_message("".into());
        ui.set_page_error("".into());
        ui.set_deck_visible(false);
        ui.set_first_image(false);
        ui.set_ready(false);
        ui.set_loading(false);
        ui.set_document_name("".into());
        ui.set_file_message("".into());
        ui.set_dirty_document(false);
        ui.set_document_signed(false);
        ui.set_search_visible(false);
        ui.set_highlight_mode(false);
        // Keep the chosen highlight color across documents. The eraser is a
        // tool, not a color, so opening a PDF returns the toolbar to Highlight.
        if ui.get_highlight_color() == 4 {
            ui.set_highlight_color(0);
        }
        ui.set_highlight_options_visible(false);
        ui.set_page_menu_visible(false);
        ui.set_context_visible(false);
        ui.set_page_count(0);
        ui.set_current_page_number(1);
        ui.set_zoom_percent(100);
        ui.set_fit_page(false);
        if !ui.get_missing_recent().is_empty() {
            ui.set_missing_recent("".into());
            ui.set_help_title("".into());
        }
        ui.set_scroll_x(0.0);
        ui.set_scroll_y(0.0);
    }

    pub(super) fn unload(&mut self, ui: &AppWindow) {
        self.document.invalidate();
        self.engine.unload(self.document.document);
        self.reset_document_ui(ui);
        ui.set_document_name("".into());
        ui.set_status("Open a PDF to get started".into());
        ui.set_detail("".into());
        ui.invoke_focus_document();
    }

    pub fn password(&mut self, ui: &AppWindow, password: String) {
        ui.set_password("".into());
        if ui.get_password_required()
            && let Some(path) = self.document.path.clone()
        {
            self.open_password(ui, path, Some(password));
        }
    }

    pub fn search(&mut self, ui: &AppWindow, query: String) {
        self.map_stamp = None;
        self.tools
            .query(ui, &self.engine, self.document.document, query);
        self.tools
            .overlays(ui, &self.viewport.layout, self.viewport.zoom);
    }

    pub fn reader_pointer(&mut self, ui: &AppWindow, x: f32, y: f32, phase: i32) {
        if phase == 0 {
            self.finish_zoom_motion(ui);
        }
        if ui.get_form_mode() > 0 {
            self.form_pointer(ui, x, y, phase);
            return;
        }
        if phase == 3 {
            self.viewport.pointer = None;
            self.eraser_origin = None;
            return;
        }
        if !ui.get_note_visible()
            && !ui.get_note_placement()
            && ui.get_highlight_mode()
            && ui.get_highlight_color() == 4
            && ui.get_can_annotate()
            && !ui.get_file_busy()
        {
            if phase == 0 {
                self.viewport.pointer = None;
                self.eraser_origin = Some((x, y));
                self.tools.clear_selection(ui);
                self.tools
                    .overlays(ui, &self.viewport.layout, self.viewport.zoom);
            } else if phase == 2 {
                let (sx, sy) = self.eraser_origin.take().unwrap_or((x, y));
                self.erase_highlights_in_doc_rect(ui, sx, sy, x, y);
            }
            return;
        }
        if phase != 0 && self.viewport.pointer.is_none() {
            return;
        }
        if phase == 0 || phase == 2 {
            self.viewport.pointer = None;
        }
        if let Some((page, x, y)) = self.viewport.reader_position(x, y, phase != 0) {
            if ui.get_note_placement() && phase == 0 {
                self.page_point(ui, page, x, y);
            } else if !ui.get_note_visible() && !ui.get_note_placement() {
                self.select_text(ui, page, x, y, phase);
                if phase == 2
                    && ui.get_highlight_mode()
                    && ui.get_can_annotate()
                    && !ui.get_file_busy()
                {
                    self.apply_selected_highlight(ui);
                }
            }
        } else if phase == 0 {
            self.tools.clear_selection(ui);
            self.tools
                .overlays(ui, &self.viewport.layout, self.viewport.zoom);
        }
    }

    pub fn reader_click(&mut self, ui: &AppWindow, x: f32, y: f32) {
        if ui.get_form_mode() > 0
            || ui.get_note_visible()
            || (ui.get_highlight_mode() && ui.get_highlight_color() == 4)
        {
            return;
        }
        if let Some((page, x, y)) = self.viewport.reader_position(x, y, false) {
            self.activate_link(ui, page, x, y);
        }
    }

    pub fn reader_hover(&self, ui: &AppWindow, x: f32, y: f32) {
        if let Some((page, x, y)) = self.viewport.reader_position(x, y, false) {
            self.hover_link(ui, page, x, y);
        } else {
            ui.set_link_hover(false);
        }
    }

    pub fn select_text(&mut self, ui: &AppWindow, page: usize, x: f32, y: f32, phase: i32) {
        if !ui.get_can_copy() {
            self.viewport.pointer = None;
            return;
        }
        let Some(rect) = self.viewport.layout.pages.get(page).copied() else {
            return;
        };
        let doc_x = rect.x + x;
        let doc_y = rect.y + y;
        let target = self
            .viewport
            .layout
            .pages
            .iter()
            .enumerate()
            .filter(|(_, r)| r.width > 0.)
            .min_by(|(_, a), (_, b)| {
                let distance = |r: &viewer_core::PageRect| {
                    (r.x - doc_x).max(0.).max(doc_x - r.x - r.width).powi(2)
                        + (r.y - doc_y).max(0.).max(doc_y - r.y - r.height).powi(2)
                };
                distance(a).total_cmp(&distance(b))
            })
            .map(|(i, _)| i)
            .unwrap_or(page);
        let end = self.viewport.layout.pages[target];
        self.viewport.pointer = if phase == 2 { None } else { Some((page, x, y)) };
        self.tools.select(
            ui,
            target,
            doc_x - end.x,
            doc_y - end.y,
            phase,
            self.viewport.zoom,
        );
        self.tools
            .overlays(ui, &self.viewport.layout, self.viewport.zoom);
        self.viewport.dirty = true;
    }

    pub fn navigate(&mut self, ui: &AppWindow, page: usize) {
        self.finish_zoom_motion(ui);
        ui.set_note_placement(false);
        ui.set_note_anchor_visible(false);
        self.viewport.navigate(ui, page);
    }

    pub fn action(&mut self, ui: &AppWindow, action: &str) {
        // The Settings screen blocks the window, apart from its own buttons.
        if ui.get_settings_visible()
            && !matches!(
                action,
                "toggle-recents" | "clear-recents" | "form-clear-cache"
            )
        {
            return;
        }
        if ui.get_highlight_options_visible() {
            ui.invoke_dismiss_highlight_options();
        }
        let gesture_active = self.viewport.pointer.is_some();
        self.finish_zoom_motion(ui);
        self.viewport.pointer = None;
        if ui.get_pending_open() && !action.starts_with("pending-") {
            return;
        }
        if self.workbench_action(ui, action) {
            return;
        }
        if self.form_action(ui, action) {
            return;
        }
        if self.edit_action(ui, action) {
            return;
        }
        match action {
            "password-cancel" => {
                self.unload(ui);
                return;
            }
            "view-continuous" | "view-single" | "view-facing" => {
                self.viewport.handle_view_mode(ui, action);
                return;
            }
            "bookmarks" => {
                ui.set_bookmarks_visible(!ui.get_bookmarks_visible());
                ui.set_sidebar_visible(false);
                return;
            }
            "thumbnails" => {
                ui.set_sidebar_visible(!ui.get_sidebar_visible());
                ui.set_bookmarks_visible(false);
                return;
            }
            "find" => {
                if ui.get_ready() {
                    // The shortcut moves focus out of the browser. A delayed
                    // row restore must not take it back from Search.
                    self.form_browser_focus_left();
                    self.form_focus_left();
                    ui.set_form_list_focus(false);
                    ui.set_form_value_focus_pending(false);
                    ui.set_form_edit_focus_pending(false);
                    ui.set_search_visible(true);
                    ui.invoke_focus_search();
                }
                return;
            }
            "select-all" => {
                if ui.get_ready() && !self.viewport.sizes.is_empty() {
                    let page = self
                        .viewport
                        .current_page
                        .min(self.viewport.sizes.len() - 1);
                    let rect = self.viewport.layout.pages[page];
                    self.select_text(ui, page, 0.0, 0.0, 0);
                    self.select_text(ui, page, rect.width, rect.height, 2);
                }
                return;
            }
            "search-close" => {
                ui.set_search_visible(false);
                ui.set_search_query("".into());
                self.search(ui, String::new());
                ui.invoke_focus_document();
                return;
            }
            "search-next" | "search-previous" => {
                if let Some((page, top)) = self.tools.next_hit(action == "search-previous") {
                    self.tools.refresh_search_status(ui);
                    self.go_to_hit(ui, page, top);
                }
                return;
            }
            _ => {}
        }
        if self.viewport.sizes.is_empty() {
            return;
        }
        let current = self.viewport.layout.page_at(-ui.get_scroll_y() + 30.0);
        if let Some(new_zoom) = self.viewport.compute_zoom(ui, action) {
            let fit_width = action == "fit-width";
            let old_zoom = self.viewport.zoom;
            let cx = ui.get_view_width() / 2.;
            let cy = ui.get_view_height() / 2.;
            let snapshot = (matches!(action, "zoom-in" | "zoom-out")
                && ui.get_step_motion()
                && !gesture_active
                && !ui.get_file_busy()
                && ui.get_form_mode() == 0
                && !ui.get_note_placement()
                // The old viewport snapshot cannot cover areas revealed by zooming out.
                && viewer_core::clamp_zoom(new_zoom) > old_zoom)
                .then(|| {
                    let (page, _, _) = self.viewport.reader_position(
                        cx - ui.get_scroll_x(),
                        cy - ui.get_scroll_y(),
                        true,
                    )?;
                    // The preview renders against the post-zoom document width,
                    // so use it for the scrollbar clip as well.
                    let prospective = viewer_core::Layout::with_mode(
                        &self.viewport.sizes,
                        viewer_core::clamp_zoom(new_zoom),
                        (ui.get_view_width() - 14.).max(1.),
                        self.viewport.mode,
                        self.viewport.reading_page,
                    );
                    motion::ZoomSnapshot::capture(
                        ui,
                        &self.viewport.layout,
                        page,
                        prospective.width,
                    )
                })
                .flatten();
            if action == "fit-page" || action == "fit-width" {
                ui.set_fit_page(action == "fit-page");
            }
            self.prepare_zoom(new_zoom);
            self.viewport.fit_width = fit_width;
            if fit_width {
                self.viewport.last_view_width = ui.get_view_width();
            }
            self.viewport.apply_zoom(ui, new_zoom, cx, cy);
            self.trace
                .event("zoom_input", serde_json::json!({"zoom":self.viewport.zoom}));
            if self.viewport.zoom != old_zoom {
                let view = self.current_view(ui);
                self.refresh_viewport(ui, view, false);
                if let Some(snapshot) = snapshot {
                    self.zoom_motion = Some(snapshot.start(
                        ui,
                        &self.viewport.layout,
                        self.viewport.zoom / old_zoom,
                    ));
                    self.trace
                        .event("zoom_motion_started", serde_json::json!({}));
                }
            }
        } else {
            if matches!(action, "next" | "previous" | "first" | "last") {
                ui.set_note_placement(false);
                ui.set_note_anchor_visible(false);
            }
            self.viewport.handle_navigation_action(ui, action, current);
        }
    }

    fn prepare_zoom(&mut self, next_zoom: f32) {
        self.viewport.auto_fit = false;
        self.viewport.fit_width = false;
        if viewer_core::clamp_zoom(next_zoom) != self.viewport.zoom {
            if self.render.previews.is_empty() {
                self.render.previews.clone_from(&self.render.images);
            }
            self.benchmark.reset_zoom_timer();
        }
    }

    fn finish_zoom_motion(&mut self, ui: &AppWindow) {
        if self.zoom_motion.take().is_some() {
            ui.set_zoom_preview_active(false);
            ui.set_zoom_preview_pages(ModelRc::default());
            ui.set_zoom_preview_tiles(ModelRc::default());
        }
    }

    fn go_to_hit(&mut self, ui: &AppWindow, page: usize, top: f32) {
        self.navigate(ui, page);
        // Keep the active match below the floating find bar.
        let clearance = if ui.get_search_visible() { 88.0 } else { 60.0 };
        ui.set_scroll_y(
            -(self.viewport.layout.pages[page].y + top * self.viewport.zoom * 96.0 / 72.0
                - clearance)
                .clamp(
                    0.0,
                    (self.viewport.layout.height - ui.get_view_height()).max(0.0),
                ),
        );
        self.tools
            .overlays(ui, &self.viewport.layout, self.viewport.zoom);
    }

    pub fn tick(&mut self, ui: &AppWindow) {
        self.finish_searchable_copy(ui);
        self.form_search_tick(ui);
        self.form_blur(ui);
        if ui.get_ready() && !self.viewport.layout.pages.is_empty() {
            let page = *self
                .viewport
                .layout
                .visible_pages(self.current_view(ui))
                .start();
            if self.viewport.current_page != page {
                self.viewport.current_page = page;
                ui.set_current_page_number((page + 1) as i32);
                ui.set_page_entry((page + 1).to_string().into());
            }
        }
        let mut changed = false;
        for _ in 0..64 {
            let Ok(event) = self.engine.events.try_recv() else {
                break;
            };
            let reader_changed = self.tools.event(ui, self.document.document, &event);
            if reader_changed && matches!(&event, Event::SearchPage { .. }) {
                self.map_stamp = None;
            }
            changed |= reader_changed;
            self.navigation
                .event(ui, self.document.document, self.editor.revision, &event);
            let edit_changed = self.edit_event(ui, &event);
            if edit_changed && matches!(&event, Event::Annotations { .. } | Event::Changed { .. }) {
                self.map_stamp = None;
            }
            changed |= edit_changed;
            changed |= self.form_event(ui, &event);
            if matches!(&event, Event::Changed { document, .. } if *document == self.document.document)
            {
                self.navigation.reset(ui);
                self.engine
                    .outlines(self.document.document, self.editor.revision);
                self.viewport.reading_page = self
                    .viewport
                    .reading_page
                    .min(self.viewport.sizes.len().saturating_sub(1));
                self.viewport.pointer = None;
            }
            match event {
                Event::Opened {
                    document,
                    info,
                    elapsed,
                } if document == self.document.document => {
                    self.navigation.reset(ui);
                    self.engine
                        .outlines(self.document.document, self.editor.revision);
                    self.viewport.sizes = vec![info.first_page; info.pages];
                    ui.set_page_count(info.pages as i32);
                    ui.set_page_numbers(ModelRc::new(VecModel::from(
                        (1..=info.pages as i32).collect::<Vec<i32>>(),
                    )));
                    ui.set_loading(false);
                    ui.set_ready(true);
                    if let Some(path) = &self.document.path {
                        crate::settings::remember(ui, path);
                    }
                    ui.set_can_copy(info.can_copy);
                    ui.set_can_form(info.can_form);
                    ui.set_has_form(info.has_form);
                    ui.set_document_signed(info.signed);
                    ui.set_can_edit_forms(info.can_edit);
                    ui.set_can_annotate(info.can_annotate);
                    ui.set_can_assemble(info.can_assemble);
                    ui.set_password_required(false);
                    self.viewport.dirty = true;
                    self.trace.event("document_parsed", serde_json::json!({"pages":info.pages,"engine_ms":elapsed.as_secs_f64()*1000.0}));
                }
                Event::Geometry { document, pages } if document == self.document.document => {
                    for (index, size) in pages {
                        if self
                            .viewport
                            .sizes
                            .get(index)
                            .is_some_and(|old| *old != size)
                        {
                            self.viewport.sizes[index] = size;
                            self.viewport.dirty = true;
                        }
                    }
                }
                Event::DisplayListReady {
                    document,
                    page,
                    elapsed,
                } if document == self.document.document => {
                    self.trace.event(
                        "display_list_ready",
                        serde_json::json!({"page":page,"duration_ms":elapsed.as_secs_f64()*1000.0}),
                    );
                }
                Event::Tile {
                    key,
                    generation,
                    pixels,
                    elapsed,
                } => {
                    if self.render.insert_tile(
                        key,
                        pixels,
                        generation,
                        self.document.document,
                        self.viewport.generation,
                    ) {
                        self.trace.event("tile_available_to_ui", serde_json::json!({"page":key.page,"render_ms":elapsed.as_secs_f64()*1000.0,"generation":generation}));
                        changed = true;
                    } else {
                        self.trace
                            .event("stale_tile_discarded", serde_json::json!({}));
                    }
                }
                Event::Error { document, error } if document == self.document.document => {
                    self.render.handle_error(&error);
                    changed |= matches!(error, EngineError::Render(_));
                    ui.set_loading(false);
                    if !matches!(error, EngineError::Render(_)) {
                        ui.set_ready(false);
                        ui.set_can_annotate(false);
                    }
                    ui.set_status(
                        if matches!(
                            error,
                            EngineError::PasswordRequired | EngineError::PasswordRejected
                        ) {
                            "Password required"
                        } else {
                            "Unable to display PDF"
                        }
                        .into(),
                    );
                    ui.set_detail(error.to_string().into());
                    ui.set_password_required(matches!(
                        error,
                        EngineError::PasswordRequired | EngineError::PasswordRejected
                    ));
                    self.trace
                        .event("error", serde_json::json!({"message":error.to_string()}));
                    if self.benchmark.enabled {
                        let _ = slint::quit_event_loop();
                    }
                }
                _ => {}
            }
        }
        self.retry_deferred(ui);
        self.update_map(ui);
        if self.viewport.sizes.is_empty() {
            if let Some(event_data) = self.benchmark.benchmark_empty_window(
                self.document.document,
                self.document.open_started.elapsed(),
            ) {
                self.trace.event("benchmark_complete", event_data);
                let _ = slint::quit_event_loop();
            }
            return;
        }
        self.tools.thumbnails(
            ui,
            &self.engine,
            self.document.document,
            self.viewport.sizes.len(),
        );
        if !self.render.previews.is_empty()
            && self.benchmark.zoom_started.elapsed() > Duration::from_millis(750)
        {
            self.render.previews.clear();
            changed = true;
        }
        if let Some((page, x, y)) = self.viewport.pointer
            && let Some(rect) = self.viewport.layout.pages.get(page)
        {
            let local_y = rect.y + y + ui.get_scroll_y();
            let delta = if local_y < 32. {
                -18.
            } else if local_y > ui.get_view_height() - 32. {
                18.
            } else {
                0.
            };
            if delta != 0. {
                let old = -ui.get_scroll_y();
                let next = (old + delta).clamp(
                    0.,
                    (self.viewport.layout.height - ui.get_view_height()).max(0.),
                );
                ui.set_scroll_y(-next);
                if next != old {
                    self.select_text(ui, page, x, y + next - old, 1);
                }
            }
        }
        let view_width = ui.get_view_width();
        if self.viewport.auto_fit
            && !self.viewport.sizes.is_empty()
            && ui.get_ready()
            && view_width > 100.0
        {
            self.viewport.auto_fit = false;
            self.viewport.fit_width = true;
            self.viewport.last_view_width = view_width;
            if let Some(zoom) = self.viewport.compute_zoom(ui, "fit-width")
                && zoom < self.viewport.zoom
            {
                self.viewport
                    .apply_zoom(ui, zoom, view_width / 2.0, ui.get_view_height() / 2.0);
            }
        } else if self.viewport.fit_width
            && !self.viewport.sizes.is_empty()
            && ui.get_ready()
            && view_width > 100.0
            && (view_width - self.viewport.last_view_width).abs() > 0.5
        {
            self.viewport.last_view_width = view_width;
            if let Some(zoom) = self.viewport.compute_zoom(ui, "fit-width")
                && (zoom - self.viewport.zoom).abs() > 0.001
            {
                self.viewport
                    .apply_zoom(ui, zoom, view_width / 2.0, ui.get_view_height() / 2.0);
                ui.set_fit_page(false);
            }
        }
        let view = self.current_view(ui);
        self.refresh_viewport(ui, view, changed);
        if self
            .zoom_motion
            .as_ref()
            .is_some_and(|motion| !motion.update(ui))
        {
            self.finish_zoom_motion(ui);
        }
        if self.benchmark.enabled && self.render.first_tile {
            let elapsed = self.render.first_pixels_at.elapsed();
            let (action, event_data) = self.benchmark.tick(
                true,
                elapsed,
                self.document.open_started.elapsed(),
                self.render.cache_bytes(),
                self.render.cache.hits,
                self.render.cache.misses,
            );
            match action {
                BenchmarkAction::Next => self.action(ui, "next"),
                BenchmarkAction::ZoomIn => self.action(ui, "zoom-in"),
                BenchmarkAction::Previous => self.action(ui, "previous"),
                BenchmarkAction::Quit => {
                    if let Some(data) = event_data.clone() {
                        self.trace.event("benchmark_complete", data);
                    }
                    let _ = slint::quit_event_loop();
                }
                BenchmarkAction::None => {}
            }
            if let Some(data) = event_data {
                self.trace.event("benchmark_progress", data);
            }
        }
    }

    fn current_view(&self, ui: &AppWindow) -> Viewport {
        Viewport {
            width: (ui.get_view_width() - 14.0).max(1.0),
            height: ui.get_view_height().max(1.0),
            scroll_x: (-ui.get_scroll_x()).max(0.0),
            scroll_y: (-ui.get_scroll_y()).max(0.0),
            zoom: self.viewport.zoom,
            dpi: ui.window().scale_factor(),
        }
    }

    fn refresh_viewport(&mut self, ui: &AppWindow, view: Viewport, changed: bool) {
        let refresh_needed = self.viewport.refresh_layout(ui, &view);
        self.refresh_note_anchor(ui);
        if refresh_needed || changed {
            self.trace.event("viewport_changed", serde_json::json!({"generation":self.viewport.generation,"scroll_y":view.scroll_y,"zoom":self.viewport.zoom}));
            self.refresh(ui, view);
        }
    }

    fn refresh(&mut self, ui: &AppWindow, view: Viewport) {
        let visible = self.viewport.layout.visible_pages(view);
        let first = *visible.start();
        let last = *visible.end();
        let page_count = self.viewport.sizes.len() as f32;
        let position = |index: usize, y: f32| {
            let page = self.viewport.layout.pages[index];
            (index as f32 + ((y - page.y) / page.height.max(1.)).clamp(0., 1.)) / page_count
        };
        let start = position(first, view.scroll_y);
        let end = position(last, view.scroll_y + view.height);
        ui.set_map_start(start);
        ui.set_map_span((end - start).clamp(0., 1.));
        let resident: Vec<usize> =
            (first.saturating_sub(2)..=(last + 2).min(self.viewport.sizes.len() - 1)).collect();
        let active: Vec<_> = resident
            .iter()
            .copied()
            .filter(|&p| self.viewport.layout.pages[p].width > 0.)
            .collect();
        self.edit_refresh(ui, &active);
        self.form_refresh(ui, &active);
        self.tools.refresh(
            ui,
            &self.engine,
            self.document.document,
            &self.viewport.layout,
            self.viewport.zoom,
            &active,
        );
        self.navigation.refresh(
            &self.engine,
            self.document.document,
            self.editor.revision,
            &resident,
        );

        // Delegate tile/image/preview rendering to RenderManager
        let had_pixels = self.render.first_tile;
        let (missing, _) = self.render.refresh_ui(
            ui,
            &self.engine,
            self.document.document,
            self.viewport.generation,
            &self.viewport.layout,
            self.viewport.zoom,
        );
        if !had_pixels && self.render.first_tile {
            self.trace.event("first_page_pixels_published", serde_json::json!({
                "open_to_pixels_ms": self.document.open_started.elapsed().as_secs_f64() * 1000.0,
                "page": first + 1
            }));
        }
        // `missing` is already consumed by render.refresh_ui's engine.view call
        let _ = missing;

        if self.viewport.current_page != first {
            ui.set_page_entry((first + 1).to_string().into());
            ui.set_current_page_number((first + 1) as i32);
            self.viewport.current_page = first;
            ui.set_current_page_number((first + 1) as i32);
        }
        if let Some(error) = &self.render.render_error {
            ui.set_status(error.as_str().into());
        }
    }
}

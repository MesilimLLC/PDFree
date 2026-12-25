use crate::{AppWindow, OverlaySurface, ThumbnailSurface};
use pdf_engine::{Engine, Event};
use slint::{ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};
use std::{collections::HashMap, sync::Arc};
use viewer_core::{Layout, PageText, SearchHit, TextRect, TextSelection};

#[derive(Default)]
pub struct ReaderTools {
    text: HashMap<usize, Arc<PageText>>,
    reading: Option<(u64, usize)>,
    resident: Vec<usize>,
    selection: TextSelection,
    drag: Option<(usize, (f32, f32))>,
    selection_page: usize,
    selections: std::collections::BTreeMap<usize, TextSelection>,
    endpoint: Option<(usize, (f32, f32))>,
    hits: Vec<SearchHit>,
    active_hit: Option<usize>,
    // Progress text after the match count, such as " · 3/20 pages · searching".
    search_progress: String,
    search_id: u64,
    thumbs: HashMap<usize, slint::Image>,
    thumb_pages: Vec<usize>,
}

impl ReaderTools {
    pub fn show_page_text(&mut self, ui: &AppWindow, engine: &Engine, document: u64, page: usize) {
        self.reading = Some((document, page));
        ui.set_page_text_number(page as i32 + 1);
        ui.set_page_text_visible(true);
        ui.set_page_text_body("".into());
        if !ui.get_can_copy() {
            ui.set_page_text_status("This PDF does not permit text extraction.".into());
        } else if let Some(text) = self.text.get(&page) {
            Self::publish_page_text(ui, text);
        } else {
            ui.set_page_text_status("Loading page text…".into());
            engine.reading_text(document, page);
        }
    }

    pub fn close_page_text(&mut self, ui: &AppWindow) {
        self.reading = None;
        ui.set_page_text_visible(false);
        ui.set_page_text_body("".into());
        ui.set_page_text_status("".into());
    }

    fn publish_page_text(ui: &AppWindow, text: &PageText) {
        let mut body = String::new();
        let mut line = None;
        for glyph in &text.glyphs {
            if line.is_some_and(|line| line != glyph.line) {
                body.push('\n');
            }
            line = Some(glyph.line);
            body.push(glyph.ch);
        }
        let status = if body.trim().is_empty() {
            "No readable text on this page. It may be an image."
        } else if text.truncated {
            "Text is truncated to the first 100,000 characters."
        } else {
            ""
        };
        ui.set_page_text_status(status.into());
        ui.set_page_text_body(body.into());
    }

    pub fn selected_highlight(
        &self,
        rgb: [f32; 3],
        opacity: f32,
    ) -> Option<viewer_core::Annotation> {
        (self.selections.len() <= 1 && !self.selection.rects.is_empty()).then(|| {
            viewer_core::Annotation::Highlight {
                page: self.selection_page,
                rects: self.selection.rects.clone(),
                rgb,
                opacity,
            }
        })
    }
    pub fn clear_selection(&mut self, ui: &AppWindow) {
        if matches!(
            ui.get_file_message().as_str(),
            "Preparing selected text…" | "Select up to 16 pages at a time."
        ) {
            ui.set_file_message("".into());
        }
        self.selection = TextSelection::default();
        self.selections.clear();
        self.endpoint = None;
        self.drag = None;
        ui.set_selection_text("".into());
        ui.set_selection_single_page(false);
        ui.set_highlight_bar_visible(false);
    }
    #[cfg(test)]
    pub fn test_text(&self, page: usize) -> Option<Arc<PageText>> {
        self.text.get(&page).cloned()
    }
    pub fn reset(&mut self, ui: &AppWindow) {
        let next = self.search_id.wrapping_add(1);
        *self = Self::default();
        self.close_page_text(ui);
        self.search_id = next;
        ui.set_selection_text("".into());
        ui.set_selection_single_page(false);
        ui.set_highlight_bar_visible(false);
        ui.set_search_query("".into());
        ui.set_search_status("".into());
        ui.set_can_copy(false);
        ui.set_password_required(false);
        ui.set_password("".into());
        ui.set_thumbnail_scroll(0.0);
        ui.set_thumbnails(ModelRc::default());
        ui.set_overlays(ModelRc::default());
    }

    pub fn query(&mut self, ui: &AppWindow, engine: &Engine, document: u64, query: String) {
        self.search_id = self.search_id.wrapping_add(1);
        self.hits.clear();
        self.active_hit = None;
        self.search_progress.clear();
        if query.len() > 512 || query.contains('\0') {
            // Cancel the previous native query before reporting the input limit.
            engine.search(document, self.search_id, String::new());
            self.search_id = self.search_id.wrapping_add(1);
            ui.set_search_status(
                "Search accepts at most 512 UTF-8 bytes and no null characters.".into(),
            );
        } else {
            ui.set_search_status(if query.is_empty() { "" } else { "Searching…" }.into());
            engine.search(document, self.search_id, query);
        }
    }

    pub fn search_id(&self) -> u64 {
        self.search_id
    }

    /// Match count with the active position, such as "3 / 12 matches · 20/20 pages".
    pub fn search_status(&self) -> String {
        let count = self.hits.len();
        match self.active_hit {
            Some(index) if index < count => {
                format!("{} / {count} matches{}", index + 1, self.search_progress)
            }
            _ => format!("{count} matches{}", self.search_progress),
        }
    }

    /// Shows the current match position and search progress in the find bar.
    pub fn refresh_search_status(&self, ui: &AppWindow) {
        ui.set_search_status(self.search_status().into());
    }

    pub fn hits(&self) -> &[SearchHit] {
        &self.hits
    }

    pub fn select_hit(&mut self, index: usize) -> Option<(usize, f32)> {
        let hit = self.hits.get(index)?;
        self.active_hit = Some(index);
        Some((hit.page, hit.rects.first().map_or(0., |r| r.top)))
    }

    pub fn next_hit(&mut self, previous: bool) -> Option<(usize, f32)> {
        if self.hits.is_empty() {
            return None;
        }
        let count = self.hits.len();
        let index = match (self.active_hit, previous) {
            (Some(index), true) => (index + count - 1) % count,
            (Some(index), false) => (index + 1) % count,
            (None, true) => count - 1,
            (None, false) => 0,
        };
        self.active_hit = Some(index);
        let hit = &self.hits[index];
        Some((hit.page, hit.rects.first().map_or(0.0, |r| r.top)))
    }

    pub fn select(&mut self, ui: &AppWindow, page: usize, x: f32, y: f32, phase: i32, zoom: f32) {
        if !ui.get_can_copy() {
            return;
        }
        let point = (x / (zoom * 96.0 / 72.0), y / (zoom * 96.0 / 72.0));
        if phase == 0 {
            self.drag = Some((page, point));
            self.selection_page = page;
            self.selections.clear();
        }
        if self.drag.is_some() {
            self.endpoint = Some((page, point));
            self.reselect(ui);
        }
    }

    fn selection_pages(&self) -> Vec<usize> {
        match (self.drag, self.endpoint) {
            (Some((a, _)), Some((b, _))) if a.abs_diff(b) < 16 => (a.min(b)..=a.max(b)).collect(),
            _ => Vec::new(),
        }
    }

    fn reselect(&mut self, ui: &AppWindow) {
        let (Some((a, start)), Some((b, end))) = (self.drag, self.endpoint) else {
            return;
        };
        self.selections.clear();
        self.selection = TextSelection::default();
        ui.set_selection_text("".into());
        ui.set_selection_single_page(false);
        if a.abs_diff(b) >= 16 {
            ui.set_file_message("Select up to 16 pages at a time.".into());
            return;
        }
        if (a.min(b)..=a.max(b)).any(|p| !self.text.contains_key(&p)) {
            ui.set_file_message("Preparing selected text…".into());
            return;
        }
        let ((first, from), (last, to)) = if a <= b {
            ((a, start), (b, end))
        } else {
            ((b, end), (a, start))
        };
        let mut copied = Vec::new();
        for page in first..=last {
            let text = &self.text[&page];
            let selected = if first == last {
                text.select(from, to)
            } else {
                let lo = if page == first {
                    text.nearest_index(from).unwrap_or(0)
                } else {
                    0
                };
                let hi = if page == last {
                    text.nearest_index(to).map_or(0, |i| i + 1)
                } else {
                    text.glyphs.len()
                };
                text.select_indices(lo, hi)
            };
            if !selected.text.is_empty() {
                copied.push(selected.text.clone());
            }
            self.selections.insert(page, selected);
        }
        if first == last {
            self.selection = self.selections[&first].clone();
            self.selection_page = first;
        }
        ui.set_selection_text(copied.join("\n\n").into());
        if matches!(
            ui.get_file_message().as_str(),
            "Preparing selected text…" | "Select up to 16 pages at a time."
        ) {
            ui.set_file_message("".into());
        }
        ui.set_selection_single_page(first == last);
    }

    pub fn event(&mut self, ui: &AppWindow, document: u64, event: &Event) -> bool {
        match event {
            Event::Text {
                document: id,
                page,
                text,
                ..
            } if *id == document => {
                if self.reading == Some((*id, *page)) && ui.get_can_copy() {
                    Self::publish_page_text(ui, text);
                }
                if self.resident.contains(page) && ui.get_can_copy() {
                    self.text.insert(*page, text.clone());
                    self.reselect(ui);
                    if text.truncated {
                        ui.set_search_status(
                            "Selectable text on this page is limited to 100,000 characters.".into(),
                        );
                    }
                }
                true
            }
            Event::SearchPage {
                document: id,
                search,
                hits,
                scanned,
                total,
                done,
                truncated,
                errors,
                ..
            } if *id == document && *search == self.search_id => {
                self.hits.extend(
                    hits.iter()
                        .take(10_000usize.saturating_sub(self.hits.len()))
                        .cloned(),
                );
                self.search_progress = format!(
                    " · {scanned}/{total} pages{}{}{}",
                    if *done { "" } else { " · searching" },
                    if *truncated {
                        " · result limit reached"
                    } else {
                        ""
                    },
                    if *errors > 0 {
                        " · some pages could not be searched"
                    } else {
                        ""
                    }
                );
                self.refresh_search_status(ui);
                true
            }
            Event::Thumbnail { key, pixels, .. } if key.document == document => {
                if self.thumb_pages.contains(&key.page) {
                    let buffer = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
                        &pixels.rgba,
                        pixels.width,
                        pixels.height,
                    );
                    self.thumbs
                        .insert(key.page, slint::Image::from_rgba8(buffer));
                    self.publish_thumbnails(ui);
                }
                false
            }
            Event::ReaderError {
                document: id,
                operation,
                page,
                message,
            } if *id == document => {
                if *operation == "text"
                    && page.is_some_and(|page| self.reading == Some((*id, page)))
                {
                    ui.set_page_text_body("".into());
                    ui.set_page_text_status(
                        "Could not read text on this page. Try another page.".into(),
                    );
                }
                ui.set_search_status(message.as_str().into());
                false
            }
            _ => false,
        }
    }

    pub fn refresh(
        &mut self,
        ui: &AppWindow,
        engine: &Engine,
        document: u64,
        layout: &Layout,
        zoom: f32,
        resident: &[usize],
    ) {
        let mut wanted = if ui.get_can_copy() {
            self.selection_pages()
        } else {
            Vec::new()
        };
        for page in resident.iter().copied() {
            if wanted.len() == 16 {
                break;
            }
            if !wanted.contains(&page) && ui.get_can_copy() {
                wanted.push(page);
            }
        }
        wanted.sort_unstable();
        if self.resident != wanted {
            self.resident = wanted;
            self.text.retain(|page, _| self.resident.contains(page));
            engine.text_pages(document, self.resident.clone());
        }
        self.overlays(ui, layout, zoom);
    }

    pub fn overlays(&self, ui: &AppWindow, layout: &Layout, zoom: f32) {
        let scale = zoom * 96.0 / 72.0;
        let mut rectangles = Vec::new();
        let mut append = |page: usize, rect: &TextRect, selected: bool| {
            let Some(surface) = layout.pages.get(page) else {
                return;
            };
            if surface.width <= 0. || surface.height <= 0. {
                return;
            }
            if self.resident.contains(&page)
                || (ui.get_search_visible()
                    && surface.y + surface.height >= -ui.get_scroll_y()
                    && surface.y <= -ui.get_scroll_y() + ui.get_view_height())
            {
                rectangles.push(OverlaySurface {
                    x: surface.x + rect.left * scale,
                    y: surface.y + rect.top * scale,
                    w: (rect.right - rect.left).max(0.0) * scale,
                    h: (rect.bottom - rect.top).max(0.0) * scale,
                    selected,
                });
            }
        };
        if ui.get_search_visible() {
            for (index, hit) in self.hits.iter().enumerate() {
                for rect in &hit.rects {
                    append(hit.page, rect, self.active_hit == Some(index));
                }
            }
        }
        let mut last_selection = None;
        for (page, selection) in &self.selections {
            for rect in &selection.rects {
                append(*page, rect, true);
                if let Some(surface) = layout.pages.get(*page)
                    && surface.width > 0.
                    && surface.height > 0.
                {
                    last_selection = Some(OverlaySurface {
                        x: surface.x + rect.left * scale,
                        y: surface.y + rect.top * scale,
                        w: (rect.right - rect.left).max(0.0) * scale,
                        h: (rect.bottom - rect.top).max(0.0) * scale,
                        selected: true,
                    });
                }
            }
        }
        ui.set_overlays(ModelRc::new(VecModel::from(rectangles)));
        Self::place_highlight_bar(ui, last_selection);
    }

    fn place_highlight_bar(ui: &AppWindow, last: Option<OverlaySurface>) {
        const BAR_W: f32 = 134.;
        const BAR_H: f32 = 38.;
        let Some(last) = last.filter(|_| {
            ui.get_selection_single_page()
                && !ui.get_selection_text().is_empty()
                && ui.get_can_annotate()
        }) else {
            ui.set_highlight_bar_visible(false);
            return;
        };
        // Overlay coordinates are document pixels. The viewport clips that
        // surface, so keep the bar inside the visible region rather than the
        // full document.
        let vis_left = (-ui.get_scroll_x()).max(0.);
        let vis_top = (-ui.get_scroll_y()).max(0.);
        let vis_right = (vis_left + ui.get_view_width().max(1.)).min(ui.get_document_width());
        let vis_bottom = (vis_top + ui.get_view_height().max(1.)).min(ui.get_document_height());
        let mut x = last.x + last.w + 8.;
        if x + BAR_W > vis_right {
            x = last.x - BAR_W - 8.;
        }
        let min_x = vis_left;
        let max_x = (vis_right - BAR_W).max(min_x);
        x = x.clamp(min_x, max_x);
        let min_y = vis_top;
        let max_y = (vis_bottom - BAR_H).max(min_y);
        let y = (last.y + (last.h - BAR_H) / 2.).clamp(min_y, max_y);
        ui.set_highlight_bar_x(x);
        ui.set_highlight_bar_y(y);
        ui.set_highlight_bar_visible(true);
    }

    pub fn thumbnails(&mut self, ui: &AppWindow, engine: &Engine, document: u64, count: usize) {
        let pages = if ui.get_sidebar_visible() && count > 0 {
            let first = ((-ui.get_thumbnail_scroll()).max(0.0) / 196.0) as usize;
            let last = ((-ui.get_thumbnail_scroll() + ui.get_thumbnail_height()).max(0.0) / 196.0)
                as usize;
            (first.saturating_sub(2)..=(last + 2).min(count - 1))
                .take(32)
                .collect()
        } else {
            Vec::new()
        };
        if self.thumb_pages != pages {
            self.thumb_pages = pages;
            self.thumbs
                .retain(|page, _| self.thumb_pages.contains(page));
            engine.thumbnails(document, self.thumb_pages.clone());
            self.publish_thumbnails(ui);
        }
    }

    fn publish_thumbnails(&self, ui: &AppWindow) {
        ui.set_thumbnails(ModelRc::new(VecModel::from(
            self.thumb_pages
                .iter()
                .map(|page| ThumbnailSurface {
                    number: *page as i32 + 1,
                    pixels: self.thumbs.get(page).cloned().unwrap_or_default(),
                })
                .collect::<Vec<_>>(),
        )));
    }
}

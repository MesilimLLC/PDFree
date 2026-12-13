//! ViewportManager: zoom, layout, page geometry, scroll, and pointer state.

use crate::AppWindow;
use viewer_core::{Layout, PageSize, ReadingMode, Viewport, clamp_zoom};

pub struct ViewportManager {
    pub zoom: f32,
    pub layout: Layout,
    pub sizes: Vec<PageSize>,
    pub current_page: usize,
    pub reading_page: usize,
    pub mode: ReadingMode,
    pub pointer: Option<(usize, f32, f32)>,
    pub previous_view: Option<[f32; 6]>,
    pub generation: u64,
    pub dirty: bool,
    layout_key: Option<[f32; 4]>,
    layout_mode: ReadingMode,
    layout_page: usize,
    pub auto_fit: bool,
    pub fit_width: bool,
    pub last_view_width: f32,
}

impl ViewportManager {
    pub fn new() -> Self {
        Self {
            zoom: 1.0,
            layout: Layout::new(&[], 1.0, 1.0),
            sizes: Vec::new(),
            current_page: usize::MAX,
            reading_page: 0,
            mode: ReadingMode::Continuous,
            pointer: None,
            previous_view: None,
            generation: 0,
            dirty: true,
            layout_key: None,
            layout_mode: ReadingMode::Continuous,
            layout_page: 0,
            auto_fit: false,
            fit_width: false,
            last_view_width: 0.0,
        }
    }

    /// Reset viewport state for a new document open.
    pub fn reset_for_open(&mut self) {
        self.sizes.clear();
        self.zoom = 1.0;
        self.reading_page = 0;
        self.pointer = None;
        self.previous_view = None;
        self.current_page = usize::MAX;
        self.layout = Layout::new(&[], 1.0, 1.0);
        self.dirty = true;
        self.layout_key = None;
        self.layout_mode = ReadingMode::Continuous;
        self.layout_page = 0;
        self.auto_fit = true;
        self.fit_width = false;
        self.last_view_width = 0.0;
    }

    pub fn reader_position(&self, x: f32, y: f32, nearest: bool) -> Option<(usize, f32, f32)> {
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        let page = if nearest {
            self.layout.nearest_page(x, y)?
        } else {
            self.layout.page_containing(x, y)?
        };
        let rect = self.layout.pages[page];
        Some((page, x - rect.x, y - rect.y))
    }

    pub fn navigate(&mut self, ui: &AppWindow, page: usize) {
        self.pointer = None;
        if self.sizes.is_empty() {
            return;
        }
        let page = page.min(self.sizes.len() - 1);
        self.reading_page = page;
        if self.mode != ReadingMode::Continuous {
            self.layout = Layout::with_mode(
                &self.sizes,
                self.zoom,
                (ui.get_view_width() - 14.).max(1.),
                self.mode,
                page,
            );
            ui.set_document_height(self.layout.height);
            ui.set_document_width(self.layout.width);
            self.dirty = true;
        }
        ui.set_page_entry((page + 1).to_string().into());
        ui.set_current_page_number((page + 1) as i32);
        ui.set_scroll_y(
            -self.layout.pages[page]
                .y
                .min((self.layout.height - ui.get_view_height()).max(0.0)),
        );
    }

    /// Handle view-mode actions (continuous/single/facing). Returns true if handled.
    pub fn handle_view_mode(&mut self, ui: &AppWindow, action: &str) -> bool {
        self.reading_page = self.current_page.min(self.sizes.len().saturating_sub(1));
        self.mode = match action {
            "view-single" => ReadingMode::Single,
            "view-facing" => ReadingMode::Facing,
            _ => ReadingMode::Continuous,
        };
        ui.set_reading_mode(match self.mode {
            ReadingMode::Continuous => 0,
            ReadingMode::Single => 1,
            ReadingMode::Facing => 2,
        });
        self.pointer = None;
        self.navigate(ui, self.reading_page);
        self.dirty = true;
        true
    }

    /// Compute a new zoom value from a zoom action. Returns None if not a zoom action.
    pub fn compute_zoom(&self, ui: &AppWindow, action: &str) -> Option<f32> {
        if self.sizes.is_empty() {
            return None;
        }
        let current = self.layout.page_at(-ui.get_scroll_y() + 30.0);
        let size = self.sizes[current];
        let pair = if self.mode == ReadingMode::Facing {
            self.sizes.get(current + 1).copied()
        } else {
            None
        };
        let fit_width = size.width + pair.map_or(0., |s| s.width);
        let fit_height = size.height.max(pair.map_or(0., |s| s.height));
        let fit_space = if pair.is_some() { 78. } else { 62. };
        match action {
            "zoom-in" => Some(self.zoom * 1.25),
            "zoom-out" => Some(self.zoom / 1.25),
            "fit-width" => Some((ui.get_view_width() - fit_space) / (fit_width * 96.0 / 72.0)),
            "fit-page" => Some(
                ((ui.get_view_width() - fit_space) / (fit_width * 96.0 / 72.0))
                    .min((ui.get_view_height() - 48.0) / (fit_height * 96.0 / 72.0)),
            ),
            _ => None,
        }
    }

    /// Apply a new zoom value, rebuilding layout and adjusting scroll.
    pub fn apply_zoom(&mut self, ui: &AppWindow, new_zoom: f32, x: f32, y: f32) {
        let old_zoom = self.zoom;
        let anchor = self.reader_position(x - ui.get_scroll_x(), y - ui.get_scroll_y(), true);
        self.zoom = clamp_zoom(new_zoom);
        if self.zoom == old_zoom {
            return;
        }
        self.layout = Layout::with_mode(
            &self.sizes,
            self.zoom,
            (ui.get_view_width() - 14.).max(1.),
            self.mode,
            self.reading_page,
        );
        ui.set_document_height(self.layout.height);
        ui.set_document_width(self.layout.width);
        if let Some((page, px, py)) = anchor {
            let target = self.layout.pages[page];
            let ratio = self.zoom / old_zoom;
            ui.set_scroll_x(
                -(target.x + px * ratio - x)
                    .clamp(0., (self.layout.width - ui.get_view_width()).max(0.)),
            );
            ui.set_scroll_y(
                -(target.y + py * ratio - y)
                    .clamp(0., (self.layout.height - ui.get_view_height()).max(0.)),
            );
        }
        self.dirty = true;
    }

    /// Handle navigation actions (next/previous/first/last/down/up).
    pub fn handle_navigation_action(&mut self, ui: &AppWindow, action: &str, current: usize) {
        match action {
            "next" => self.navigate(
                ui,
                current
                    + if self.mode == ReadingMode::Facing {
                        2
                    } else {
                        1
                    },
            ),
            "previous" => self.navigate(
                ui,
                current.saturating_sub(if self.mode == ReadingMode::Facing {
                    2
                } else {
                    1
                }),
            ),
            "first" => self.navigate(ui, 0),
            "last" => self.navigate(ui, self.sizes.len() - 1),
            "down" => ui.set_scroll_y(
                (ui.get_scroll_y() - 80.0)
                    .max(-(self.layout.height - ui.get_view_height()).max(0.0)),
            ),
            "up" => ui.set_scroll_y((ui.get_scroll_y() + 80.0).min(0.0)),
            _ => {}
        }
    }

    /// Layout depends on viewport size, zoom, DPI, reading mode, and page
    /// geometry; scroll offsets only change which pages are visible.
    fn needs_layout_rebuild(&self, view: &Viewport) -> bool {
        self.dirty
            || self.layout_key != Some([view.width, view.height, view.zoom, view.dpi])
            || self.layout_mode != self.mode
            || (self.mode != ReadingMode::Continuous && self.layout_page != self.reading_page)
    }

    /// Update layout based on viewport changes. Returns whether a UI refresh is needed.
    pub fn refresh_layout(&mut self, ui: &AppWindow, view: &Viewport) -> bool {
        let signature = [
            view.width,
            view.height,
            view.scroll_x,
            view.scroll_y,
            view.zoom,
            view.dpi,
        ];
        let moved = self.previous_view != Some(signature);
        let layout_changed = self.needs_layout_rebuild(view);
        if !moved && !layout_changed {
            return false;
        }
        if layout_changed {
            let anchor = self.layout.anchor(view.scroll_y);
            let old_anchor_y = self.layout.resolve_anchor(anchor);
            let refined = self.dirty && !self.layout.pages.is_empty();
            // Layout/UI refreshes do not invalidate in-flight tiles; only zoom does.
            if self.layout_key.is_some_and(|key| key[2] != view.zoom) {
                self.generation += 1;
            }
            self.layout_key = Some([view.width, view.height, view.zoom, view.dpi]);
            self.layout_mode = self.mode;
            self.layout_page = self.reading_page;
            self.previous_view = Some(signature);
            self.layout = Layout::with_mode(
                &self.sizes,
                self.zoom,
                view.width,
                self.mode,
                self.reading_page,
            );
            ui.set_document_width(self.layout.width);
            ui.set_document_height(self.layout.height);
            // Zoom already positioned the viewport. Only re-anchor if the
            // refined geometry moved its anchor, or if the scroll must clamp.
            let new_anchor_y = self.layout.resolve_anchor(anchor);
            let max_scroll_y = (self.layout.height - view.height).max(0.0);
            if refined && (new_anchor_y != old_anchor_y || view.scroll_y > max_scroll_y) {
                let new_scroll_y = if new_anchor_y != old_anchor_y {
                    new_anchor_y.clamp(0.0, max_scroll_y)
                } else {
                    max_scroll_y
                };
                ui.set_scroll_y(-new_scroll_y);
                self.previous_view = Some([
                    view.width,
                    view.height,
                    view.scroll_x,
                    new_scroll_y,
                    view.zoom,
                    view.dpi,
                ]);
            }
            self.dirty = false;
        } else {
            // Scroll-only change: keep the layout and tile generation intact.
            self.previous_view = Some(signature);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reference_nearest(layout: &Layout, x: f32, y: f32) -> Option<usize> {
        layout
            .pages
            .iter()
            .enumerate()
            .filter(|(_, r)| r.width > 0.)
            .min_by(|(_, a), (_, b)| {
                let d = |r: &viewer_core::PageRect| {
                    (r.x - x).max(0.).max(x - r.x - r.width).powi(2)
                        + (r.y - y).max(0.).max(y - r.y - r.height).powi(2)
                };
                d(a).total_cmp(&d(b))
            })
            .map(|(page, _)| page)
    }

    #[test]
    fn viewport_new_has_defaults() {
        let v = ViewportManager::new();
        assert_eq!(v.zoom, 1.0);
        assert_eq!(v.mode, ReadingMode::Continuous);
        assert!(v.pointer.is_none());
        assert!(v.dirty);
    }

    #[test]
    fn scrolling_does_not_require_layout_rebuild() {
        let mut v = ViewportManager::new();
        v.sizes = vec![PageSize::new(612., 792.); 3];
        v.layout = Layout::new(&v.sizes, 1.0, 1180.);
        v.layout_key = Some([1180., 850., 1.0, 1.0]);
        v.layout_mode = ReadingMode::Continuous;
        v.layout_page = 0;
        v.dirty = false;
        let mut view = Viewport {
            width: 1180.,
            height: 850.,
            scroll_x: 0.,
            scroll_y: 0.,
            zoom: 1.,
            dpi: 1.,
        };
        assert!(!v.needs_layout_rebuild(&view));
        view.scroll_y = 900.;
        assert!(!v.needs_layout_rebuild(&view));
        view.zoom = 1.25;
        assert!(v.needs_layout_rebuild(&view));
        view.zoom = 1.0;
        view.width = 1200.;
        assert!(v.needs_layout_rebuild(&view));
        view.width = 1180.;
        v.reading_page = 2;
        assert!(!v.needs_layout_rebuild(&view));
        v.mode = ReadingMode::Single;
        v.layout_mode = ReadingMode::Single;
        v.layout_page = 0;
        assert!(v.needs_layout_rebuild(&view));
    }

    #[test]
    fn reader_position_matches_the_full_scan_on_large_documents() {
        let sizes = vec![PageSize::new(612., 792.); 10_000];
        let mut v = ViewportManager::new();
        v.sizes = sizes.clone();
        v.layout = Layout::new(&sizes, 1.0, 1180.);
        for page in [0usize, 1, 4_999, 9_999] {
            let rect = v.layout.pages[page];
            let x = rect.x + rect.width / 2.;
            let y = rect.y + rect.height / 2.;
            assert_eq!(
                v.reader_position(x, y, false).map(|(page, _, _)| page),
                Some(page)
            );
            assert_eq!(
                v.reader_position(x, y, true).map(|(page, _, _)| page),
                reference_nearest(&v.layout, x, y)
            );
        }
        for page in [0usize, 5_000, 9_998] {
            let a = v.layout.pages[page];
            let b = v.layout.pages[page + 1];
            let x = a.x + a.width / 2.;
            let y = (a.y + a.height + b.y) / 2.;
            assert_eq!(v.reader_position(x, y, false), None);
            assert_eq!(
                v.reader_position(x, y, true).map(|(page, _, _)| page),
                reference_nearest(&v.layout, x, y)
            );
        }
        let rect = v.layout.pages[7_000];
        for dx in [-2_000., 0., 2_000.] {
            let x = rect.x + rect.width / 2. + dx;
            let y = rect.y + rect.height / 2.;
            assert_eq!(
                v.reader_position(x, y, true).map(|(page, _, _)| page),
                reference_nearest(&v.layout, x, y)
            );
        }
    }
}

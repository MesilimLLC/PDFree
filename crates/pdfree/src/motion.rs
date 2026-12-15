//! A stepped zoom is a paint-only transition. The viewport and tile scheduler
//! always use the committed zoom; this snapshot never owns new pixel buffers.
use crate::{AppWindow, PageSurface, TileSurface};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::time::{Duration, Instant};
use viewer_core::{Layout, PageRect};

const MAX_TILES: usize = 24;
const ZOOM_DURATION: Duration = Duration::from_millis(140);

type Bounds = [f32; 4];

fn intersect_area([x, y, w, h]: Bounds, [a, b, c, d]: Bounds) -> f32 {
    ((x + w).min(a + c) - x.max(a)).max(0.) * ((y + h).min(b + d) - y.max(b)).max(0.)
}

fn view(ui: &AppWindow) -> [f32; 5] {
    [
        ui.get_scroll_x(),
        ui.get_scroll_y(),
        ui.get_view_width(),
        ui.get_view_height(),
        ui.window().scale_factor(),
    ]
}

pub(super) struct ZoomSnapshot {
    anchor: usize,
    old_origin: [f32; 2],
    pages: Vec<PageSurface>,
    tiles: Vec<TileSurface>,
}

impl ZoomSnapshot {
    pub(super) fn capture(
        ui: &AppWindow,
        layout: &Layout,
        anchor: usize,
        document_width_after: f32,
    ) -> Option<Self> {
        let [sx, sy, view_width, view_height, _] = view(ui);
        let width = (view_width - 14.).max(0.);
        // Match the preview rectangle, which reserves 14px for the horizontal
        // scrollbar only when the post-zoom document is wider than the viewport.
        let height = if document_width_after > width {
            (view_height - 14.).max(0.)
        } else {
            view_height
        };
        let clip = [0., 0., width, height];
        // The preview paints one opaque rectangle over the whole viewport and
        // applies a single scale/offset. Capturing only the anchor page would
        // hide any other visible page, and the scale cannot keep inter-page
        // gaps aligned. Only animate the preview when one page is visible.
        let visible_pages = ui
            .get_pages()
            .iter()
            .filter(|page| intersect_area([page.x + sx, page.y + sy, page.w, page.h], clip) > 0.)
            .count();
        if visible_pages > 1 {
            return None;
        }
        let PageRect {
            x,
            y,
            width: w,
            height: h,
        } = *layout.pages.get(anchor)?;
        let anchor_bounds = [x + sx, y + sy, w, h];
        let needed = intersect_area(clip, anchor_bounds);
        if needed <= 0. {
            return None;
        }
        let [left, top, w, h] = anchor_bounds;
        let viewport_anchor = [
            left.max(0.),
            top.max(0.),
            (left + w).min(width) - left.max(0.),
            (top + h).min(height) - top.max(0.),
        ];
        let mut tiles = Vec::new();
        let mut covered = 0.;
        for mut tile in ui.get_tiles().iter() {
            tile.x += sx;
            tile.y += sy;
            let bounds = [tile.x, tile.y, tile.w, tile.h];
            if intersect_area(bounds, viewport_anchor) > 0. {
                if tiles.len() == MAX_TILES {
                    return None;
                }
                // Only the visible portion of this tile contributes to the
                // coverage of the anchor page. Current tiles do not overlap.
                covered += intersect_area(bounds, viewport_anchor);
                tiles.push(tile);
            }
        }
        if covered < needed * 0.98 {
            return None;
        }
        let pages = ui
            .get_pages()
            .iter()
            .filter_map(|mut page| {
                page.x += sx;
                page.y += sy;
                (intersect_area([page.x, page.y, page.w, page.h], viewport_anchor) > 0.)
                    .then_some(page)
            })
            .collect();
        Some(Self {
            anchor,
            old_origin: [x + sx, y + sy],
            pages,
            tiles,
        })
    }

    pub(super) fn start(self, ui: &AppWindow, layout: &Layout, ratio: f32) -> ZoomMotion {
        let target = view(ui);
        let page = layout.pages[self.anchor];
        // Align old and new paper origins, including when scrolling clamps
        // against the document edges. The committed view remains authoritative.
        let offset = [
            page.x + target[0] - self.old_origin[0] * ratio,
            page.y + target[1] - self.old_origin[1] * ratio,
        ];
        ui.set_zoom_preview_scale(1.);
        ui.set_zoom_preview_x(0.);
        ui.set_zoom_preview_y(0.);
        ui.set_zoom_preview_pages(ModelRc::new(VecModel::from(self.pages)));
        ui.set_zoom_preview_tiles(ModelRc::new(VecModel::from(self.tiles)));
        ui.set_zoom_preview_active(true);
        ZoomMotion {
            started: Instant::now(),
            target,
            ratio,
            offset,
        }
    }
}

pub(super) struct ZoomMotion {
    started: Instant,
    target: [f32; 5],
    ratio: f32,
    offset: [f32; 2],
}

impl ZoomMotion {
    pub(super) fn update(&self, ui: &AppWindow) -> bool {
        let t = self.started.elapsed().as_secs_f32() / ZOOM_DURATION.as_secs_f32();
        if t >= 1.
            || !ui.get_step_motion()
            || !ui.get_zoom_preview_active()
            || self.target != view(ui)
        {
            return false;
        }
        let eased = 1. - (1. - t).powi(3);
        ui.set_zoom_preview_scale(1. + (self.ratio - 1.) * eased);
        ui.set_zoom_preview_x(self.offset[0] * eased);
        ui.set_zoom_preview_y(self.offset[1] * eased);
        true
    }
}

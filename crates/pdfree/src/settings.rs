//! Persisted UI preferences: sidebar visibility/widths and colour scheme.
//! Stored as JSON under `%LOCALAPPDATA%\PDFree\ui-settings.json` (falling back
//! to the current directory when LOCALAPPDATA is unset). Failures to read or
//! write are ignored so a read-only profile never blocks the viewer.

use crate::{AppWindow, DeckRow};
use slint::{Model, ModelRc, SharedString, VecModel};

const RECENT_LIMIT: usize = 10;
use std::path::PathBuf;

#[derive(Clone, PartialEq)]
pub struct UiSettings {
    pub sidebar_visible: bool,
    pub bookmarks_visible: bool,
    pub sidebar_width: f32,
    pub bookmarks_width: f32,
    pub form_width: f32,
    pub dark_mode: bool,
    pub recents_enabled: bool,
    pub recent_paths: Vec<String>,
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            sidebar_visible: false,
            bookmarks_visible: false,
            sidebar_width: 180.0,
            bookmarks_width: 230.0,
            form_width: 300.0,
            dark_mode: false,
            recents_enabled: false,
            recent_paths: Vec::new(),
        }
    }
}

fn settings_path() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("PDFree").join("ui-settings.json")
}

pub fn load() -> UiSettings {
    let defaults = UiSettings::default();
    let Ok(text) = std::fs::read_to_string(settings_path()) else {
        return defaults;
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return defaults;
    };
    let number = |key: &str, fallback: f32| {
        value
            .get(key)
            .and_then(serde_json::Value::as_f64)
            .map(|v| v as f32)
            .unwrap_or(fallback)
    };
    let flag = |key: &str, fallback: bool| {
        value
            .get(key)
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(fallback)
    };
    UiSettings {
        sidebar_visible: flag("sidebar_visible", defaults.sidebar_visible),
        bookmarks_visible: flag("bookmarks_visible", defaults.bookmarks_visible),
        sidebar_width: number("sidebar_width", defaults.sidebar_width).clamp(140.0, 360.0),
        bookmarks_width: number("bookmarks_width", defaults.bookmarks_width).clamp(160.0, 420.0),
        form_width: number("form_width", defaults.form_width).clamp(240.0, 480.0),
        dark_mode: flag("dark_mode", defaults.dark_mode),
        recents_enabled: flag("recents_enabled", false),
        recent_paths: if flag("recents_enabled", false) {
            value
                .get("recent_paths")
                .and_then(|v| v.as_array())
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str())
                .take(RECENT_LIMIT)
                .map(str::to_owned)
                .collect()
        } else {
            Vec::new()
        },
    }
}

pub fn save(settings: &UiSettings) {
    let path = settings_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let value = serde_json::json!({
        "sidebar_visible": settings.sidebar_visible,
        "bookmarks_visible": settings.bookmarks_visible,
        "sidebar_width": settings.sidebar_width,
        "bookmarks_width": settings.bookmarks_width,
        "form_width": settings.form_width,
        "dark_mode": settings.dark_mode,
        "recents_enabled": settings.recents_enabled,
        "recent_paths": settings.recent_paths,
    });
    let _ = std::fs::write(&path, value.to_string());
}

pub fn apply(ui: &AppWindow, settings: &UiSettings) {
    ui.set_sidebar_visible(settings.sidebar_visible);
    ui.set_bookmarks_visible(settings.bookmarks_visible);
    ui.set_sidebar_width(settings.sidebar_width);
    ui.set_bookmarks_width(settings.bookmarks_width);
    ui.set_form_width(settings.form_width);
    ui.set_dark_mode(settings.dark_mode);
    ui.set_recents_enabled(settings.recents_enabled);
    set_recents(
        ui,
        settings
            .recent_paths
            .iter()
            .map(|p| p.as_str().into())
            .collect(),
    );
}

pub fn snapshot(ui: &AppWindow) -> UiSettings {
    UiSettings {
        sidebar_visible: ui.get_sidebar_visible(),
        bookmarks_visible: ui.get_bookmarks_visible(),
        sidebar_width: ui.get_sidebar_width(),
        bookmarks_width: ui.get_bookmarks_width(),
        form_width: ui.get_form_width(),
        dark_mode: ui.get_dark_mode(),
        recents_enabled: ui.get_recents_enabled(),
        recent_paths: if ui.get_recents_enabled() {
            ui.get_recent_paths()
                .iter()
                .map(|p| p.to_string())
                .collect()
        } else {
            Vec::new()
        },
    }
}

pub fn set_recents(ui: &AppWindow, mut paths: Vec<SharedString>) {
    if !ui.get_recents_enabled() {
        paths.clear();
    }
    paths.retain(|path| {
        !path.as_str().starts_with(r"\") && std::path::Path::new(path.as_str()).is_absolute()
    });
    paths.truncate(RECENT_LIMIT);
    let rows: Vec<_> = paths
        .iter()
        .map(|p| DeckRow {
            label: std::path::Path::new(p.as_str())
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .as_ref()
                .into(),
            detail: p.clone(),
            available: true,
        })
        .collect();
    ui.set_recent_paths(ModelRc::new(VecModel::from(paths)));
    ui.set_recent_rows(ModelRc::new(VecModel::from(rows)));
}

pub fn remember(ui: &AppWindow, path: &std::path::Path) {
    if !ui.get_recents_enabled() {
        return;
    }
    let Ok(path) = std::path::absolute(path) else {
        return;
    };
    let Some(path) = path.to_str() else {
        return;
    };
    if path.starts_with(r"\") {
        return;
    }
    let paths = std::iter::once(SharedString::from(path))
        .chain(
            ui.get_recent_paths()
                .iter()
                .filter(|p| !p.as_str().eq_ignore_ascii_case(path)),
        )
        .take(RECENT_LIMIT)
        .collect();
    set_recents(ui, paths);
}

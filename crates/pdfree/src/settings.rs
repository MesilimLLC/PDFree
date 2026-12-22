//! Persisted UI preferences and platform storage paths. UI settings are stored
//! as JSON in the platform's user configuration directory; the field detection
//! cache lives in the platform's user cache directory. Failures to read or
//! write preferences are ignored so a read-only profile never blocks the viewer.

use crate::{AppWindow, DeckRow};
use slint::{Model, ModelRc, SharedString, VecModel};

const RECENT_LIMIT: usize = 10;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum MotionMode {
    #[default]
    FollowSystem,
    Interface,
    Off,
}

impl MotionMode {
    fn from_value(value: Option<&str>) -> Self {
        match value {
            Some("interface") => Self::Interface,
            Some("off") => Self::Off,
            Some("windows" | "follow-system") => Self::FollowSystem,
            _ => Self::FollowSystem,
        }
    }

    fn value(self) -> &'static str {
        match self {
            Self::FollowSystem => "follow-system",
            Self::Interface => "interface",
            Self::Off => "off",
        }
    }

    fn index(self) -> i32 {
        match self {
            Self::FollowSystem => 0,
            Self::Interface => 1,
            Self::Off => 2,
        }
    }

    fn from_index(index: i32) -> Self {
        match index {
            1 => Self::Interface,
            2 => Self::Off,
            _ => Self::FollowSystem,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct UiSettings {
    pub sidebar_visible: bool,
    pub bookmarks_visible: bool,
    pub sidebar_width: f32,
    pub bookmarks_width: f32,
    pub form_width: f32,
    pub dark_mode: bool,
    pub motion_mode: MotionMode,
    pub recents_enabled: bool,
    pub recent_paths: Vec<String>,
    pub high_contrast: bool,
    pub locale: String,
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
            motion_mode: MotionMode::FollowSystem,
            recents_enabled: false,
            recent_paths: Vec::new(),
            high_contrast: false,
            locale: "en-US".into(),
        }
    }
}

fn settings_path() -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    let base = linux_home_dir(
        std::env::var_os("XDG_CONFIG_HOME").as_deref(),
        std::env::var_os("HOME").as_deref(),
        ".config",
    )?;
    #[cfg(not(target_os = "linux"))]
    let base = local_app_base()?;
    Some(app_dir(base).join("ui-settings.json"))
}

/// Folder that holds the settings. It never falls back to the current folder,
/// which is what makes it safe for a secret.
pub(crate) fn config_dir() -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    let base = linux_home_dir(
        std::env::var_os("XDG_CONFIG_HOME").as_deref(),
        std::env::var_os("HOME").as_deref(),
        ".config",
    )?;
    #[cfg(not(target_os = "linux"))]
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())?;
    Some(app_dir(base))
}

fn app_dir(base: PathBuf) -> PathBuf {
    #[cfg(windows)]
    let name = "PDFree";
    #[cfg(not(windows))]
    let name = "pdfree";
    base.join(name)
}

#[cfg(not(target_os = "linux"))]
fn local_app_base() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
}

#[cfg(target_os = "linux")]
fn linux_home_dir(
    xdg_home: Option<&std::ffi::OsStr>,
    home: Option<&std::ffi::OsStr>,
    fallback: &str,
) -> Option<PathBuf> {
    xdg_home
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            home.map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .map(|path| path.join(fallback))
        })
}

/// Folder for cached detection page results. It is separate from settings so
/// the app can remove the whole cache without touching preferences. No page
/// pixels or full-page OCR text are stored; field names, labels, options and
/// boxes are. The engine creates the folder on the first write, and a missing
/// folder keeps detection in memory only.
fn detection_cache_dir_from(
    local_app_data: Option<PathBuf>,
    xdg_cache_home: Option<PathBuf>,
    home: Option<PathBuf>,
) -> Option<PathBuf> {
    local_app_data
        .filter(|path| path.is_absolute())
        .or_else(|| xdg_cache_home.filter(|path| path.is_absolute()))
        .or_else(|| {
            home.map(|path| path.join(".cache"))
                .filter(|path| path.is_absolute())
        })
        .map(detection_cache_path)
}

pub(crate) fn detection_cache_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    let local_app_data = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    #[cfg(not(windows))]
    let local_app_data = None;
    detection_cache_dir_from(
        local_app_data,
        std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from),
        std::env::var_os("HOME").map(PathBuf::from),
    )
}

/// Detection results written by builds that used the `PDFree` folder name on
/// every platform. Off Windows the folder is now lowercase `pdfree`, so the
/// old files would sit in `~/.cache/PDFree` forever and "clear cache" could
/// never reach them. The cache is regenerable, so drop the stale folder at
/// startup.
pub(crate) fn remove_legacy_detection_cache() {
    #[cfg(not(windows))]
    {
        let base = std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| {
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .filter(|path| path.is_absolute())
                    .map(|path| path.join(".cache"))
            });
        if let Some(dir) = base.map(|base| base.join("PDFree").join("detection-cache")) {
            // Case-insensitive filesystems resolve both spellings to the
            // active cache, so only a distinct legacy directory may go.
            if detection_cache_dir().is_some_and(|active| same_directory(&dir, &active)) {
                return;
            }
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// Whether two paths name the same directory. On Unix the device and inode
/// decide; elsewhere the canonical paths are compared.
#[cfg(not(windows))]
fn same_directory(a: &std::path::Path, b: &std::path::Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        match (std::fs::metadata(a), std::fs::metadata(b)) {
            (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
            _ => false,
        }
    }
    #[cfg(not(unix))]
    {
        match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        }
    }
}

fn detection_cache_path(base: PathBuf) -> PathBuf {
    app_dir(base).join("detection-cache")
}

pub fn load() -> UiSettings {
    let defaults = UiSettings::default();
    let Some(path) = settings_path() else {
        return defaults;
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return defaults;
    };
    decode(&text)
}

fn decode(text: &str) -> UiSettings {
    let defaults = UiSettings::default();
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
        return defaults;
    };
    decode_value(&value)
}

fn decode_value(value: &serde_json::Value) -> UiSettings {
    let defaults = UiSettings::default();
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
        motion_mode: MotionMode::from_value(value.get("motion_mode").and_then(|v| v.as_str())),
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
        high_contrast: flag("high_contrast", defaults.high_contrast),
        locale: value
            .get("locale")
            .and_then(serde_json::Value::as_str)
            .and_then(|code| {
                crate::i18n::UI_LOCALES
                    .iter()
                    .find(|candidate| candidate.code().eq_ignore_ascii_case(code.trim()))
                    .map(|candidate| candidate.code().to_string())
            })
            .unwrap_or(defaults.locale),
    }
}

pub fn save(settings: &UiSettings) {
    let Some(path) = settings_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&path, encode(settings).to_string());
}

fn encode(settings: &UiSettings) -> serde_json::Value {
    serde_json::json!({
        "sidebar_visible": settings.sidebar_visible,
        "bookmarks_visible": settings.bookmarks_visible,
        "sidebar_width": settings.sidebar_width,
        "bookmarks_width": settings.bookmarks_width,
        "form_width": settings.form_width,
        "dark_mode": settings.dark_mode,
        "motion_mode": settings.motion_mode.value(),
        "recents_enabled": settings.recents_enabled,
        "recent_paths": settings.recent_paths,
        "high_contrast": settings.high_contrast,
        "locale": settings.locale,
    })
}

pub fn apply(ui: &AppWindow, settings: &UiSettings) {
    ui.set_sidebar_visible(settings.sidebar_visible);
    ui.set_bookmarks_visible(settings.bookmarks_visible);
    ui.set_sidebar_width(settings.sidebar_width);
    ui.set_bookmarks_width(settings.bookmarks_width);
    ui.set_form_width(settings.form_width);
    ui.set_dark_mode(settings.dark_mode);
    ui.set_motion_mode(settings.motion_mode.index());
    ui.set_recents_enabled(settings.recents_enabled);
    set_recents(
        ui,
        settings
            .recent_paths
            .iter()
            .map(|p| p.as_str().into())
            .collect(),
    );
    ui.set_high_contrast(settings.high_contrast);
    let locale = viewer_core::Locale::from_code(&settings.locale);
    ui.set_form_locale(
        crate::i18n::UI_LOCALES
            .iter()
            .position(|candidate| *candidate == locale)
            .unwrap_or(0) as i32,
    );
    crate::i18n::apply_defaults(ui, locale);
}

pub fn snapshot(ui: &AppWindow) -> UiSettings {
    UiSettings {
        sidebar_visible: ui.get_sidebar_visible(),
        bookmarks_visible: ui.get_bookmarks_visible(),
        sidebar_width: ui.get_sidebar_width(),
        bookmarks_width: ui.get_bookmarks_width(),
        form_width: ui.get_form_width(),
        dark_mode: ui.get_dark_mode(),
        motion_mode: MotionMode::from_index(ui.get_motion_mode()),
        recents_enabled: ui.get_recents_enabled(),
        recent_paths: if ui.get_recents_enabled() {
            ui.get_recent_paths()
                .iter()
                .map(|p| p.to_string())
                .collect()
        } else {
            Vec::new()
        },
        high_contrast: ui.get_high_contrast(),
        locale: crate::i18n::locale_for_index(ui.get_form_locale())
            .code()
            .into(),
    }
}

pub fn set_recents(ui: &AppWindow, mut paths: Vec<SharedString>) {
    if !ui.get_recents_enabled() {
        paths.clear();
    }
    paths.retain(|path| is_local_recent(path.as_str()));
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

fn is_local_recent(path: &str) -> bool {
    #[cfg(windows)]
    {
        use std::path::{Component, Path, Prefix};
        // Normalize separators before classifying Windows UNC and device prefixes.
        let normalized = path.replace('/', "\\");
        let path = Path::new(&normalized);
        path.is_absolute()
            && matches!(path.components().next(), Some(Component::Prefix(prefix))
                if matches!(prefix.kind(), Prefix::Disk(_)))
    }
    #[cfg(not(windows))]
    {
        std::path::Path::new(path).is_absolute()
    }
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
    if !is_local_recent(path) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn motion_preferences_round_trip_and_unknown_profiles_follow_windows() {
        for motion_mode in [
            MotionMode::FollowSystem,
            MotionMode::Interface,
            MotionMode::Off,
        ] {
            let settings = UiSettings {
                motion_mode,
                ..UiSettings::default()
            };
            assert_eq!(decode_value(&encode(&settings)).motion_mode, motion_mode);
            assert_eq!(MotionMode::from_index(motion_mode.index()), motion_mode);
        }
        for value in [
            serde_json::json!({}),
            serde_json::json!({"motion_mode":"future"}),
            serde_json::json!({"motion_mode":"windows"}),
        ] {
            assert_eq!(decode_value(&value).motion_mode, MotionMode::FollowSystem);
        }
        assert_eq!(
            encode(&UiSettings::default())["motion_mode"],
            "follow-system"
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_config_path_uses_absolute_xdg_home_or_home_config() {
        use std::ffi::OsStr;
        assert_eq!(
            linux_home_dir(
                Some(OsStr::new("/tmp/config")),
                Some(OsStr::new("/home/test")),
                ".config"
            ),
            Some(PathBuf::from("/tmp/config"))
        );
        assert_eq!(
            linux_home_dir(
                Some(OsStr::new("relative")),
                Some(OsStr::new("/home/test")),
                ".config"
            ),
            Some(PathBuf::from("/home/test/.config"))
        );
        assert_eq!(linux_home_dir(None, None, ".config"), None);
    }

    #[test]
    fn detection_cache_requires_a_private_root() {
        let root = std::env::current_dir().unwrap();
        let xdg = root.join("xdg-cache");
        let home = root.join("home");
        let folder = if cfg!(windows) { "PDFree" } else { "pdfree" };
        assert_eq!(detection_cache_dir_from(None, None, None), None);
        assert_eq!(
            detection_cache_dir_from(
                Some(PathBuf::from("relative")),
                Some(PathBuf::from("relative")),
                Some(PathBuf::from("relative")),
            ),
            None
        );
        assert_eq!(
            detection_cache_dir_from(None, Some(xdg.clone()), Some(home.clone())),
            Some(xdg.join(folder).join("detection-cache"))
        );
        assert_eq!(
            detection_cache_dir_from(None, None, Some(home.clone())),
            Some(home.join(".cache").join(folder).join("detection-cache"))
        );
        let local = root.join("local");
        assert_eq!(
            detection_cache_dir_from(Some(local.clone()), Some(xdg), Some(home.clone())),
            Some(local.join(folder).join("detection-cache"))
        );
        assert_eq!(
            detection_cache_dir_from(Some(PathBuf::from("relative")), None, Some(home.clone())),
            Some(home.join(".cache").join(folder).join("detection-cache"))
        );
    }

    #[cfg(windows)]
    #[test]
    fn recents_accept_drive_paths_but_not_unc_or_device_paths() {
        assert!(is_local_recent(r"C:\docs\file.pdf"));
        assert!(is_local_recent("C:/docs/file.pdf"));
        for path in [
            r"C:relative.pdf",
            r"\\server\share\file.pdf",
            "//server/share/file.pdf",
            "//?/C:/file.pdf",
            "//./C:/file.pdf",
        ] {
            assert!(!is_local_recent(path), "{path}");
        }
    }

    #[test]
    fn malformed_values_fall_back_or_clamp() {
        let saved = decode(
            r#"{"sidebar_width":"wide","bookmarks_width":-4,"form_width":9999,"dark_mode":"yes","high_contrast":1,"locale":"fr-FR"}"#,
        );
        assert_eq!(saved.sidebar_width, 180.0);
        assert_eq!(saved.bookmarks_width, 160.0);
        assert_eq!(saved.form_width, 480.0);
        assert!(!saved.dark_mode);
        assert!(!saved.high_contrast);
        assert_eq!(saved.locale, "en-US");
    }

    #[test]
    fn invalid_json_uses_defaults() {
        assert_eq!(decode("not json"), UiSettings::default());
    }

    #[test]
    fn stored_locale_is_trimmed_and_case_normalized() {
        assert_eq!(decode(r#"{"locale":" ES-es "}"#).locale, "es-ES");
    }
}

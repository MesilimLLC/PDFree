//! Persisted UI preferences and platform storage paths. UI settings are stored
//! as JSON in the platform's user configuration directory; the field detection
//! cache lives in the platform's user cache directory. Failures to read or
//! write preferences are ignored so a read-only profile never blocks the viewer.

use crate::{
    AppWindow, DeckRow,
    agent_ipc::{IpcMode, mode_choice, mode_from_choice, parse_mode},
};
use slint::{Model, ModelRc, SharedString, VecModel};

const RECENT_LIMIT: usize = 10;
use std::path::{Path, PathBuf};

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
    /// The agent control mode to start with; `None` is off.
    pub agent_control: Option<IpcMode>,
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
            agent_control: None,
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

pub fn load() -> UiSettings {
    load_from(settings_path().as_deref(), agent_control_path().as_deref())
}

fn load_from(path: Option<&Path>, agent_path: Option<&Path>) -> UiSettings {
    let read = |path: Option<&Path>| path.and_then(|path| std::fs::read_to_string(path).ok());
    UiSettings {
        // Anything missing or unrecognized is off.
        agent_control: read(agent_path).and_then(|mode| parse_mode(mode.trim()).ok()),
        ..read(path).map_or_else(UiSettings::default, |text| decode(&text))
    }
}

/// The agent control mode has a file of its own, written only when the person
/// changes it. Every window rewrites the other settings from what it last
/// read, which could otherwise turn agent control back on.
fn agent_control_path() -> Option<PathBuf> {
    Some(config_dir()?.join("agent-control"))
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
        agent_control: None,
    }
}

/// Save what changed in this window.
pub fn save_changes(current: &UiSettings, previous: &UiSettings) {
    save_to(
        settings_path().as_deref(),
        agent_control_path().as_deref(),
        current,
        previous,
    );
}

fn save_to(
    path: Option<&Path>,
    agent_path: Option<&Path>,
    current: &UiSettings,
    previous: &UiSettings,
) {
    let write = |path: Option<&Path>, text: &str| {
        let Some(path) = path else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path, text);
    };
    if current.agent_control != previous.agent_control {
        write(
            agent_path,
            current.agent_control.map_or("off", IpcMode::name),
        );
    }
    write(path, &encode(current).to_string());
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
    ui.set_agent_control_mode(mode_choice(settings.agent_control));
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
        agent_control: mode_from_choice(ui.get_agent_control_mode()),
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

    /// Two setting files in a folder that is removed afterwards.
    fn with_files(name: &str, test: impl FnOnce(&Path, &Path)) {
        let folder =
            std::env::temp_dir().join(format!("pdfree-settings-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        test(
            &folder.join("ui-settings.json"),
            &folder.join("agent-control"),
        );
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn agent_control_round_trips_and_anything_else_is_off() {
        with_files("round-trip", |path, agent| {
            let mut previous = UiSettings::default();
            for index in [1, 2, 3, 0] {
                let current = UiSettings {
                    agent_control: mode_from_choice(index),
                    ..UiSettings::default()
                };
                assert_eq!(mode_choice(current.agent_control), index);
                save_to(Some(path), Some(agent), &current, &previous);
                assert_eq!(load_from(Some(path), Some(agent)), current);
                previous = current;
            }
            for text in ["", "ful", "FULL", "full control"] {
                std::fs::write(agent, text).unwrap();
                let loaded = load_from(Some(path), Some(agent));
                assert_eq!(loaded.agent_control, None, "{text}");
            }
            std::fs::remove_file(agent).unwrap();
            assert_eq!(load_from(Some(path), Some(agent)).agent_control, None);
        });
        assert_eq!(decode(r#"{"agent_control":"full"}"#).agent_control, None);
    }

    /// The save of an unrelated setting must not read or write the mode at
    /// all. With no access to it, no order of two windows' saves can lose "off".
    #[test]
    fn saving_another_setting_never_touches_agent_control() {
        with_files("stale", |path, agent| {
            let stale = UiSettings {
                agent_control: Some(IpcMode::Full),
                ..UiSettings::default()
            };
            save_to(Some(path), Some(agent), &stale, &UiSettings::default());
            let off = UiSettings::default();
            save_to(Some(path), Some(agent), &off, &stale);

            let themed = UiSettings {
                dark_mode: true,
                ..stale.clone()
            };
            save_to(Some(path), Some(agent), &themed, &stale);
            let loaded = load_from(Some(path), Some(agent));
            assert!(loaded.dark_mode);
            assert_eq!(loaded.agent_control, None);

            std::fs::remove_file(agent).unwrap();
            save_to(Some(path), Some(agent), &stale, &themed);
            assert!(!agent.exists());
        });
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

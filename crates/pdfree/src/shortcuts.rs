//! Platform shortcut labels. macOS uses Command; Windows and Linux use Control.

use crate::AppWindow;

pub fn modifier_name() -> &'static str {
    if cfg!(target_os = "macos") {
        "Cmd"
    } else {
        "Ctrl"
    }
}

pub fn save_hint() -> String {
    format!("{}+S to save", modifier_name())
}

pub fn apply(ui: &AppWindow) {
    ui.set_apple_shortcuts(cfg!(target_os = "macos"));
    ui.set_shortcut_mod(modifier_name().into());
}

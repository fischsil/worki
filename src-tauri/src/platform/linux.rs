use tauri::menu::Menu;
use tauri::{AppHandle, RunEvent, WebviewWindow, Wry};

/// An AppImage brings its own GTK, which can't load the desktop's GTK modules and says so.
pub fn prepare_env() {
    if std::env::var_os("APPIMAGE").is_some() {
        std::env::remove_var("GTK_MODULES");
    }
}

#[allow(clippy::unnecessary_wraps)]
pub fn extend_menu(_app: &AppHandle, _menu: &Menu<Wry>) -> tauri::Result<()> {
    Ok(())
}

pub fn style_window(_window: &WebviewWindow) {}

pub fn is_reopen(_event: &RunEvent) -> bool {
    false
}

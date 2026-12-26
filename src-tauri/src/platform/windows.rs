use tauri::menu::Menu;
use tauri::{AppHandle, RunEvent, WebviewWindow, Wry};

pub fn prepare_env() {}

#[allow(clippy::unnecessary_wraps)]
pub fn extend_menu(_app: &AppHandle, _menu: &Menu<Wry>) -> tauri::Result<()> {
    Ok(())
}

pub fn style_window(_window: &WebviewWindow) {}

pub fn is_reopen(_event: &RunEvent) -> bool {
    false
}

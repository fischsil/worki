use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager, Wry};

use crate::browser;

#[cfg_attr(target_os = "macos", path = "macos.rs")]
#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(windows, path = "windows.rs")]
mod platform;

const SHOW: &str = "tray-show";
const BROWSER_ACCESS: &str = "tray-browser-access";
const OPEN_IN_BROWSER: &str = "tray-open-in-browser";
const QUIT: &str = "tray-quit";

/// The menu bar icon, which keeps worki reachable while its window is closed.
pub struct Tray {
    browser_access: CheckMenuItem<Wry>,
}

pub fn build(app: &AppHandle) -> tauri::Result<()> {
    let browser_access = CheckMenuItem::with_id(
        app,
        BROWSER_ACCESS,
        "Browser Access",
        true,
        browser::link(app).is_some(),
        None::<&str>,
    )?;
    let menu = Menu::with_items(
        app,
        &[
            &MenuItem::with_id(app, SHOW, "Show worki", true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &browser_access,
            &MenuItem::with_id(app, OPEN_IN_BROWSER, "Open in Browser", true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, QUIT, "Quit worki", true, None::<&str>)?,
        ],
    )?;
    let mut tray = TrayIconBuilder::with_id("worki")
        .tooltip("worki")
        .menu(&menu)
        .on_menu_event(|app, event| match event.id().as_ref() {
            SHOW => crate::show_window(app),
            BROWSER_ACCESS => set_browser_access(app, browser::link(app).is_none()),
            OPEN_IN_BROWSER => open_in_browser(app),
            QUIT => crate::quit(app),
            _ => {}
        });
    if let Some(bytes) = platform::TEMPLATE_ICON {
        tray = tray.icon_templated(Image::from_bytes(bytes)?);
    } else if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    app.manage(Tray { browser_access });
    Ok(())
}

/// Whether closing the window leaves worki running here.
pub fn keeps_running(app: &AppHandle) -> bool {
    platform::HIDE_ON_CLOSE && app.try_state::<Tray>().is_some()
}

/// Keeps the menu's check in step when the setting changes anywhere.
pub fn browser_access_changed(app: &AppHandle, on: bool) {
    if let Some(tray) = app.try_state::<Tray>() {
        tray.browser_access.set_checked(on).ok();
    }
}

fn set_browser_access(app: &AppHandle, on: bool) {
    if let Err(e) = browser::set(app, on) {
        tracing::warn!("browser access: {e:#}");
    }
}

fn open_in_browser(app: &AppHandle) {
    match browser::set(app, true) {
        Ok(Some(link)) => {
            if let Err(e) = crate::native::open_url(app.clone(), link) {
                tracing::warn!("open in browser: {e}");
            }
        }
        Ok(None) => {}
        Err(e) => tracing::warn!("browser access: {e:#}"),
    }
}

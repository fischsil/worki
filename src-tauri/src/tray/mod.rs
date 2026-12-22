use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager, Wry};

use crate::browser;
use worki_app::ws;

#[cfg_attr(target_os = "macos", path = "macos.rs")]
#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(windows, path = "windows.rs")]
mod platform;
mod tailscale;

const SHOW: &str = "tray-show";
const BROWSER_ACCESS: &str = "tray-browser-access";
const BROWSER_REMOTE: &str = "tray-browser-remote";
const BROWSER_STATUS: &str = "tray-browser-status";
const COPY_LINK: &str = "tray-copy-link";
const NEW_LINK: &str = "tray-new-link";
const OPEN_IN_BROWSER: &str = "tray-open-in-browser";
const QUIT: &str = "tray-quit";

/// The menu bar icon, which keeps worki reachable while its window is closed.
pub struct Tray {
    browser_access: CheckMenuItem<Wry>,
    browser_remote: CheckMenuItem<Wry>,
    browser_status: MenuItem<Wry>,
}

pub fn build(app: &AppHandle) -> tauri::Result<()> {
    let browser_access = CheckMenuItem::with_id(
        app,
        BROWSER_ACCESS,
        "Browser Access",
        true,
        false,
        None::<&str>,
    )?;
    let browser_remote = CheckMenuItem::with_id(
        app,
        BROWSER_REMOTE,
        "Allow Remote Connections",
        true,
        false,
        None::<&str>,
    )?;
    let browser_status = MenuItem::with_id(app, BROWSER_STATUS, "", false, None::<&str>)?;
    let show = MenuItem::with_id(app, SHOW, "Show worki", true, None::<&str>)?;
    let open = MenuItem::with_id(app, OPEN_IN_BROWSER, "Open in Browser", true, None::<&str>)?;
    let copy = MenuItem::with_id(app, COPY_LINK, "Copy Link", true, None::<&str>)?;
    let renew = MenuItem::with_id(
        app,
        NEW_LINK,
        "New Link (Signs Out Browsers)",
        true,
        None::<&str>,
    )?;
    let quit = MenuItem::with_id(app, QUIT, "Quit worki", true, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[
            &show,
            &PredefinedMenuItem::separator(app)?,
            &browser_access,
            &browser_remote,
            &browser_status,
            &open,
            &copy,
            &renew,
            &PredefinedMenuItem::separator(app)?,
            &quit,
        ],
    )?;
    if platform::COPY_COMMAND.is_none() {
        menu.remove(&copy)?;
    }
    let mut tray = TrayIconBuilder::with_id("worki")
        .tooltip(crate::APP_NAME)
        .menu(&menu)
        .on_menu_event(|app, event| match event.id().as_ref() {
            SHOW => crate::show_window(app),
            BROWSER_ACCESS => set_browser_access(app, browser::link(app).is_none()),
            BROWSER_REMOTE => set_browser_remote(app),
            COPY_LINK => copy_link(app),
            NEW_LINK => warn("new link", browser::renew_token(app)),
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
    app.manage(Tray {
        browser_access,
        browser_remote,
        browser_status,
    });
    browser_changed(app);
    Ok(())
}

/// Whether closing the window leaves worki running here.
pub fn keeps_running(app: &AppHandle) -> bool {
    platform::HIDE_ON_CLOSE && app.try_state::<Tray>().is_some()
}

/// Keeps the menu in step when browser access changes anywhere.
pub fn browser_changed(app: &AppHandle) {
    if let Some(tray) = app.try_state::<Tray>() {
        tray.browser_access
            .set_checked(browser::link(app).is_some())
            .ok();
        tray.browser_remote
            .set_checked(browser::remote(app).unwrap_or(false))
            .ok();
        clients_changed(app);
    }
}

pub fn clients_changed(app: &AppHandle) {
    if let Some(tray) = app.try_state::<Tray>() {
        tray.browser_status.set_text(browser_status(app)).ok();
    }
}

fn browser_status(app: &AppHandle) -> String {
    let Some((remote, clients)) = browser::serving(app) else {
        return "Browsers can't connect".into();
    };
    let reach = if remote {
        "Other computers allowed"
    } else {
        "This computer only"
    };
    if clients.is_empty() {
        return format!("{reach} · nobody connected");
    }
    let from: std::collections::BTreeSet<&str> =
        clients.iter().map(|c| c.address.as_str()).collect();
    let from: Vec<&str> = from.into_iter().collect();
    format!(
        "{reach} · {} connected ({})",
        clients.len(),
        from.join(", ")
    )
}

fn warn(what: &str, result: anyhow::Result<impl Sized>) {
    if let Err(e) = result {
        tracing::warn!("{what}: {e:#}");
    }
}

fn set_browser_access(app: &AppHandle, on: bool) {
    warn("browser access", browser::set(app, on));
}

fn set_browser_remote(app: &AppHandle) {
    let on = !browser::remote(app).unwrap_or(false);
    warn("browser access", browser::set_remote(app, on));
}

/// Copies the sign-in link, turning browser access on first. A Tailscale address, when there is
/// one, works from the phone too.
fn copy_link(app: &AppHandle) {
    let Some(command) = platform::COPY_COMMAND else {
        return;
    };
    let app = app.clone();
    std::thread::spawn(move || {
        let link = match browser::link(&app) {
            Some(link) => link,
            None => match browser::set(&app, true) {
                Ok(Some(link)) => link,
                Ok(None) => return,
                Err(e) => return tracing::warn!("browser access: {e:#}"),
            },
        };
        let remote = browser::remote(&app).unwrap_or(false);
        let link = match (
            tailscale::origin(ws::BROWSER_PORT, remote),
            ws::browser_token(),
        ) {
            (Some(origin), Ok(token)) => format!("{origin}/#token={token}"),
            _ => link,
        };
        if let Err(e) = worki_app::pipe_into(command, link.as_bytes()) {
            tracing::warn!("copy link: {e}");
        }
    });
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

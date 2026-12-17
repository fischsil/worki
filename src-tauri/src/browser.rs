use std::borrow::Cow;
use std::path::Path;
use std::sync::{Arc, Mutex};

use tauri::{AppHandle, Manager, State};
use worki_app::{err, ws, AppState, CmdResult};

/// Where a debug build's browser access reads the UI on each request. The window loads Vite's dev
/// server, which a browser elsewhere can't reach; `start_dev.sh` keeps this folder built instead.
const DEV_UI: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../ui/dist");

/// The listener that lets browsers in, and its sign-in link, while browser access is on.
#[derive(Default)]
pub struct BrowserAccess(Mutex<Option<(tauri::async_runtime::JoinHandle<()>, String)>>);

#[worki_macros::command]
pub fn browser_access(access: State<'_, BrowserAccess>) -> Option<String> {
    access
        .0
        .lock()
        .unwrap()
        .as_ref()
        .map(|(_, link)| link.clone())
}

#[worki_macros::command]
pub fn set_browser_access(app: AppHandle, on: bool) -> CmdResult<Option<String>> {
    set(&app, on).map_err(err)
}

#[worki_macros::command]
pub fn browser_remote(app: AppHandle) -> CmdResult<bool> {
    remote(&app).map_err(err)
}

/// Lets other computers in too, and restarts the listener on its new address if it runs.
#[worki_macros::command]
pub fn set_browser_remote(app: AppHandle, on: bool) -> CmdResult<()> {
    let core = app.state::<worki_app::App>();
    core.state::<AppState>()
        .projects
        .set_browser_remote(on)
        .map_err(err)?;
    if link(&app).is_some() {
        switch(&app, false)
            .and_then(|()| switch(&app, true))
            .map_err(err)?;
        crate::tray::browser_access_changed(&app, link(&app).is_some());
        core.emit("browser-access-changed", link(&app));
    }
    Ok(())
}

fn remote(app: &AppHandle) -> anyhow::Result<bool> {
    Ok(app
        .state::<worki_app::App>()
        .state::<AppState>()
        .projects
        .browser_remote()?)
}

/// The sign-in link while browser access is on.
pub fn link(app: &AppHandle) -> Option<String> {
    browser_access(app.state())
}

/// Turns browser access on or off and remembers it; gives the sign-in link while it's on. The
/// tray and the UI get the state it ended in, also when switching failed.
pub fn set(app: &AppHandle, on: bool) -> anyhow::Result<Option<String>> {
    let core = app.state::<worki_app::App>();
    let switched = switch(app, on)
        .and_then(|()| Ok(core.state::<AppState>().projects.set_browser_access(on)?));
    let link = link(app);
    crate::tray::browser_access_changed(app, link.is_some());
    core.emit("browser-access-changed", &link);
    switched.map(|()| link)
}

/// Starts browser access at launch when it was left on.
pub fn restore(app: &AppHandle) {
    let core = app.state::<worki_app::App>();
    if core
        .state::<AppState>()
        .projects
        .browser_access()
        .unwrap_or(false)
    {
        if let Err(e) = switch(app, true) {
            tracing::warn!("browser access: {e:#}");
        }
    }
}

fn switch(app: &AppHandle, on: bool) -> anyhow::Result<()> {
    let access = app.state::<BrowserAccess>();
    let mut running = access.0.lock().unwrap();
    match (running.take(), on) {
        (Some((serving, _)), false) => serving.abort(),
        (None, true) => {
            let ui: ws::UiFiles = if cfg!(debug_assertions) {
                Arc::new(|path| {
                    std::fs::read(Path::new(DEV_UI).join(path))
                        .ok()
                        .map(Cow::Owned)
                })
            } else {
                let resolver = app.asset_resolver();
                Arc::new(move |path| resolver.get(path.to_owned()).map(|a| Cow::Owned(a.bytes)))
            };
            let core = app.state::<worki_app::App>();
            let address = if remote(app)? {
                ws::BROWSER_REMOTE_ADDRESS
            } else {
                ws::BROWSER_ADDRESS
            };
            let (serving, link) = worki_app::browser_server(&core, address, ui)?;
            *running = Some((tauri::async_runtime::spawn(serving), link));
        }
        (same, _) => *running = same,
    }
    Ok(())
}

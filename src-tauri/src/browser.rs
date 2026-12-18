use std::borrow::Cow;
use std::path::Path;
use std::sync::{Arc, Mutex};

use tauri::{AppHandle, Manager, State};
use worki_app::{err, ws, AppState, CmdResult};
use worki_core::ProjectService;

/// Where a debug build's browser access reads the UI on each request. The window loads Vite's dev
/// server, which a browser elsewhere can't reach; `start_dev.sh` keeps this folder built instead.
const DEV_UI: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../ui/dist");

/// The listener that lets browsers in, its sign-in link and the browsers signed in, while browser
/// access is on.
#[derive(Default)]
pub struct BrowserAccess(Mutex<Option<Serving>>);

struct Serving {
    listener: tauri::async_runtime::JoinHandle<()>,
    link: String,
    remote: bool,
    clients: ws::Clients,
}

#[worki_macros::command]
pub fn browser_access(access: State<'_, BrowserAccess>) -> Option<String> {
    access.0.lock().unwrap().as_ref().map(|s| s.link.clone())
}

#[worki_macros::command]
pub fn set_browser_access(app: AppHandle, on: bool) -> CmdResult<Option<String>> {
    set(&app, on).map_err(err)
}

#[worki_macros::command]
pub fn browser_remote(app: AppHandle) -> CmdResult<bool> {
    remote(&app).map_err(err)
}

#[worki_macros::command]
pub fn set_browser_remote(app: AppHandle, on: bool) -> CmdResult<()> {
    set_remote(&app, on).map_err(err)
}

/// Lets other computers in too, and restarts the listener on its new address if it runs.
pub fn set_remote(app: &AppHandle, on: bool) -> anyhow::Result<()> {
    projects(app).set_browser_remote(on)?;
    restart(app)
}

/// Makes a new sign-in token. Restarting the listener signs out every browser on the old one, and
/// they stop getting notifications.
pub fn renew_token(app: &AppHandle) -> anyhow::Result<()> {
    ws::forget_browser_token()?;
    projects(app).update_push_subscriptions(Vec::clear)?;
    restart(app)
}

fn restart(app: &AppHandle) -> anyhow::Result<()> {
    let restarted = match link(app) {
        Some(_) => switch(app, false).and_then(|()| switch(app, true)),
        None => Ok(()),
    };
    changed(app);
    restarted
}

fn changed(app: &AppHandle) {
    crate::tray::browser_changed(app);
    app.state::<worki_app::App>()
        .emit("browser-access-changed", link(app));
}

fn projects(app: &AppHandle) -> Arc<ProjectService> {
    app.state::<worki_app::App>()
        .state::<AppState>()
        .projects
        .clone()
}

/// While browser access is on: whether other computers may connect, and who is connected.
pub fn serving(app: &AppHandle) -> Option<(bool, Vec<ws::Client>)> {
    let access = app.state::<BrowserAccess>();
    let serving = access.0.lock().unwrap();
    serving.as_ref().map(|s| (s.remote, s.clients.list()))
}

pub fn remote(app: &AppHandle) -> anyhow::Result<bool> {
    Ok(projects(app).browser_remote()?)
}

pub fn link(app: &AppHandle) -> Option<String> {
    browser_access(app.state())
}

/// Turns browser access on or off and remembers it; gives the sign-in link while it's on. The
/// tray and the UI get the state it ended in, also when switching failed.
pub fn set(app: &AppHandle, on: bool) -> anyhow::Result<Option<String>> {
    let switched = switch(app, on).and_then(|()| Ok(projects(app).set_browser_access(on)?));
    changed(app);
    switched.map(|()| link(app))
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
        (Some(serving), false) => serving.listener.abort(),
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
            let remote = remote(app)?;
            let address = if remote {
                ws::BROWSER_REMOTE_ADDRESS
            } else {
                ws::BROWSER_ADDRESS
            };
            let clients = {
                let app = app.clone();
                ws::Clients::new(move || crate::tray::clients_changed(&app))
            };
            let (serving, link) =
                worki_app::browser_server(&core, address, ui, Some(clients.clone()))?;
            *running = Some(Serving {
                listener: tauri::async_runtime::spawn(serving),
                link,
                remote,
                clients,
            });
        }
        (same, _) => *running = same,
    }
    Ok(())
}

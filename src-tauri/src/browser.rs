use std::borrow::Cow;
use std::sync::{Arc, Mutex};

use tauri::{AppHandle, Manager, State};
use worki_app::{err, ws, AppState, CmdResult};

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
    switch(&app, on).map_err(err)?;
    let core = app.state::<worki_app::App>();
    let projects = &core.state::<AppState>().projects;
    projects.set_browser_access(on).map_err(err)?;
    Ok(browser_access(app.state()))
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
            let resolver = app.asset_resolver();
            let ui: ws::UiFiles =
                Arc::new(move |path| resolver.get(path.to_owned()).map(|a| Cow::Owned(a.bytes)));
            let core = app.state::<worki_app::App>();
            let (serving, link) = worki_app::browser_server(&core, ws::BROWSER_ADDRESS, ui)?;
            *running = Some((tauri::async_runtime::spawn(serving), link));
        }
        (same, _) => *running = same,
    }
    Ok(())
}

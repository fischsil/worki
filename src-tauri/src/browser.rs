use std::borrow::Cow;
use std::sync::{Arc, Mutex};

use tauri::{AppHandle, Manager, State};
use worki_app::ws::{self, Dispatch, Origins};
use worki_app::{err, AppState, CmdResult};

/// The listener that lets browsers in while browser access is on.
#[derive(Default)]
pub struct BrowserAccess(Mutex<Option<tauri::async_runtime::JoinHandle<()>>>);

/// The sign-in link while browser access is on.
#[worki_macros::command]
pub fn browser_access(access: State<'_, BrowserAccess>) -> CmdResult<Option<String>> {
    if access.0.lock().unwrap().is_none() {
        return Ok(None);
    }
    let token = ws::browser_token().map_err(err)?;
    Ok(Some(ws::browser_link(ws::BROWSER_ADDRESS, &token)))
}

#[worki_macros::command]
pub fn set_browser_access(app: AppHandle, on: bool) -> CmdResult<Option<String>> {
    let access = app.state::<BrowserAccess>();
    {
        let mut serving = access.0.lock().unwrap();
        match serving.take() {
            Some(running) if !on => running.abort(),
            None if on => *serving = Some(start(&app).map_err(err)?),
            running => *serving = running,
        }
    }
    let core = app.state::<worki_app::App>();
    core.state::<AppState>()
        .projects
        .set_browser_access(on)
        .map_err(err)?;
    browser_access(access)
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
        match start(app) {
            Ok(serving) => *app.state::<BrowserAccess>().0.lock().unwrap() = Some(serving),
            Err(e) => tracing::warn!("browser access: {e:#}"),
        }
    }
}

fn start(app: &AppHandle) -> anyhow::Result<tauri::async_runtime::JoinHandle<()>> {
    let token = ws::browser_token()?;
    let resolver = app.asset_resolver();
    let ui: ws::UiFiles =
        Arc::new(move |path| resolver.get(path.to_owned()).map(|a| Cow::Owned(a.bytes)));
    let server = ws::Server::bind(
        ws::BROWSER_ADDRESS,
        Origins::Same,
        token,
        worki_app::COMMANDS.to_vec(),
    )?
    .serving(ui);
    let core = app.state::<worki_app::App>().inner().clone();
    let events = core.events().clone();
    let dispatch: Dispatch =
        Arc::new(move |conn, cmd, args| worki_app::dispatch(core.clone(), conn, cmd, args));
    Ok(tauri::async_runtime::spawn(server.serve(dispatch, events)))
}

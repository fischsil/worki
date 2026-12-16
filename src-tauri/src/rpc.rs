use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, Manager};

use crate::ws::Events;

pub fn emit(app: &AppHandle, event: &str, payload: impl Serialize) {
    app.state::<Events>().emit(event, payload);
}

/// Where Tauri ran commands that aren't `async`; dictation and the openers rely on it.
pub async fn on_main_thread(
    app: AppHandle,
    run: impl FnOnce(&AppHandle) -> Result<Value, String> + Send + 'static,
) -> Result<Value, String> {
    let (reply, replied) = tokio::sync::oneshot::channel();
    let handle = app.clone();
    app.run_on_main_thread(move || {
        reply.send(run(&handle)).ok();
    })
    .map_err(|e| e.to_string())?;
    replied.await.map_err(|e| e.to_string())?
}

use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, Manager};

pub use worki_app::ws::{Conn, Reply, Stream};
pub type Ctx = AppHandle;

pub mod prelude {
    pub use tauri::Manager as _;
}

pub fn emit(app: &AppHandle, event: &str, payload: impl Serialize) {
    if let Some(core) = app.try_state::<worki_app::App>() {
        core.emit(event, payload);
    }
}

/// Where Tauri ran commands that aren't `async`; dictation and the openers rely on it. Queued at
/// once, so calls run in the order they arrived.
pub fn run_sync<R: tauri::Runtime>(
    app: &AppHandle<R>,
    run: impl FnOnce(&AppHandle<R>) -> Result<Value, String> + Send + 'static,
) -> Reply {
    let (reply, replied) = tokio::sync::oneshot::channel();
    let handle = app.clone();
    let queued = app.run_on_main_thread(move || {
        reply.send(run(&handle)).ok();
    });
    Box::pin(async move {
        queued.map_err(|e| e.to_string())?;
        replied.await.map_err(|e| e.to_string())?
    })
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    #[tokio::test]
    async fn sync_calls_run_in_the_order_they_arrived() {
        let app = tauri::test::mock_app();
        let ran = Arc::new(Mutex::new(Vec::new()));
        let replies: Vec<Reply> = (0..100)
            .map(|i| {
                let ran = ran.clone();
                run_sync(app.handle(), move |_| {
                    ran.lock().unwrap().push(i);
                    Ok(Value::Null)
                })
            })
            .collect();
        for reply in replies.into_iter().rev() {
            reply.await.unwrap();
        }
        assert_eq!(*ran.lock().unwrap(), (0..100).collect::<Vec<_>>());
    }
}

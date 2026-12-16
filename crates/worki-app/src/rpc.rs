use std::sync::mpsc;
use std::sync::OnceLock;

use serde_json::Value;

pub use crate::ws::{Conn, Reply, Stream};
pub type Ctx = crate::App;

pub mod prelude {}

type Job = Box<dyn FnOnce() + Send>;

/// Runs commands that aren't `async` one at a time, in the order their calls arrived, as Tauri
/// ran them on its main thread.
pub fn run_sync(
    app: &Ctx,
    run: impl FnOnce(&Ctx) -> Result<Value, String> + Send + 'static,
) -> Reply {
    static QUEUE: OnceLock<mpsc::Sender<Job>> = OnceLock::new();
    let queue = QUEUE.get_or_init(|| {
        let (queue, jobs) = mpsc::channel::<Job>();
        std::thread::Builder::new()
            .name("worki-commands".into())
            .spawn(move || jobs.into_iter().for_each(|job| job()))
            .expect("starting the command thread");
        queue
    });
    let (reply, replied) = tokio::sync::oneshot::channel();
    let app = app.clone();
    let queued = queue.send(Box::new(move || {
        reply.send(run(&app)).ok();
    }));
    Box::pin(async move {
        queued.map_err(|e| e.to_string())?;
        replied.await.map_err(|e| e.to_string())?
    })
}

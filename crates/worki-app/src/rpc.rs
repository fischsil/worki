use std::sync::mpsc;
use std::sync::OnceLock;

use serde_json::Value;

pub use crate::ws::{Conn, Reply, Stream};
pub type Ctx = crate::App;

pub mod prelude {}

/// Backend state the UI caches; named after the first part of its query keys
/// (`ui/src/lib/queries.ts`).
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Data {
    AccountToken,
    AgentSettings,
    AgentStatuses,
    Branches,
    Doctor,
    EnvironmentTemplates,
    Experts,
    IsolationSettings,
    Jobs,
    KeepAwake,
    ProjectEnvironment,
    Projects,
    SecretStatus,
    Sessions,
    SetupScripts,
    SnapshotCleanup,
    SshHosts,
    SshPassword,
    WorkflowRuns,
    Workflows,
    WorktreeIsolation,
    Worktrees,
}

pub fn changed(app: &Ctx, data: &[Data]) {
    app.emit("data-changed", data);
}

pub fn then_changed(app: Ctx, reply: Reply, data: &'static [Data]) -> Reply {
    Box::pin(async move {
        let reply = reply.await;
        changed(&app, data);
        crate::snapshots::clean_after(&app, data);
        reply
    })
}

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

#[cfg(test)]
mod tests {
    #[test]
    fn data_is_named_after_the_ui_query_keys() {
        let queries = include_str!("../../../ui/src/lib/queries.ts");
        let (_, data) = include_str!("rpc.rs")
            .split_once("pub enum Data {")
            .unwrap();
        let (variants, _) = data.split_once('}').unwrap();
        for variant in variants.split(',').map(str::trim).filter(|v| !v.is_empty()) {
            let key = variant[..1].to_lowercase() + &variant[1..];
            assert!(queries.contains(&format!("[\"{key}\"")), "{key}");
        }
    }
}

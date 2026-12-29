use std::sync::atomic::{AtomicBool, Ordering};

use crate::activity::{track, Scope};
use crate::rpc::{changed, Data};
use crate::{App, AppState};

pub fn clean_after(app: &App, data: &[Data]) {
    let can_end_a_use = data.iter().any(|d| {
        matches!(
            d,
            Data::EnvironmentTemplates
                | Data::IsolationSettings
                | Data::Jobs
                | Data::Projects
                | Data::WorktreeIsolation
                | Data::Worktrees
        )
    });
    if can_end_a_use {
        clean(app.clone());
    }
}

pub fn clean(app: App) {
    static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    static WAITING: AtomicBool = AtomicBool::new(false);
    if WAITING.swap(true, Ordering::SeqCst) {
        return;
    }
    crate::runtime::spawn(async move {
        let _guard = ONE_AT_A_TIME.lock().await;
        WAITING.store(false, Ordering::SeqCst);
        let projects = &app.state::<AppState>().projects;
        let deleted = match projects.delete_abandoned_snapshots().await {
            Ok(deleted) if deleted.is_empty() => return,
            Ok(deleted) => deleted,
            Err(e) => return tracing::warn!("looking for unused snapshots: {e}"),
        };
        changed(&app, &[Data::EnvironmentTemplates]);
        let title = "Clean up unused snapshots";
        let shown = track(app, title, Scope::default(), |log| async move {
            for name in deleted {
                log.step(format!("Deleted {name}."));
            }
            Ok::<_, String>(())
        });
        shown.await.ok();
    });
}

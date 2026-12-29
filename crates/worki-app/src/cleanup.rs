use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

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
        let steps = deleted.iter().map(|name| format!("Deleted {name}."));
        show(app.clone(), "Clean up unused snapshots", steps.collect()).await;
    });
}

pub fn start_cleaning(app: App) {
    const EVERY: Duration = Duration::from_secs(24 * 60 * 60);
    crate::runtime::spawn(async move {
        loop {
            clean(app.clone());
            remove_leftovers(&app).await;
            tokio::time::sleep(EVERY).await;
        }
    });
}

async fn remove_leftovers(app: &App) {
    let projects = &app.state::<AppState>().projects;
    match projects.release_missing_worktrees().await {
        Ok(removed) if removed.is_empty() => {}
        Ok(removed) => {
            let steps = removed.iter().map(|name| format!("Removed {name}."));
            show(app.clone(), "Remove leftover environments", steps.collect()).await;
            clean(app.clone());
        }
        Err(e) => tracing::warn!("looking for leftover environments: {e}"),
    }
}

async fn show(app: App, title: &str, steps: Vec<String>) {
    let shown = track(app, title, Scope::default(), |log| async move {
        steps.into_iter().for_each(|step| log.step(step));
        Ok::<_, String>(())
    });
    shown.await.ok();
}

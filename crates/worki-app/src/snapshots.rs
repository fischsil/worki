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
    crate::runtime::spawn(async move {
        let _guard = ONE_AT_A_TIME.lock().await;
        let deleted = delete_abandoned(&app).await;
        if deleted.is_empty() {
            return;
        }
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

/// Engines refuse while an old container still uses the image, which is normal after a project
/// moved on, so that only goes to the log file.
async fn delete_abandoned(app: &App) -> Vec<String> {
    let projects = &app.state::<AppState>().projects;
    let abandoned = projects.abandoned_snapshots().await.unwrap_or_else(|e| {
        tracing::warn!("looking for unused snapshots: {e}");
        Vec::new()
    });
    let mut deleted = Vec::new();
    for (engine, name) in abandoned {
        match projects.delete_snapshot(engine, &name).await {
            Ok(()) => deleted.push(name),
            Err(e) => tracing::info!("keeping the unused snapshot {name} for now: {e}"),
        }
    }
    deleted
}

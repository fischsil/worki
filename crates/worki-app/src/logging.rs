//! worki's own log: a daily file in the app's log folder, kept for a week, and stderr.

use std::path::{Path, PathBuf};

use tracing_appender::non_blocking::WorkerGuard;
use tracing_appender::rolling::{Builder, Rotation};
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{fmt, EnvFilter};

const DEFAULT_FILTER: &str =
    "warn,worki_app=info,worki_desktop=info,worki_server=info,worki_core=info,worki_isolation=info,worki_pty=info";

const ID: &str = if cfg!(debug_assertions) {
    "io.fibe.worki.dev"
} else {
    "io.fibe.worki"
};

/// Where Tauri puts the app's log folder, so the desktop app and `worki-server` log to the same one.
#[cfg(target_os = "macos")]
pub fn log_dir() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_default()
        .join("Library/Logs")
        .join(ID)
}

#[cfg(any(target_os = "linux", windows))]
pub fn log_dir() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_default()
        .join(ID)
        .join("logs")
}

/// Starts logging to `dir`; lines are written until the returned guard is dropped.
pub fn init(dir: &Path) -> anyhow::Result<WorkerGuard> {
    let file = Builder::new()
        .rotation(Rotation::DAILY)
        .filename_prefix("worki")
        .filename_suffix("log")
        .max_log_files(7)
        .build(dir)?;
    let (file, guard) = tracing_appender::non_blocking(file);
    let filter = EnvFilter::try_from_env("WORKI_LOG").unwrap_or_else(|_| DEFAULT_FILTER.into());
    tracing_subscriber::registry()
        .with(filter)
        .with(fmt::layer().with_writer(file).with_ansi(false))
        .with(fmt::layer().with_writer(std::io::stderr))
        .try_init()?;

    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!("panic: {info}");
        previous(info);
    }));
    Ok(guard)
}

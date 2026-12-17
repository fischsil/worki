//! worki without a window: serves the UI and its WebSocket to a browser (ADR 0021).

use std::borrow::Cow;
use std::sync::Arc;

use anyhow::Context;
use worki_app::ws;

/// The built UI: inside the binary in release builds, read from `ui/dist` in debug builds.
#[derive(rust_embed::Embed)]
#[folder = "../../ui/dist"]
#[allow_missing = true]
struct Ui;

fn usage() -> String {
    format!("usage: worki-server [--listen {}]", ws::BROWSER_ADDRESS)
}

fn ui_file(path: &str) -> Option<Cow<'static, [u8]>> {
    Ui::get(path).map(|file| file.data)
}

fn main() -> anyhow::Result<()> {
    let mut listen = ws::BROWSER_ADDRESS.to_owned();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--listen" => listen = args.next().context(usage())?,
            _ => anyhow::bail!(usage()),
        }
    }
    anyhow::ensure!(
        Ui::get("index.html").is_some(),
        "built without the UI: run `pnpm build`, then build worki-server again"
    );

    let _log = worki_app::logging::init(&worki_app::logging::log_dir())?;
    tracing::info!("worki-server {}", env!("CARGO_PKG_VERSION"));
    let _lock = worki_app::lock_data_dir()?;
    worki_app::runtime::block_on(async {
        let app = worki_app::start()?;
        let (serving, link) = worki_app::browser_server(&app, &listen, Arc::new(ui_file), None)?;
        println!("worki is at {link}");
        tokio::select! {
            () = serving => {}
            () = stopped() => tracing::info!("stopping"),
        }
        tokio::task::spawn_blocking(move || worki_app::stop_everything(&app)).await?;
        Ok(())
    })
}

async fn stopped() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let mut term = signal(SignalKind::terminate()).expect("watching SIGTERM");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = term.recv() => {}
        }
    }
    #[cfg(windows)]
    tokio::signal::ctrl_c().await.ok();
}

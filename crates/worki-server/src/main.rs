//! worki without a window: serves the UI and its WebSocket to a browser (ADR 0021).

use std::borrow::Cow;
use std::sync::Arc;

use anyhow::Context;
use worki_app::ws::{self, Dispatch, Origins};

const USAGE: &str = "usage: worki-server [--listen 127.0.0.1:7340]";

/// The built UI: inside the binary in release builds, read from `ui/dist` in debug builds.
#[derive(rust_embed::Embed)]
#[folder = "../../ui/dist"]
#[allow_missing = true]
struct Ui;

fn ui_file(path: &str) -> Option<Cow<'static, [u8]>> {
    Ui::get(path).map(|file| file.data)
}

fn main() -> anyhow::Result<()> {
    let mut listen = "127.0.0.1:7340".to_owned();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--listen" => listen = args.next().context(USAGE)?,
            _ => anyhow::bail!("{USAGE}"),
        }
    }
    anyhow::ensure!(
        Ui::get("index.html").is_some(),
        "built without the UI: run `pnpm build`, then build worki-server again"
    );

    let _log = worki_app::logging::init(&worki_app::logging::log_dir())?;
    tracing::info!("worki-server {}", env!("CARGO_PKG_VERSION"));
    let _lock = worki_app::lock_data_dir()?;
    let token = token()?;
    let server = ws::Server::bind(
        &listen,
        Origins::Same,
        token.clone(),
        worki_app::COMMANDS.to_vec(),
    )
    .with_context(|| format!("listening on {listen}"))?
    .serving(ui_file);

    worki_app::runtime::block_on(async {
        let app = worki_app::start()?;
        let core = app.clone();
        let dispatch: Dispatch =
            Arc::new(move |conn, cmd, args| worki_app::dispatch(core.clone(), conn, cmd, args));
        println!("worki is at http://{listen}/#token={token}");
        tokio::select! {
            () = server.serve(dispatch, app.events().clone()) => {}
            () = stopped() => tracing::info!("stopping"),
        }
        tokio::task::spawn_blocking(move || worki_app::stop_everything(&app)).await?;
        Ok(())
    })
}

/// The token browsers sign in with, kept in the data folder so links keep working.
fn token() -> anyhow::Result<String> {
    let path = worki_core::paths::data_dir().join("server-token");
    if let Ok(token) = std::fs::read_to_string(&path) {
        return Ok(token.trim().to_owned());
    }
    let token = ws::new_token();
    write_private(&path, &token).with_context(|| format!("writing {}", path.display()))?;
    Ok(token)
}

fn write_private(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    let mut file = std::fs::File::create_new(path)?;
    worki_isolation::os::set_mode(path, worki_isolation::os::Mode::Private)?;
    file.write_all(text.as_bytes())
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

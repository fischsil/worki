use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use std::sync::Arc;

use tauri::State;
use worki_core::openers::{self, OpenerApp, OpenerSettings};
use worki_core::Host;
use worki_core::ProjectService;
use worki_isolation::ensure_relative;
use worki_isolation::ssh::{shell_quote, SshTarget};

use worki_app::{err, CmdResult};

#[worki_macros::command]
pub fn opener_settings(projects: State<'_, Arc<ProjectService>>) -> CmdResult<OpenerSettings> {
    projects.opener_settings().map_err(err)
}

#[worki_macros::command]
pub fn save_opener_settings(
    projects: State<'_, Arc<ProjectService>>,
    settings: OpenerSettings,
) -> CmdResult<()> {
    projects.save_opener_settings(&settings).map_err(err)
}

/// An entry for an app the user picked: a `.app` bundle on macOS, a `.desktop` file elsewhere.
#[worki_macros::command]
pub fn opener_app_from_path(path: PathBuf) -> CmdResult<OpenerApp> {
    if !openers::is_app(&path) {
        return Err(format!("{} is not an app", path.display()));
    }
    Ok(openers::app_from_path(&path))
}

/// Opens `target` (a worktree) in the app at `app`, as the human user, with `file` (relative to
/// the worktree) open in it when the app is an editor. Worktrees on another machine open through
/// the app's own SSH support.
#[worki_macros::command]
pub async fn open_in_app(
    projects: State<'_, Arc<ProjectService>>,
    app: PathBuf,
    target: PathBuf,
    file: Option<PathBuf>,
) -> CmdResult<()> {
    let projects = projects.inner().clone();
    worki_app::spawn_traced(move || {
        let host = projects.host_for_path(&target).map_err(err)?;
        open_target(&app, &host, &target, file.as_deref())
    })
    .await
    .map_err(err)?
}

fn open_target(app: &Path, host: &Host, target: &Path, file: Option<&Path>) -> CmdResult<()> {
    let file = file
        .filter(|f| ensure_relative(f).is_ok() && !openers::is_terminal(app))
        .map(|f| target.join(f));
    if let Host::Ssh(ssh) = host {
        return platform::open_remote(app, ssh, target, file.as_deref());
    }
    platform::open_local(app, target, file.filter(|f| f.exists()).as_deref())
}

#[cfg_attr(target_os = "macos", path = "macos.rs")]
#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(windows, path = "windows.rs")]
mod platform;

/// Editors that open worktrees on another machine through their own SSH support.
/// Starts `program` from `cwd` without waiting for the app to quit; a thread reaps it when it does.
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn spawn(program: &std::ffi::OsStr, args: &[String], cwd: &Path) -> CmdResult<()> {
    let mut child = std::process::Command::new(program)
        .args(args)
        .current_dir(cwd)
        .spawn()
        .map_err(|e| format!("could not start {}: {e}", program.to_string_lossy()))?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

enum RemoteEditor {
    VsCode,
    Zed,
}

impl RemoteEditor {
    /// The remote support of the editor whose binary is `binary`.
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    fn of(binary: &str) -> Option<Self> {
        match binary {
            "code" | "cursor" => Some(Self::VsCode),
            "zed" | "zeditor" => Some(Self::Zed),
            _ => None,
        }
    }

    /// Arguments for the editor's CLI that open `target`, and `file` in it, on `ssh`'s host.
    fn args(self, ssh: &SshTarget, target: &Path, file: Option<&Path>) -> Vec<String> {
        let host = ssh.display();
        match self {
            RemoteEditor::VsCode => [
                "--remote".to_owned(),
                format!("ssh-remote+{host}"),
                target.display().to_string(),
            ]
            .into_iter()
            .chain(file.map(|f| f.display().to_string()))
            .collect(),
            RemoteEditor::Zed => std::iter::once(target)
                .chain(file)
                .map(|p| format!("ssh://{host}{}", p.display()))
                .collect(),
        }
    }
}

/// `ssh` arguments that open a login shell in `target` on `ssh`'s host.
fn ssh_args(ssh: &SshTarget, target: &str) -> Vec<String> {
    let mut args = vec![worki_isolation::os::tool("ssh"), "-t".to_owned()];
    if let Some(port) = ssh.port {
        args.extend(["-p".to_owned(), port.to_string()]);
    }
    if let Some(user) = &ssh.user {
        args.extend(["-l".to_owned(), user.clone()]);
    }
    args.extend([
        "--".to_owned(),
        ssh.host.clone(),
        format!(
            "cd {} && exec \"${{SHELL:-/bin/sh}}\" -l",
            shell_quote(target)
        ),
    ]);
    args
}

static ICONS: Mutex<BTreeMap<PathBuf, Option<String>>> = Mutex::new(BTreeMap::new());

/// The app's icon as a data URL, or `None` when worki can't find one. Cached for the process.
#[worki_macros::command]
pub async fn app_icon(app: PathBuf) -> Option<String> {
    if let Some(cached) = ICONS.lock().ok()?.get(&app) {
        return cached.clone();
    }
    let icon = worki_app::spawn_traced({
        let app = app.clone();
        move || platform::render_icon(&app)
    })
    .await
    .ok()
    .flatten();
    ICONS.lock().ok()?.insert(app, icon.clone());
    icon
}

#[cfg_attr(windows, expect(dead_code, reason = "no app icons on Windows yet"))]
fn data_url(mime: &str, bytes: &[u8]) -> String {
    use base64::Engine;
    format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    )
}

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use worki_core::openers;
use worki_isolation::ssh::{shell_quote, SshTarget};

use super::{data_url, ssh_args, RemoteEditor};
use worki_app::{err, CmdResult};

pub fn open_local(app: &Path, target: &Path, file: Option<&Path>) -> CmdResult<()> {
    let cli = file.and_then(|_| editor_cli(app));
    let mut open = Command::new(cli.as_deref().unwrap_or(Path::new("/usr/bin/open")));
    match (&cli, &file) {
        (Some(_), _) => open.arg(target).args(file),
        // A running JetBrains IDE only activates on `open -a app folder` when it already has a
        // project open; its own launcher hands the folder over as an argument instead.
        _ if is_jetbrains(app) => open
            .arg("-na")
            .arg(app)
            .arg("--args")
            .arg(target)
            .args(file),
        (None, Some(f)) if openers::app_name(app) == "Finder" => open.arg("-R").arg(f),
        _ => open.arg("-a").arg(app).arg(target).args(file),
    };
    let status = open.status().map_err(err)?;
    if !status.success() {
        return Err(format!(
            "could not open {} in {}",
            target.display(),
            openers::app_name(app)
        ));
    }
    Ok(())
}

fn is_jetbrains(app: &Path) -> bool {
    app.join("Contents/bin/idea.properties").exists()
}

fn vscode_cli(app: &Path) -> Option<PathBuf> {
    [
        "Contents/Resources/app/bin/code",
        "Contents/Resources/app/bin/cursor",
    ]
    .iter()
    .map(|p| app.join(p))
    .find(|p| p.is_file())
}

fn zed_cli(app: &Path) -> Option<PathBuf> {
    let cli = app.join("Contents/MacOS/cli");
    (cli.is_file() && openers::app_name(app).starts_with("Zed")).then_some(cli)
}

/// A CLI that opens a folder and a file in the same window, where `open -a` would split them.
fn editor_cli(app: &Path) -> Option<PathBuf> {
    vscode_cli(app).or_else(|| zed_cli(app))
}

pub fn open_remote(
    app: &Path,
    ssh: &SshTarget,
    target: &Path,
    file: Option<&Path>,
) -> CmdResult<()> {
    let name = openers::app_name(app);
    let host = ssh.display();
    let host = host.as_str();
    let target_str = target.to_string_lossy();
    let status = if let Some(cli) = vscode_cli(app) {
        Command::new(cli)
            .args(RemoteEditor::VsCode.args(ssh, target, file))
            .status()
    } else if let Some(cli) = zed_cli(app) {
        Command::new(cli)
            .args(RemoteEditor::Zed.args(ssh, target, file))
            .status()
    } else if matches!(name.as_str(), "Terminal" | "iTerm") {
        let script = write_ssh_script(ssh, &target_str).map_err(err)?;
        Command::new("/usr/bin/open")
            .arg("-a")
            .arg(app)
            .arg(&script)
            .status()
    } else {
        return Err(format!(
            "{name} can't open worktrees on {host}. Use VS Code, Cursor, Zed, Terminal or iTerm for remote projects."
        ));
    };
    if !status.map_err(err)?.success() {
        return Err(format!("could not open {target_str} on {host} in {name}"));
    }
    Ok(())
}

/// A self-deleting `.command` file that opens a login shell in `target` over SSH.
fn write_ssh_script(ssh: &SshTarget, target: &str) -> std::io::Result<PathBuf> {
    let script =
        std::env::temp_dir().join(format!("worki-{}.command", uuid::Uuid::new_v4().simple()));
    let ssh: Vec<String> = ssh_args(ssh, target)
        .iter()
        .map(|a| shell_quote(a))
        .collect();
    let body = format!("#!/bin/sh\nrm -f \"$0\"\nexec {}\n", ssh.join(" "));
    std::fs::write(&script, body)?;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700))?;
    Ok(script)
}

pub fn render_icon(app: &Path) -> Option<String> {
    let out = Command::new("/usr/bin/defaults")
        .arg("read")
        .arg(app.join("Contents/Info"))
        .arg("CFBundleIconFile")
        .output()
        .ok()?;
    let mut name = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    if name.is_empty() {
        return None;
    }
    if !name.ends_with(".icns") {
        name.push_str(".icns");
    }
    let icns = app.join("Contents/Resources").join(name);
    let png =
        std::env::temp_dir().join(format!("worki-icon-{}.png", uuid::Uuid::new_v4().simple()));
    let ok = Command::new("/usr/bin/sips")
        .args(["-s", "format", "png", "-Z", "64"])
        .arg(&icns)
        .arg("--out")
        .arg(&png)
        .output()
        .is_ok_and(|o| o.status.success());
    let bytes = ok.then(|| std::fs::read(&png).ok()).flatten();
    std::fs::remove_file(&png).ok();
    Some(data_url("image/png", &bytes?))
}

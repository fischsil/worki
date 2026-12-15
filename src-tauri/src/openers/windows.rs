use std::path::Path;
use std::process::Command;

use worki_core::openers;
use worki_isolation::ssh::SshTarget;

use super::{ssh_args, RemoteEditor};
use crate::CmdResult;

fn spawn(program: &Path, args: &[String], cwd: &Path) -> CmdResult<()> {
    let mut child = Command::new(program)
        .args(args)
        .current_dir(cwd)
        .spawn()
        .map_err(|e| format!("could not start {}: {e}", program.display()))?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

pub fn open_local(app: &Path, target: &Path, file: Option<&Path>) -> CmdResult<()> {
    let args = std::iter::once(target)
        .chain(file)
        .map(|p| p.to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    spawn(app, &args, target)
}

pub fn open_remote(
    app: &Path,
    ssh: &SshTarget,
    target: &Path,
    file: Option<&Path>,
) -> CmdResult<()> {
    let name = openers::app_name(app);
    let args = match name.to_ascii_lowercase().as_str() {
        "code" | "cursor" => RemoteEditor::VsCode.args(ssh, target, file),
        "zed" => RemoteEditor::Zed.args(ssh, target, file),
        "wt" => ssh_args(ssh, &target.to_string_lossy()),
        _ => {
            return Err(format!(
                "{name} can't open worktrees on {}. Use VS Code, Cursor, Zed or Windows Terminal for remote projects.",
                ssh.display()
            ))
        }
    };
    spawn(app, &args, &std::env::temp_dir())
}

/// Icons of `.exe` files and shortcuts come with the Windows port's Phase 1.
pub fn render_icon(_app: &Path) -> Option<String> {
    None
}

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

/// Windows Terminal starts in the worktree, File Explorer shows it, and editors open it with the
/// file in it.
pub fn open_local(app: &Path, target: &Path, file: Option<&Path>) -> CmdResult<()> {
    let target_arg = target.to_string_lossy().into_owned();
    let args = if openers::is_terminal(app) {
        vec!["-d".to_owned(), target_arg]
    } else if openers::app_name(app).eq_ignore_ascii_case("explorer") {
        vec![target_arg]
    } else {
        std::iter::once(target)
            .chain(file)
            .map(|p| p.to_string_lossy().into_owned())
            .collect()
    };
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
        _ if openers::is_terminal(app) => ssh_args(ssh, &target.to_string_lossy()),
        _ => {
            return Err(format!(
                "{name} can't open worktrees on {}. Use VS Code, Cursor, Zed or Windows Terminal for remote projects.",
                ssh.display()
            ))
        }
    };
    spawn(app, &args, &std::env::temp_dir())
}

/// Icons of `.exe` files come later in the Windows port.
pub fn render_icon(_app: &Path) -> Option<String> {
    None
}

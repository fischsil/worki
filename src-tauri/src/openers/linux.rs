use std::path::Path;
use std::process::Command;

use worki_core::openers::{data_dirs, DesktopEntry};
use worki_isolation::ssh::SshTarget;

use super::{data_url, ssh_args, RemoteEditor};
use crate::{err, CmdResult};

/// Known terminals: binary, working-folder flag (as `--flag=DIR`), and the arguments that put a
/// command after them.
const TERMINALS: &[(&str, &str, &[&str])] = &[
    ("ptyxis", "--working-directory", &["--"]),
    ("gnome-terminal", "--working-directory", &["--"]),
    ("kgx", "--working-directory", &["--"]),
    ("konsole", "--workdir", &["-e"]),
    ("xfce4-terminal", "--working-directory", &["-x"]),
    ("kitty", "--directory", &[]),
    ("alacritty", "--working-directory", &["-e"]),
    ("ghostty", "--working-directory", &["-e"]),
];

fn entry(app: &Path) -> CmdResult<DesktopEntry> {
    DesktopEntry::read(app).ok_or_else(|| format!("{} is not an app", app.display()))
}

fn binary(program: &[String]) -> Option<&str> {
    Path::new(program.first()?).file_name()?.to_str()
}

fn terminal(
    program: &[String],
) -> Option<&'static (&'static str, &'static str, &'static [&'static str])> {
    let binary = binary(program)?;
    TERMINALS.iter().find(|t| t.0 == binary)
}

/// Starts `argv` from `cwd` without waiting for the app to quit; a thread reaps it when it does.
fn spawn(argv: &[String], cwd: &Path) -> CmdResult<()> {
    let (program, args) = argv.split_first().ok_or("the app has no command")?;
    let mut child = Command::new(program)
        .args(args)
        .current_dir(cwd)
        .spawn()
        .map_err(|e| format!("could not start {program}: {e}"))?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

pub fn open_local(app: &Path, target: &Path, file: Option<&Path>) -> CmdResult<()> {
    let entry = entry(app)?;
    if entry.file_manager {
        if let Some(file) = file {
            return tauri_plugin_opener::reveal_item_in_dir(file).map_err(err);
        }
    }
    if !entry.terminal_emulator {
        let targets: Vec<&Path> = std::iter::once(target).chain(file).collect();
        return spawn(&entry.command(app, &targets), target);
    }
    let mut argv = entry.program();
    if let Some((_, cwd, _)) = terminal(&argv) {
        argv.push(format!("{cwd}={}", target.display()));
    }
    spawn(&argv, target)
}

pub fn open_remote(
    app: &Path,
    ssh: &SshTarget,
    target: &Path,
    file: Option<&Path>,
) -> CmdResult<()> {
    let entry = entry(app)?;
    let program = entry.program();
    let mut argv = program.clone();
    match binary(&program) {
        Some("code" | "cursor") => argv.extend(RemoteEditor::VsCode.args(ssh, target, file)),
        Some("zed" | "zeditor") => argv.extend(RemoteEditor::Zed.args(ssh, target, file)),
        _ => {
            let Some((_, _, run)) = terminal(&program).filter(|_| entry.terminal_emulator) else {
                return Err(format!(
                    "{} can't open worktrees on {}. Use VS Code, Cursor, Zed or a terminal for remote projects.",
                    entry.name,
                    ssh.display()
                ));
            };
            argv.extend(run.iter().map(|a| a.to_string()));
            argv.extend(ssh_args(ssh, &target.to_string_lossy()));
        }
    }
    spawn(&argv, &std::env::temp_dir())
}

/// The entry's icon from the icon theme folders or `/usr/share/pixmaps`, as PNG or SVG.
pub fn render_icon(app: &Path) -> Option<String> {
    let icon = DesktopEntry::read(app)?.icon?;
    let file = if icon.starts_with('/') {
        Some(icon.into())
    } else {
        icon_file(&icon)
    }?;
    let mime = match file.extension()?.to_str()? {
        "svg" => "image/svg+xml",
        "png" => "image/png",
        _ => return None,
    };
    Some(data_url(mime, &std::fs::read(file).ok()?))
}

fn icon_file(name: &str) -> Option<std::path::PathBuf> {
    const SIZES: &[&str] = &["scalable", "256x256", "128x128", "96x96", "64x64", "48x48"];
    let dirs = data_dirs();
    let themed = dirs.iter().flat_map(|d| {
        SIZES
            .iter()
            .map(move |size| d.join("icons/hicolor").join(size).join("apps"))
    });
    themed
        .chain(dirs.iter().map(|d| d.join("pixmaps")))
        .flat_map(|dir| ["svg", "png"].map(|ext| dir.join(format!("{name}.{ext}"))))
        .find(|p| p.is_file())
}

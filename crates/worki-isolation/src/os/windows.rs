use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use super::{msys, Mode};
use crate::Check;

pub const AGENT_LOGIN_IN_FILE: bool = true;
pub const USER_ISOLATION: bool = false;
pub const APPLE_CONTAINERS: bool = false;
/// sbx mounts folders at their host path, which a Linux sandbox can't hold for `C:\…`.
pub const DOCKER_SANDBOXES: bool = false;
pub const CAN_COPY: bool = true;
pub const DOCKER_SLOW_NETWORK_HINT: Option<&str> = None;
pub const PROGRAM_DIRS: &[&str] = &[];
pub const TAR_ARGS: &[&str] = &[];
pub const ENGINES_IN_VM: bool = true;
pub const INSTALL_PODMAN: &str =
    "Install Podman: https://podman.io (e.g. `winget install RedHat.Podman`)";

/// Git Bash, which worki's shell code runs in on Windows: the one of the `git` on `PATH`, else
/// a machine or user install of Git for Windows. Never `bash` from `PATH`, which can be WSL's.
fn git_bash() -> Option<&'static Path> {
    static FOUND: OnceLock<Option<PathBuf>> = OnceLock::new();
    FOUND.get_or_init(find_git_bash).as_deref()
}

fn find_git_bash() -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut gits = Vec::new();
    for dir in std::env::split_paths(&path) {
        if dir.join("git.exe").is_file() {
            gits.extend(dir.ancestors().skip(1).take(2).map(Path::to_path_buf));
        }
    }
    for (var, sub) in [("ProgramFiles", ""), ("LOCALAPPDATA", "Programs")] {
        if let Some(root) = std::env::var_os(var) {
            gits.push(PathBuf::from(root).join(sub).join("Git"));
        }
    }
    gits.into_iter()
        .map(|git| git.join(r"bin\bash.exe"))
        .find(|bash| bash.is_file())
}

fn git_root() -> Option<&'static Path> {
    git_bash()?.parent()?.parent()
}

/// Git Bash and the programs next to it in `usr\bin` are Cygwin programs, which read a Windows
/// command line by other rules than native ones.
fn is_cygwin(program: &str) -> bool {
    let program = Path::new(program);
    git_bash() == Some(program)
        || git_root().is_some_and(|git| program.starts_with(git.join(r"usr\bin")))
}

pub fn command<S: AsRef<OsStr>>(
    program: &str,
    args: impl IntoIterator<Item = S>,
) -> std::process::Command {
    use std::os::windows::process::CommandExt;
    let mut cmd = std::process::Command::new(program);
    let cygwin = is_cygwin(program);
    for arg in args {
        match cygwin {
            true => cmd.raw_arg(msys::quote(&arg.as_ref().to_string_lossy())),
            false => cmd.arg(arg),
        };
    }
    cmd
}

pub fn args_for<S: AsRef<OsStr>>(
    program: &str,
    args: impl IntoIterator<Item = S>,
) -> Vec<OsString> {
    let args = args.into_iter().map(|a| a.as_ref().to_owned());
    if !is_cygwin(program) {
        return args.collect();
    }
    args.map(|a| msys::command_line_arg(&a.to_string_lossy()).into())
        .collect()
}

pub fn user_shell() -> String {
    sh()
}

/// Git Bash keeps the `PATH` it gets from Windows.
pub fn login_path() -> Option<String> {
    None
}

pub fn sh() -> String {
    git_bash()
        .unwrap_or(Path::new("bash.exe"))
        .to_string_lossy()
        .into_owned()
}

/// Opens `path` for reading, or the link itself when it's one.
pub fn open_no_link(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

/// A program of Git for Windows, which brings the Unix tools worki runs (`ssh`, `tar`, `id`,
/// `curl`); else `name`, found on `PATH`.
pub fn tool(name: &str) -> String {
    git_root()
        .into_iter()
        .flat_map(|git| [git.join(r"usr\bin"), git.join(r"mingw64\bin")])
        .map(|dir| dir.join(format!("{name}.exe")))
        .find(|exe| exe.is_file())
        .map_or_else(|| name.to_owned(), |exe| exe.to_string_lossy().into_owned())
}

pub fn shell_path(path: &Path) -> String {
    msys::to_msys(&path.to_string_lossy())
}

pub fn native_path(shell: &str) -> String {
    msys::from_msys(shell)
}

/// A container's shell has no `cygpath` and needs none.
pub fn native_path_word(var: &str) -> String {
    format!("\"$(cygpath -m \"${var}\" 2>/dev/null || printf %s \"${var}\")\"")
}

pub fn checks() -> Vec<Check> {
    vec![Check::new(
        "git-bash",
        git_bash().is_some(),
        "Git Bash is installed",
        "Git Bash is missing",
    )
    .detail("worki runs agents and their hooks through the Git Bash of Git for Windows. Install it from https://git-scm.com/download/win, then restart worki.")]
}

/// Files in your profile are already only yours, and Windows has no executable bit.
pub fn set_mode(_path: &Path, _mode: Mode) -> std::io::Result<()> {
    Ok(())
}

/// A junction for a folder, which needs no Developer Mode. A file gets a symbolic link where
/// Developer Mode allows one, else a hard link, which a file replaced by renaming leaves behind.
pub fn link(target: &Path, link: &Path) -> std::io::Result<()> {
    if target.is_dir() {
        junction::create(target, link)
    } else {
        std::os::windows::fs::symlink_file(target, link)
            .or_else(|_| std::fs::hard_link(target, link))
    }
}

/// Removes a link made by [`link`]; a junction is removed as a folder, without what's in it.
pub fn unlink(link: &Path) -> std::io::Result<()> {
    use std::os::windows::fs::FileTypeExt;
    if std::fs::symlink_metadata(link)?
        .file_type()
        .is_symlink_dir()
    {
        std::fs::remove_dir(link)
    } else {
        std::fs::remove_file(link)
    }
}

pub fn move_to_trash(path: &std::path::Path) -> anyhow::Result<()> {
    Ok(trash::delete(path)?)
}

pub fn copy_to_clipboard(text: &str) -> anyhow::Result<()> {
    let mut copy = super::command("clip", [""; 0]);
    let out = crate::run_with_stdin(&mut copy, Some(text.as_bytes()))?;
    crate::check_output(out, "copying").map(drop)
}

pub fn log_dir(id: &str) -> std::path::PathBuf {
    dirs::data_local_dir()
        .unwrap_or_default()
        .join(id)
        .join("logs")
}

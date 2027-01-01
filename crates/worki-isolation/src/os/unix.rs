use std::ffi::{OsStr, OsString};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use super::Mode;
use crate::trace::Traced;

/// The human's login shell, for commands that must find what their own terminal finds.
pub fn user_shell() -> String {
    std::env::var("SHELL")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| super::platform::DEFAULT_SHELL.into())
}

/// The `PATH` of the human's own terminal. An app started from the Dock gets only the system's,
/// and a login shell that isn't interactive skips the rc files that often extend it.
pub fn login_path() -> Option<String> {
    static PATH: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    PATH.get_or_init(|| {
        let out = command(&user_shell(), ["-l", "-i", "-c", "echo; printenv PATH"])
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .traced()
            .output()
            .ok()?;
        crate::command_path(&out)
    })
    .clone()
}

/// `program` with `args`, which it reads back unchanged.
pub fn command<S: AsRef<OsStr>>(
    program: &str,
    args: impl IntoIterator<Item = S>,
) -> std::process::Command {
    let mut cmd = std::process::Command::new(program);
    cmd.args(args);
    cmd
}

/// `args` as `program` must get them from portable-pty to read them back unchanged.
pub fn args_for<S: AsRef<OsStr>>(
    _program: &str,
    args: impl IntoIterator<Item = S>,
) -> Vec<OsString> {
    args.into_iter().map(|a| a.as_ref().to_owned()).collect()
}

/// The POSIX shell worki's own scripts run in.
pub fn sh() -> String {
    "/bin/sh".into()
}

pub fn set_mode(path: &Path, mode: Mode) -> std::io::Result<()> {
    let bits = match mode {
        Mode::Private if path.is_dir() => 0o700,
        Mode::Private => 0o600,
        Mode::PrivateExecutable => 0o700,
        Mode::Executable => 0o755,
    };
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(bits))
}

/// Removes a link made by [`link`].
pub fn unlink(link: &Path) -> std::io::Result<()> {
    std::fs::remove_file(link)
}

/// Opens `path` for reading; fails on a link, and never waits for a pipe's other end.
pub fn open_no_link(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
}

/// A system program, by its fixed path rather than through `PATH`.
pub fn tool(name: &str) -> String {
    format!("/usr/bin/{name}")
}

pub fn shell_path(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

pub fn native_path(shell: &str) -> String {
    shell.to_owned()
}

pub fn native_path_word(var: &str) -> String {
    format!("\"${var}\"")
}

pub fn checks() -> Vec<crate::Check> {
    Vec::new()
}

/// Makes `link` point at `target`, a file or a folder.
pub fn link(target: &Path, link: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bits(path: &Path) -> u32 {
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn modes_set_the_expected_bits() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("f");
        std::fs::write(&file, "").unwrap();
        for (mode, want) in [
            (Mode::Private, 0o600),
            (Mode::PrivateExecutable, 0o700),
            (Mode::Executable, 0o755),
        ] {
            set_mode(&file, mode).unwrap();
            assert_eq!(bits(&file), want);
        }
        set_mode(dir.path(), Mode::Private).unwrap();
        assert_eq!(bits(dir.path()), 0o700);
    }
}

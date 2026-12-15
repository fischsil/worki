use std::path::{Path, PathBuf};

use super::Mode;

pub const AGENT_LOGIN_IN_FILE: bool = true;
pub const USER_ISOLATION: bool = false;
pub const APPLE_CONTAINERS: bool = false;
pub const ENGINES_IN_VM: bool = true;
pub const INSTALL_PODMAN: &str =
    "Install Podman: https://podman.io (e.g. `winget install RedHat.Podman`)";

/// Git Bash, which worki's shell code runs in on Windows (see docs/plans/windows-native.md).
fn git_bash() -> PathBuf {
    std::env::var_os("ProgramFiles")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"))
        .join(r"Git\bin\bash.exe")
}

pub fn user_shell() -> String {
    git_bash().to_string_lossy().into_owned()
}

pub fn sh() -> String {
    git_bash().to_string_lossy().into_owned()
}

/// Files in your profile are already only yours, and Windows has no executable bit.
pub fn set_mode(_path: &Path, _mode: Mode) -> std::io::Result<()> {
    Ok(())
}

pub fn link(target: &Path, link: &Path) -> std::io::Result<()> {
    if target.is_dir() {
        std::os::windows::fs::symlink_dir(target, link)
    } else {
        std::os::windows::fs::symlink_file(target, link)
    }
}

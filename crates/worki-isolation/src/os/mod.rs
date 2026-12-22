//! What differs between the operating systems worki runs on: shells, file modes, links, and
//! the facts callers branch on instead of on the OS itself:
//!
//! - `AGENT_LOGIN_IN_FILE`: agents keep their login in a file, not in the OS's credential store,
//!   so a sign-in can run on the host instead of in a throwaway container.
//! - `APPLE_CONTAINERS`: Apple's `container` tool can run here.
//! - `DOCKER_SANDBOXES`: Docker Sandboxes (`sbx`) can run here.
//! - `ENGINES_IN_VM`: Docker and Podman run in a VM (Docker Desktop, `podman machine`), not on
//!   this computer's own kernel.
//! - `INSTALL_PODMAN`: how to install Podman here.
//! - `USER_ISOLATION`: agents can run as a separate user of this computer.

#[cfg(any(windows, test))]
mod msys;
#[cfg_attr(target_os = "macos", path = "macos.rs")]
#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(windows, path = "windows.rs")]
mod platform;
#[cfg(unix)]
mod unix;
#[cfg(windows)]
use platform as shared;
#[cfg(unix)]
use unix as shared;

pub use platform::{
    move_to_trash, AGENT_LOGIN_IN_FILE, APPLE_CONTAINERS, DOCKER_SANDBOXES, ENGINES_IN_VM,
    INSTALL_PODMAN, USER_ISOLATION,
};
pub use shared::{
    args_for, checks, command, link, login_path, native_path, set_mode, sh, shell_path, tool,
    unlink, user_shell,
};

/// `path` in Git Bash spelling, quoted for a shell script.
pub fn quoted_path(path: &std::path::Path) -> String {
    crate::ssh::shell_quote(&shell_path(path))
}

/// `sh -c script`, through [`command`].
pub fn sh_c(script: &str) -> std::process::Command {
    command(&sh(), ["-c", script])
}

/// Who may use a file or folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Only you: read and write a file, open a folder.
    Private,
    /// Only you, and you may run it.
    PrivateExecutable,
    /// Everyone may read and run it, only you may change it.
    Executable,
}

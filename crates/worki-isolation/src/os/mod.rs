//! What differs between the operating systems worki runs on: shells, file modes, links, and
//! the facts callers branch on instead of on the OS itself:
//!
//! - `AGENT_LOGIN_IN_FILE`: agents keep their login in a file, not in the OS's credential store,
//!   so a sign-in can run on the host instead of in a throwaway container.
//! - `APPLE_CONTAINERS`: Apple's `container` tool can run here.
//! - `ENGINES_IN_VM`: Docker and Podman run in a VM (Docker Desktop, `podman machine`), not on
//!   this computer's own kernel.
//! - `INSTALL_PODMAN`: how to install Podman here.

#[cfg_attr(target_os = "macos", path = "macos.rs")]
#[cfg_attr(target_os = "linux", path = "linux.rs")]
mod platform;
#[cfg(unix)]
mod unix;

pub use platform::{AGENT_LOGIN_IN_FILE, APPLE_CONTAINERS, ENGINES_IN_VM, INSTALL_PODMAN};
#[cfg(unix)]
pub use unix::{link, set_mode, user_shell, SH};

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

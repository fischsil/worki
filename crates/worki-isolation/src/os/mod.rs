//! What differs between the operating systems worki runs on: shells, file modes, links, and the
//! facts in [`facts`].
//! Every other module asks here instead of using `std::os::*` or fixed paths like `/bin/sh`.

#[cfg_attr(target_os = "macos", path = "macos.rs")]
#[cfg_attr(target_os = "linux", path = "linux.rs")]
mod platform;
#[cfg(unix)]
mod unix;

pub use platform::{link, set_mode, sh, user_shell};

/// Facts about this OS that callers branch on, instead of on the OS itself.
pub mod facts {
    /// Whether agents keep their login in a file, not in the OS's credential store, so a sign-in
    /// can run on the host instead of in a throwaway container.
    pub use super::platform::AGENT_LOGIN_IN_FILE;
    /// Whether Apple's `container` tool can run here.
    pub use super::platform::APPLE_CONTAINERS;
    /// Whether Docker and Podman run in a VM (Docker Desktop, `podman machine`) rather than on
    /// this computer's own kernel.
    pub use super::platform::ENGINES_IN_VM;
    /// How to install Podman here.
    pub use super::platform::INSTALL_PODMAN;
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

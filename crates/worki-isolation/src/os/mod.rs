//! What differs between the operating systems worki runs on: shells, file modes and links.
//! Every other module asks here instead of using `std::os::*` or fixed paths like `/bin/sh`.

#[cfg_attr(unix, path = "unix.rs")]
mod platform;

pub use platform::{link, set_mode, sh, user_shell};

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

use std::path::PathBuf;

pub use super::unix::{link, set_mode, sh};

pub const APPLE_CONTAINERS: bool = false;
pub const ENGINES_IN_VM: bool = false;
pub const AGENT_LOGIN_IN_FILE: bool = true;
pub const INSTALL_PODMAN: &str =
    "Install Podman: https://podman.io (e.g. `sudo apt install podman`)";

pub fn user_shell() -> PathBuf {
    super::unix::user_shell_or("/bin/sh")
}

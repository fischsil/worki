use std::path::PathBuf;

pub use super::unix::{link, set_mode, sh};

pub const APPLE_CONTAINERS: bool = true;
pub const ENGINES_IN_VM: bool = true;
pub const AGENT_LOGIN_IN_FILE: bool = false;
pub const INSTALL_PODMAN: &str = "Install Podman: https://podman.io (e.g. `brew install podman`)";

pub fn user_shell() -> PathBuf {
    super::unix::user_shell_or("/bin/zsh")
}

pub const DEFAULT_SHELL: &str = "/bin/sh";

pub const AGENT_LOGIN_IN_FILE: bool = true;
pub const USER_ISOLATION: bool = true;
pub const APPLE_CONTAINERS: bool = false;
pub const DOCKER_SANDBOXES: bool = true;
pub const ENGINES_IN_VM: bool = false;
pub const INSTALL_PODMAN: &str =
    "Install Podman: https://podman.io (e.g. `sudo apt install podman`)";

pub fn move_to_trash(path: &std::path::Path) -> anyhow::Result<()> {
    Ok(trash::delete(path)?)
}

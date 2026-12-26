pub const DEFAULT_SHELL: &str = "/bin/sh";

pub const AGENT_LOGIN_IN_FILE: bool = true;
pub const USER_ISOLATION: bool = true;
pub const APPLE_CONTAINERS: bool = false;
pub const DOCKER_SANDBOXES: bool = true;
/// No clipboard tool comes with every desktop.
pub const CAN_COPY: bool = false;
pub const DOCKER_SLOW_NETWORK_HINT: Option<&str> = None;
pub const PROGRAM_DIRS: &[&str] = &["/usr/local/bin", "/usr/bin"];
pub const TAR_ARGS: &[&str] = &[];
pub const ENGINES_IN_VM: bool = false;
pub const INSTALL_PODMAN: &str =
    "Install Podman: https://podman.io (e.g. `sudo apt install podman`)";

pub fn move_to_trash(path: &std::path::Path) -> anyhow::Result<()> {
    Ok(trash::delete(path)?)
}

pub fn copy_to_clipboard(_text: &str) -> anyhow::Result<()> {
    anyhow::bail!("worki can't write to the clipboard on Linux")
}

pub fn log_dir(id: &str) -> std::path::PathBuf {
    dirs::data_local_dir()
        .unwrap_or_default()
        .join(id)
        .join("logs")
}

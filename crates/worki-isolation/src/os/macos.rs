use std::path::Path;

use trash::macos::{DeleteMethod, TrashContextExtMacos};

pub const DEFAULT_SHELL: &str = "/bin/zsh";

pub const AGENT_LOGIN_IN_FILE: bool = false;
pub const USER_ISOLATION: bool = true;
pub const APPLE_CONTAINERS: bool = true;
pub const DOCKER_SANDBOXES: bool = true;
pub const CAN_COPY: bool = true;
pub const DOCKER_SLOW_NETWORK_HINT: Option<&str> = Some("Docker Desktop is probably waiting on your Mac's automatic proxy discovery: in Docker Desktop → Settings → Resources → Proxies, turn on Manual proxy configuration and leave the fields empty.");
pub const PROGRAM_DIRS: &[&str] = &["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"];
pub const TAR_ARGS: &[&str] = &["--no-mac-metadata", "--no-fflags"];
pub const ENGINES_IN_VM: bool = true;
pub const INSTALL_PODMAN: &str = "Install Podman: https://podman.io (e.g. `brew install podman`)";

/// Through `NSFileManager`: the crate's default scripts Finder, which needs the user's consent.
pub fn move_to_trash(path: &Path) -> anyhow::Result<()> {
    let mut context = trash::TrashContext::default();
    context.set_delete_method(DeleteMethod::NsFileManager);
    Ok(context.delete(path)?)
}

pub fn copy_to_clipboard(text: &str) -> anyhow::Result<()> {
    let mut copy = super::command("/usr/bin/pbcopy", [""; 0]);
    let out = crate::run_with_stdin(&mut copy, Some(text.as_bytes()))?;
    crate::check_output(out, "copying").map(drop)
}

pub fn log_dir(id: &str) -> std::path::PathBuf {
    dirs::home_dir()
        .unwrap_or_default()
        .join("Library/Logs")
        .join(id)
}

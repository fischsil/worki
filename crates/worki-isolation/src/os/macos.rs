use std::path::Path;

use trash::macos::{DeleteMethod, TrashContextExtMacos};

pub const DEFAULT_SHELL: &str = "/bin/zsh";

pub const AGENT_LOGIN_IN_FILE: bool = false;
pub const USER_ISOLATION: bool = true;
pub const APPLE_CONTAINERS: bool = true;
pub const DOCKER_SANDBOXES: bool = true;
pub const ENGINES_IN_VM: bool = true;
pub const INSTALL_PODMAN: &str = "Install Podman: https://podman.io (e.g. `brew install podman`)";

/// Through `NSFileManager`: the crate's default scripts Finder, which needs the user's consent.
pub fn move_to_trash(path: &Path) -> anyhow::Result<()> {
    let mut context = trash::TrashContext::default();
    context.set_delete_method(DeleteMethod::NsFileManager);
    Ok(context.delete(path)?)
}

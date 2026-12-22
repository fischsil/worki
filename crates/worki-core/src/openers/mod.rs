//! Apps a worktree can be opened in ("Open in VS Code", "Open in IntelliJ IDEA", …).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OpenerApp {
    pub id: String,
    pub name: String,
    /// Path of the `.app` bundle on macOS, of the `.desktop` file elsewhere.
    pub path: PathBuf,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OpenerSettings {
    pub apps: Vec<OpenerApp>,
    pub default_app: Option<String>,
    #[serde(default)]
    pub project_defaults: BTreeMap<String, String>,
}

fn slug(name: &str) -> String {
    name.to_ascii_lowercase()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect()
}

#[cfg_attr(target_os = "macos", path = "macos.rs")]
#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(windows, path = "windows.rs")]
mod platform;
pub use platform::{app_name, detect_installed, is_app, is_terminal};
#[cfg(target_os = "linux")]
pub use platform::{data_dirs, DesktopEntry};

pub fn app_from_path(path: &Path) -> OpenerApp {
    let name = app_name(path);
    OpenerApp {
        id: format!("{}-{}", slug(&name), uuid::Uuid::new_v4().simple()),
        name,
        path: path.into(),
    }
}

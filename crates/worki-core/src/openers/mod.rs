//! Apps a worktree can be opened in ("Open in VS Code", "Open in IntelliJ IDEA", …).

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
}

fn slug(name: &str) -> String {
    name.to_ascii_lowercase()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect()
}

#[cfg(not(target_os = "macos"))]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(target_os = "macos"))]
use linux as platform;
#[cfg(not(target_os = "macos"))]
pub use linux::{data_dirs, DesktopEntry};
#[cfg(target_os = "macos")]
use macos as platform;
pub use platform::{app_name, detect_installed, is_app, is_terminal};

pub fn app_from_path(path: &Path) -> OpenerApp {
    let name = app_name(path);
    OpenerApp {
        id: format!("{}-{}", slug(&name), uuid::Uuid::new_v4().simple()),
        name,
        path: path.into(),
    }
}

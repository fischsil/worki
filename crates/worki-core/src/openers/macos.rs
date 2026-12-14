use std::path::{Path, PathBuf};

use super::{slug, OpenerApp};

/// Well-known apps, by display name and bundle names to look for (first found wins).
const KNOWN: &[(&str, &[&str])] = &[
    ("VS Code", &["Visual Studio Code.app"]),
    ("Cursor", &["Cursor.app"]),
    ("Zed", &["Zed.app"]),
    (
        "IntelliJ IDEA",
        &[
            "IntelliJ IDEA.app",
            "IntelliJ IDEA Ultimate.app",
            "IntelliJ IDEA CE.app",
        ],
    ),
    ("WebStorm", &["WebStorm.app"]),
    (
        "PyCharm",
        &[
            "PyCharm.app",
            "PyCharm Professional Edition.app",
            "PyCharm CE.app",
        ],
    ),
    ("RustRover", &["RustRover.app"]),
    ("GoLand", &["GoLand.app"]),
    ("Android Studio", &["Android Studio.app"]),
    ("Xcode", &["Xcode.app"]),
    ("Terminal", &["Terminal.app"]),
    ("iTerm", &["iTerm.app"]),
    ("Ghostty", &["Ghostty.app"]),
    ("Warp", &["Warp.app"]),
    ("Finder", &["Finder.app"]),
];

fn search_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![PathBuf::from("/Applications")];
    if let Some(home) = dirs::home_dir() {
        dirs.push(home.join("Applications"));
        // JetBrains Toolbox installs here.
        dirs.push(home.join("Applications/JetBrains Toolbox"));
    }
    dirs.extend(
        [
            "/System/Applications",
            "/System/Applications/Utilities",
            "/System/Library/CoreServices",
        ]
        .into_iter()
        .map(PathBuf::from),
    );
    dirs
}

/// Installed well-known apps, in the order of [`KNOWN`].
pub fn detect_installed() -> Vec<OpenerApp> {
    detect_in(&search_dirs())
}

fn detect_in(dirs: &[PathBuf]) -> Vec<OpenerApp> {
    KNOWN
        .iter()
        .filter_map(|(name, bundles)| {
            let path = bundles
                .iter()
                .flat_map(|b| dirs.iter().map(move |d| d.join(b)))
                .find(|p| p.is_dir())?;
            Some(OpenerApp {
                id: slug(name),
                name: (*name).into(),
                path,
            })
        })
        .collect()
}

/// Display name for a user-picked bundle: `/Applications/Sublime Text.app` → `Sublime Text`.
pub fn app_name(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "App".into())
}

/// Terminals run a file they are handed instead of showing it.
pub fn is_terminal(path: &Path) -> bool {
    matches!(
        app_name(path).as_str(),
        "Terminal" | "iTerm" | "Ghostty" | "Warp" | "Alacritty" | "kitty" | "WezTerm" | "Hyper"
    )
}

/// Whether `path` is an app bundle.
pub fn is_app(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "app") && path.is_dir()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::openers::app_from_path;

    #[test]
    fn detects_apps_in_given_folders() {
        let dir = tempfile::tempdir().unwrap();
        for b in [
            "Visual Studio Code.app",
            "IntelliJ IDEA CE.app",
            "Finder.app",
        ] {
            std::fs::create_dir(dir.path().join(b)).unwrap();
        }
        let apps = detect_in(&[dir.path().to_path_buf()]);
        let names: Vec<_> = apps.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["VS Code", "IntelliJ IDEA", "Finder"]);
        assert!(apps[1].path.ends_with("IntelliJ IDEA CE.app"));
        assert_eq!(apps[0].id, "vscode");
    }

    #[test]
    fn names_picked_bundles() {
        let app = app_from_path(Path::new("/Applications/Sublime Text.app"));
        assert_eq!(app.name, "Sublime Text");
        assert!(app.id.starts_with("sublimetext-"));
    }
}

//! Apps are `.exe` files, found in their usual install folders.

use std::path::{Path, PathBuf};

use super::{slug, OpenerApp};

/// Well-known apps: name, and paths below the folder an environment variable names.
const KNOWN: &[(&str, &[(&str, &str)])] = &[
    (
        "VS Code",
        &[
            ("LOCALAPPDATA", r"Programs\Microsoft VS Code\Code.exe"),
            ("ProgramFiles", r"Microsoft VS Code\Code.exe"),
        ],
    ),
    ("Cursor", &[("LOCALAPPDATA", r"Programs\cursor\Cursor.exe")]),
    ("Zed", &[("LOCALAPPDATA", r"Programs\Zed\Zed.exe")]),
    (
        "Windows Terminal",
        &[("LOCALAPPDATA", r"Microsoft\WindowsApps\wt.exe")],
    ),
    ("File Explorer", &[("SystemRoot", "explorer.exe")]),
];

/// Installed well-known apps, in the order of [`KNOWN`].
pub fn detect_installed() -> Vec<OpenerApp> {
    KNOWN
        .iter()
        .filter_map(|(name, places)| {
            let path = places
                .iter()
                .filter_map(|(var, rel)| Some(PathBuf::from(std::env::var_os(var)?).join(rel)))
                .find(|p| p.is_file())?;
            Some(OpenerApp {
                id: slug(name),
                name: (*name).into(),
                path,
            })
        })
        .collect()
}

/// The file name without `.exe`.
pub fn app_name(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "App".into())
}

pub fn is_terminal(path: &Path) -> bool {
    app_name(path).eq_ignore_ascii_case("wt")
}

pub fn is_app(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
}

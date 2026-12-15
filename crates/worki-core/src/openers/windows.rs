//! Apps are `.exe` files or Start-menu shortcuts. Finding installed apps comes with the Windows
//! port's Phase 1.

use std::path::Path;

use super::OpenerApp;

pub fn detect_installed() -> Vec<OpenerApp> {
    Vec::new()
}

/// The file name without `.exe` or `.lnk`.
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
        .is_some_and(|e| e.eq_ignore_ascii_case("exe") || e.eq_ignore_ascii_case("lnk"))
}

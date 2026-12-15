use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use super::Mode;

/// `$SHELL`, or `default` when it isn't set.
pub fn user_shell_or(default: &str) -> PathBuf {
    std::env::var_os("SHELL")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| default.into())
}

/// The POSIX shell worki's own scripts run in.
pub fn sh() -> PathBuf {
    "/bin/sh".into()
}

pub fn set_mode(path: &Path, mode: Mode) -> std::io::Result<()> {
    let bits = match mode {
        Mode::Private if path.is_dir() => 0o700,
        Mode::Private => 0o600,
        Mode::PrivateExecutable => 0o700,
        Mode::Executable => 0o755,
    };
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(bits))
}

/// Makes `link` point at `target`, a file or a folder.
pub fn link(target: &Path, link: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bits(path: &Path) -> u32 {
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn modes_set_the_expected_bits() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("f");
        std::fs::write(&file, "").unwrap();
        for (mode, want) in [
            (Mode::Private, 0o600),
            (Mode::PrivateExecutable, 0o700),
            (Mode::Executable, 0o755),
        ] {
            set_mode(&file, mode).unwrap();
            assert_eq!(bits(&file), want);
        }
        set_mode(dir.path(), Mode::Private).unwrap();
        assert_eq!(bits(dir.path()), 0o700);
    }
}

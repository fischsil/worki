//! Paths in Git Bash's spelling: `C:\x\y` is `/c/x/y` there.

/// `C:\x\y` as Git Bash writes it, `/c/x/y`. Other paths only get forward slashes.
pub fn to_msys(native: &str) -> String {
    let slashed = native.replace('\\', "/");
    match slashed.as_bytes() {
        [drive, b':', rest @ ..] if drive.is_ascii_alphabetic() => {
            let rest = std::str::from_utf8(rest).unwrap_or_default();
            format!("/{}{}", (*drive as char).to_ascii_lowercase(), rest)
        }
        _ => slashed,
    }
}

/// `/c/x/y` as Windows writes it, `C:\x\y`. Other paths are left as they are.
pub fn from_msys(msys: &str) -> String {
    let mut parts = msys.splitn(3, '/');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(""), Some(drive), rest)
            if drive.len() == 1 && drive.as_bytes()[0].is_ascii_alphabetic() =>
        {
            let rest = rest.unwrap_or_default().replace('/', "\\");
            format!("{}:\\{rest}", drive.to_ascii_uppercase())
        }
        _ => msys.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drive_paths_change_spelling_both_ways() {
        for (native, msys) in [
            (r"C:\Users\me\repo", "/c/Users/me/repo"),
            (r"D:\", "/d/"),
            (r"C:\Program Files\Git", "/c/Program Files/Git"),
        ] {
            assert_eq!(to_msys(native), msys);
            assert_eq!(from_msys(msys), native);
        }
        assert_eq!(from_msys("/d"), r"D:\");
    }

    #[test]
    fn other_paths_stay() {
        assert_eq!(to_msys("relative\\dir"), "relative/dir");
        assert_eq!(from_msys("/usr/bin/git"), "/usr/bin/git");
        assert_eq!(from_msys("/cygdrive"), "/cygdrive");
    }
}

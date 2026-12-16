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

/// `arg` as Git Bash reads it back unchanged from a Windows command line: in double quotes, where
/// Cygwin takes `\\` and `\"` as escapes and every other character as it is.
pub fn quote(arg: &str) -> String {
    format!("\"{}\"", arg.replace('\\', "\\\\").replace('"', "\\\""))
}

/// `arg` such that Git Bash reads it back unchanged from a command line that portable-pty quotes
/// by the native rules. Inside quotes Cygwin also turns `\\` into `\`, which those rules leave as
/// it is, so each backslash run not followed by `"` or the end is doubled. portable-pty passes an
/// argument without these characters unquoted, where Cygwin expands `*`, `{a,b}` and quotes.
pub fn command_line_arg(arg: &str) -> String {
    if !arg.contains([' ', '\t', '\n', '\x0b', '"']) {
        return arg.to_owned();
    }
    let mut out = String::with_capacity(arg.len() + 8);
    let mut run = 0;
    for c in arg.chars() {
        if c == '\\' {
            run += 1;
            continue;
        }
        let n = if c == '"' { run } else { run * 2 };
        out.extend(std::iter::repeat_n('\\', n));
        out.push(c);
        run = 0;
    }
    out.extend(std::iter::repeat_n('\\', run));
    out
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

    #[test]
    fn quotes_by_cygwin_rules() {
        assert_eq!(quote(r#"{"a":"b\c"}"#), r#""{\"a\":\"b\\c\"}""#);
        assert_eq!(quote(""), r#""""#);
    }

    #[test]
    fn doubles_backslashes_that_quoting_would_halve() {
        assert_eq!(command_line_arg(r"a\\b"), r"a\\b");
        assert_eq!(command_line_arg(r"printf '\\033' x"), r"printf '\\\\033' x");
        assert_eq!(command_line_arg(r#"say \"hi\" \\"#), r#"say \"hi\" \\"#);
        assert_eq!(command_line_arg(r"a b\"), r"a b\");
        assert_eq!(command_line_arg(r#"x\\"y""#), r#"x\\"y""#);
        assert_eq!(command_line_arg("x\\\\\ny"), "x\\\\\\\\\ny");
    }
}

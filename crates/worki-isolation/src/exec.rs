use crate::*;

/// Paths handed to backends must stay inside the home they are resolved against.
pub fn ensure_relative(path: &Path) -> anyhow::Result<()> {
    if path.components().all(|c| matches!(c, Component::Normal(_))) && !path.as_os_str().is_empty()
    {
        Ok(())
    } else {
        bail!("not a plain relative path: {}", path.display())
    }
}

pub(crate) fn valid_env_name(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

pub(crate) fn ensure_valid_env(env: &[(String, String)]) -> anyhow::Result<()> {
    if let Some((bad, _)) = env.iter().find(|(k, _)| !valid_env_name(k)) {
        bail!("invalid environment variable name: {bad}");
    }
    Ok(())
}

pub(crate) fn stderr_text(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).trim().to_owned()
}

/// Passes `out` through when the command succeeded, otherwise fails with "`what` failed: stderr".
pub(crate) fn check_output(out: Output, what: &str) -> anyhow::Result<Output> {
    if !out.status.success() {
        bail!("{what} failed: {}", stderr_text(&out));
    }
    Ok(out)
}

/// Script for `read_home_file`: prints the file `$1`, or exits with [`MISSING_FILE`].
pub(crate) const READ_FILE_SCRIPT: &str = r#"if [ -f "$1" ]; then cat "$1"; else exit 3; fi"#;
pub(crate) const MISSING_FILE: i32 = 3;

/// Script for `write_home_file`: writes stdin to `$1`, private to the owner.
pub(crate) const WRITE_FILE_SCRIPT: &str =
    r#"umask 077 && mkdir -p "$(dirname "$1")" && cat > "$1""#;

pub(crate) fn file_contents(out: Output, what: &str) -> anyhow::Result<Option<Vec<u8>>> {
    if out.status.code() == Some(MISSING_FILE) {
        return Ok(None);
    }
    check_output(out, what).map(|o| Some(o.stdout))
}

/// The absolute path a `command -v` run printed last, if it succeeded.
pub(crate) fn command_path(out: &Output) -> Option<String> {
    let path = String::from_utf8_lossy(&out.stdout)
        .lines()
        .last()?
        .trim()
        .to_owned();
    (out.status.success() && path.starts_with('/')).then_some(path)
}

/// The absolute path a successful `$HOME` query printed.
pub(crate) fn home_path(out: &Output) -> Option<PathBuf> {
    let home = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    (out.status.success() && home.starts_with('/')).then(|| home.into())
}

/// Runs `cmd` with stdout and stderr captured, writing `stdin` to it when given.
pub(crate) fn run_with_stdin(cmd: &mut Command, stdin: Option<&[u8]>) -> anyhow::Result<Output> {
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let Some(input) = stdin else {
        return Ok(cmd.stdin(Stdio::null()).traced().output()?);
    };
    let mut child = cmd.stdin(Stdio::piped()).traced().spawn()?;
    child.stdin.take().context("stdin")?.write_all(input)?;
    Ok(child.wait_with_output()?)
}

/// `tar` writing an archive of `paths` (relative to `from_home`) to stdout, following symlinks
/// and leaving out macOS-only metadata the other side can't restore.
pub(crate) fn pack_home_files(from_home: &Path, paths: &[PathBuf]) -> Command {
    let mut args: Vec<&OsStr> = ["--no-acls", "--no-xattrs"].map(OsStr::new).to_vec();
    if cfg!(target_os = "macos") {
        args.extend(["--no-mac-metadata", "--no-fflags"].map(OsStr::new));
    }
    args.extend(["-h", "-cf", "-", "-C"].map(OsStr::new));
    args.push(from_home.as_os_str());
    args.extend(paths.iter().map(|p| p.as_os_str()));
    os::command(&os::tool("tar"), args)
}

pub fn current_user() -> String {
    ["USER", "USERNAME"]
        .into_iter()
        .find_map(|var| std::env::var(var).ok().filter(|u| !u.is_empty()))
        .or_else(|| {
            os::command(&os::tool("id"), ["-un"])
                .traced()
                .output()
                .ok()
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        })
        .unwrap_or_default()
}

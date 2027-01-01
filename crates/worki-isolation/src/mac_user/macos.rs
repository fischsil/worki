use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::{bail, Result};

use super::{admin_dir, write_private, MacUser};
use crate::acl::{Access, ACL};
use crate::protected::{remove_any, Protected};
use crate::ssh::shell_quote;
use crate::trace::Traced;
use crate::{Check, Workspace};

pub(super) const AGENT_SHELL: &str = "/bin/zsh";
/// The login profile of [`AGENT_SHELL`].
pub(super) const PROFILE_FILE: &str = ".zprofile";
const ADMIN_SCRIPT: &str = include_str!("../worki-admin.sh");

pub(super) fn sandbox(_user: &str, _cwd: &Path) -> Vec<String> {
    Vec::new()
}

pub(super) fn shared_install(_user: &str, _paths: &[PathBuf]) -> Result<()> {
    Ok(())
}

pub(super) fn record_folder(_user: &str, _folder: &Path) -> Result<()> {
    Ok(())
}

pub(super) fn forget_folders_in(_user: &str, _dir: &Path) -> Result<()> {
    Ok(())
}

pub(super) fn protect(user: &str, _worktree: &Path, protected: &Protected) -> Result<()> {
    for dir in &protected.parents {
        if !owned_by_you(dir, false)? {
            replace_with_copy(dir)?;
        }
        ACL.deny_rename(dir, user)?;
    }
    for path in &protected.paths {
        own(path)?;
        ACL.deny_modify_tree(path, user)?;
    }
    Ok(())
}

/// The owner of a file can remove the entries on it, so what the agent owns is replaced with a
/// copy of yours.
pub(super) fn own(path: &Path) -> Result<()> {
    if !owned_by_you(path, true)? {
        replace_with_copy(path)?;
    }
    Ok(())
}

fn owned_by_you(path: &Path, recursive: bool) -> Result<bool> {
    let mut find = Command::new("/usr/bin/find");
    find.arg(path);
    if !recursive {
        find.args(["-maxdepth", "0"]);
    }
    let out = find
        .args(["!", "-user", &crate::current_user(), "-print"])
        .traced()
        .output()?;
    Ok(out.status.success() && out.stdout.is_empty())
}

fn replace_with_copy(path: &Path) -> Result<()> {
    let beside = |suffix: &str| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        path.with_file_name(format!(".{name}.worki-{suffix}"))
    };
    let (copy, old) = (beside("copy"), beside("old"));
    for leftover in [&copy, &old] {
        if leftover.symlink_metadata().is_ok() {
            bail!(
                "{} is in the way; remove it and try again",
                leftover.display()
            );
        }
    }
    let out = Command::new("/bin/cp")
        .arg("-RP")
        .args([path, &copy])
        .traced()
        .output()?;
    crate::check_output(out, &format!("copying {}", path.display()))?;
    std::fs::rename(path, &old)?;
    std::fs::rename(&copy, path)?;
    remove_any(&old)?;
    Ok(())
}

pub(super) fn checks(_backend: &MacUser) -> Vec<Check> {
    Vec::new()
}

/// Earlier versions granted the whole repository and worktree folder recursively.
pub(super) fn revoke_legacy_grants(user: &str, ws: &Workspace) -> Result<()> {
    for path in [&ws.repo, &ws.worktree_root] {
        if path.exists() && ACL.has_full(path, user)? {
            ACL.revoke_tree(path, user, Access::Full)?;
        }
    }
    Ok(())
}

pub(super) fn remove_account(user: &str, exists: impl Fn() -> bool) -> Result<()> {
    remove_account_in_terminal(user, Duration::from_secs(600), exists)
}

/// macOS refuses deleting accounts when the request comes from an app without Full Disk
/// Access (dev builds never keep it), even as root, while the same command run from Terminal
/// works. So the deletion is handed to Terminal: a `.command` script runs the admin script with
/// `sudo` (the user types their password there), and worki waits until the account is gone.
fn remove_account_in_terminal(
    user: &str,
    timeout: Duration,
    exists: impl Fn() -> bool,
) -> Result<()> {
    let dir = admin_dir()?;
    let script = write_private(&dir.join("worki-admin.sh"), ADMIN_SCRIPT)?;
    let command_file = write_private(
        &dir.join(format!("remove-{user}.command")),
        &removal_command_script(&script, user),
    )?;

    let opened = Command::new("/usr/bin/open")
        .args(["-a", "Terminal"])
        .arg(&command_file)
        .traced()
        .status()?;
    if !opened.success() {
        bail!("could not open Terminal; run `sudo sysadminctl -deleteUser {user}` there yourself");
    }
    if !wait_while(exists, timeout, Duration::from_secs(1)) {
        bail!("the account {user} still exists; finish the removal in the Terminal window worki opened");
    }
    Ok(())
}

/// Polls until `condition` is false; returns whether that happened before `timeout`.
fn wait_while(condition: impl Fn() -> bool, timeout: Duration, every: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while condition() {
        if Instant::now() > deadline {
            return false;
        }
        std::thread::sleep(every);
    }
    true
}

fn removal_command_script(admin_script: &Path, user: &str) -> String {
    let admin = shell_quote(&admin_script.to_string_lossy());
    let quoted_user = shell_quote(user);
    format!(
        r#"#!/bin/sh
clear
echo "worki: removing the agent user {user}."
echo "macOS only allows deleting accounts from Terminal, so enter your password here."
echo
sudo /bin/sh {admin} remove {quoted_user}
status=$?
rm -f {admin} "$0"
echo
if [ "$status" -eq 0 ]; then echo "Done. You can close this window."; else echo "Removal failed (exit $status)."; fi
"#
    )
}

/// Runs the bundled admin script as root through the system authentication dialog.
pub(super) fn run_admin(args: &[&str], prompt: &str) -> Result<()> {
    let script = write_private(&admin_dir()?.join("worki-admin.sh"), ADMIN_SCRIPT)?;
    let mut command = format!(
        "\"/bin/sh \" & quoted form of {}",
        applescript_string(&script.to_string_lossy())
    );
    for arg in args {
        command.push_str(&format!(
            " & \" \" & quoted form of {}",
            applescript_string(arg)
        ));
    }
    let apple = format!(
        "do shell script {command} with administrator privileges with prompt {}",
        applescript_string(prompt)
    );
    let out = Command::new("/usr/bin/osascript")
        .args(["-e", &apple])
        .traced()
        .output()?;
    std::fs::remove_file(&script).ok();
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        if err.contains("-128") {
            bail!("Cancelled.");
        }
        bail!("{}", err.trim());
    }
    Ok(())
}

fn applescript_string(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Backend, LaunchRequest};

    #[test]
    fn launches_through_sudo_without_values_in_argv() {
        let req = LaunchRequest {
            cwd: "/w".into(),
            command: Some("exec claude".into()),
            interactive: true,
            stdin: false,
            env: vec![
                ("TERM".into(), "xterm-256color".into()),
                ("SECRET_TOKEN".into(), "s3cr3t".into()),
            ],
            session: None,
        };
        let l = MacUser::new("_worki_test_no_such_user".into())
            .launch(&req)
            .unwrap();
        assert_eq!(l.program, "/usr/bin/sudo");
        assert_eq!(
            l.args,
            [
                "-n",
                "-u",
                "_worki_test_no_such_user",
                "-H",
                "--preserve-env=TERM,SECRET_TOKEN",
                "--",
                "/bin/zsh",
                "-l",
                "-i",
                "-c",
                "exec claude"
            ]
        );
        assert!(l.clear_env);
        assert!(!l.args.iter().any(|a| a.contains("s3cr3t")));
        assert!(l.env.contains(&("SECRET_TOKEN".into(), "s3cr3t".into())));
    }

    #[test]
    fn removal_script_quotes_paths_and_cleans_up() {
        let script = removal_command_script(Path::new("/tmp/it's here/worki-admin.sh"), "_worki");
        assert!(script.contains(r"sudo /bin/sh '/tmp/it'\''s here/worki-admin.sh' remove '_worki'"));
        assert!(script.contains(r#"rm -f '/tmp/it'\''s here/worki-admin.sh' "$0""#));
        let path = std::env::temp_dir().join("worki-removal-syntax.sh");
        std::fs::write(&path, &script).unwrap();
        assert!(Command::new("/bin/sh")
            .arg("-n")
            .arg(&path)
            .status()
            .unwrap()
            .success());
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn waits_until_account_is_gone_or_times_out() {
        let calls = std::cell::Cell::new(0);
        let exists_twice = || {
            calls.set(calls.get() + 1);
            calls.get() < 3
        };
        assert!(wait_while(
            exists_twice,
            Duration::from_secs(5),
            Duration::from_millis(1)
        ));
        assert_eq!(calls.get(), 3);
        assert!(!wait_while(
            || true,
            Duration::from_millis(20),
            Duration::from_millis(5)
        ));
    }

    #[test]
    fn quotes_applescript_strings() {
        assert_eq!(applescript_string(r#"a"b\c"#), r#""a\"b\\c""#);
    }
}

use std::path::Path;
use std::process::Command;

use worki_isolation::{Backend, LaunchRequest};

pub fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(args)
        .current_dir(dir)
        .status()
        .unwrap()
        .success();
    assert!(ok, "git {args:?}");
}

/// Runs `script` as the agent the way sessions run, from `cwd`.
pub fn as_agent(backend: &dyn Backend, cwd: &Path, script: &str) -> (bool, String) {
    let launch = backend
        .launch(&LaunchRequest {
            cwd: cwd.to_owned(),
            command: Some(script.into()),
            interactive: false,
            stdin: false,
            env: vec![],
            session: None,
        })
        .unwrap();
    let out = Command::new(&launch.program)
        .args(&launch.args)
        .current_dir(&launch.cwd)
        .env_clear()
        .envs(launch.env)
        .output()
        .unwrap();
    (
        out.status.success(),
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
    )
}

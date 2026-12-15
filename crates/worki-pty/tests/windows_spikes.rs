//! Questions about Git Bash under ConPTY that decide the Windows port's Phase 2
//! (docs/plans/windows-native.md). Run on Windows with `cargo test -p worki-pty --test
//! windows_spikes -- --ignored --nocapture`; each failure names the fallback to build.
#![cfg(windows)]

use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use worki_isolation::os::sh as bash;
use worki_pty::{SessionHost, SessionState, SpawnSpec};

fn until(timeout: Duration, done: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

struct Pty {
    host: SessionHost,
    id: String,
    output: Arc<Mutex<Vec<u8>>>,
}

impl Pty {
    fn run(script: &str) -> Pty {
        let host = SessionHost::new(Arc::new(|_| {}));
        let id = uuid::Uuid::new_v4().to_string();
        host.spawn(SpawnSpec {
            id: id.clone(),
            worktree_path: std::env::temp_dir(),
            profile_id: None,
            title: "spike".into(),
            program: bash(),
            args: vec!["-c".into(), script.into()],
            env: Vec::new(),
            clear_env: false,
            run_as: None,
            cwd: None,
            resumable: false,
            panel: false,
            cols: 100,
            rows: 30,
        })
        .unwrap();
        let output = Arc::<Mutex<Vec<u8>>>::default();
        let sink = output.clone();
        host.attach(
            &id,
            Box::new(move |bytes| {
                sink.lock().unwrap().extend_from_slice(bytes);
                true
            }),
        )
        .unwrap();
        Pty { host, id, output }
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.output.lock().unwrap()).into_owned()
    }

    fn shows(&self, needle: &str, timeout: Duration) -> bool {
        until(timeout, || self.text().contains(needle))
    }

    fn exited(&self, timeout: Duration) -> bool {
        until(timeout, || {
            self.host
                .list()
                .into_iter()
                .any(|s| s.id == self.id && matches!(s.state, SessionState::Exited { .. }))
        })
    }
}

fn sh(script: &str) -> std::process::Output {
    Command::new(bash())
        .args(["-c", script])
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

#[test]
#[ignore = "Windows spike"]
fn a_hook_under_a_native_agent_reaches_the_pty_through_tty() {
    let dir = tempfile::tempdir().unwrap();
    let hook = dir.path().join("hook.sh");
    std::fs::write(
        &hook,
        "printf '\\033]777;worki;working\\007' > \"$WORKI_TTY\"\n",
    )
    .unwrap();
    let hook = hook.to_string_lossy().replace('\\', "/");
    let pty = Pty::run(&format!(
        "export WORKI_TTY=\"$(tty)\"; echo \"tty=$WORKI_TTY\"; cmd //c sh {hook}; echo \"hook=$?\"; sleep 2"
    ));
    assert!(
        pty.shows("\x1b]777;worki;working", Duration::from_secs(20)),
        "OSC 777 written to $(tty) did not reach the PTY, so hooks need a named pipe for WORKI_TTY: {:?}",
        pty.text()
    );
}

fn pings(marker: &str, then: &str) -> String {
    let out = Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            &format!(
                "Get-CimInstance Win32_Process | Where-Object {{ $_.Name -eq 'PING.EXE' -and $_.CommandLine -like '*{marker}*' }} | {then}"
            ),
        ])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

#[test]
#[ignore = "Windows spike"]
fn kill_stops_a_native_child_and_its_children() {
    let marker = "4243";
    let out = sh(&format!(
        "cmd //c \"ping -n {marker} 127.0.0.1 >NUL\" & p=$!; sleep 2; kill $p; sleep 2; kill -9 $p 2>/dev/null; true"
    ));
    assert!(out.status.success(), "{out:?}");
    let left = pings(marker, "Measure-Object | ForEach-Object Count") != "0";
    pings(marker, "Invoke-CimMethod -MethodName Terminate");
    assert!(
        !left,
        "kill left the native grandchild running: delegates need a job object"
    );
}

#[test]
#[ignore = "Windows spike"]
fn a_native_program_finds_sh_on_path() {
    let out = sh("cmd //c where sh");
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("sh.exe"),
        "a native agent can't start `sh` from Git Bash's PATH: {out:?}"
    );
}

#[test]
#[ignore = "Windows spike"]
fn ctrl_c_interrupts_and_resize_reaches_the_shell() {
    let pty = Pty::run(
        "trap 'echo interrupted; exit 0' INT; echo ready; while :; do stty size; sleep 1; done",
    );
    assert!(
        pty.shows("ready", Duration::from_secs(20)),
        "{}",
        pty.text()
    );
    pty.host.resize(&pty.id, 91, 23).unwrap();
    assert!(
        pty.shows("23 91", Duration::from_secs(5)),
        "resize did not reach the shell: {:?}",
        pty.text()
    );
    pty.host.write(&pty.id, b"\x03").unwrap();
    assert!(
        pty.exited(Duration::from_secs(5)),
        "Ctrl+C did not interrupt: {:?}",
        pty.text()
    );
}

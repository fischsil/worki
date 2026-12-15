//! Questions about Git Bash under ConPTY that decide the Windows port's Phase 2
//! (docs/plans/windows-native.md). Run on Windows with `cargo test -p worki-pty --test
//! windows_spikes -- --ignored --nocapture`; each failure names the fallback to build.
#![cfg(windows)]

use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use worki_pty::{SessionHost, SessionState, SpawnSpec};

fn bash() -> String {
    worki_isolation::os::sh()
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

    fn wait_for(&self, needle: &str, timeout: Duration) -> bool {
        let start = Instant::now();
        while start.elapsed() < timeout {
            if self.text().contains(needle) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }

    fn exited(&self, timeout: Duration) -> bool {
        let start = Instant::now();
        while start.elapsed() < timeout {
            let info = self.host.list().into_iter().find(|s| s.id == self.id);
            if matches!(info.map(|s| s.state), Some(SessionState::Exited { .. })) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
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
    let pty = Pty::run(
        r#"export WORKI_TTY="$(tty)"; echo "tty=$WORKI_TTY";
cmd //c "bash -c 'printf \"\033]777;worki;working\007\" > \"\$WORKI_TTY\"'"; echo done; sleep 1"#,
    );
    assert!(
        pty.wait_for("done", Duration::from_secs(20)),
        "{}",
        pty.text()
    );
    std::thread::sleep(Duration::from_millis(500));
    let text = pty.text();
    println!("output: {text:?}");
    assert!(
        text.contains("\x1b]777;worki;working"),
        "OSC 777 written to $(tty) did not reach the PTY: hooks need a named pipe for WORKI_TTY"
    );
}

#[test]
#[ignore = "Windows spike"]
fn two_shells_talk_through_a_fifo() {
    let dir = tempfile::tempdir().unwrap();
    let fifo = worki_isolation::os::shell_path(&dir.path().join("f"));
    let made = sh(&format!("mkfifo -m 600 '{fifo}'"));
    assert!(made.status.success(), "mkfifo: {made:?}");
    let reader = Command::new(bash())
        .args(["-c", &format!("read line < '{fifo}'; echo \"got $line\"")])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let writer = sh(&format!("echo hello > '{fifo}'"));
    assert!(writer.status.success(), "writer: {writer:?}");
    let out = reader.wait_with_output().unwrap();
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        "got hello",
        "a FIFO between two Git Bash processes failed: the MCP link needs a named pipe"
    );
}

fn running(marker: &str) -> bool {
    let out = Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            &format!(
                "@(Get-CimInstance Win32_Process | Where-Object {{ $_.CommandLine -like '*{marker}*' -and $_.Name -eq 'PING.EXE' }}).Count"
            ),
        ])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim() != "0"
}

#[test]
#[ignore = "Windows spike"]
fn kill_stops_a_native_child_and_its_children() {
    let marker = "4243";
    let out = sh(&format!(
        "cmd //c \"ping -n {marker} 127.0.0.1 >NUL\" & p=$!; sleep 3; kill $p; sleep 3; kill -9 $p 2>/dev/null; true"
    ));
    assert!(out.status.success(), "{out:?}");
    std::thread::sleep(Duration::from_secs(1));
    let left = running(marker);
    if left {
        Command::new("powershell")
            .args(["-NoProfile", "-Command", &format!("Get-CimInstance Win32_Process | Where-Object {{ $_.CommandLine -like '*{marker}*' }} | Invoke-CimMethod -MethodName Terminate")])
            .output()
            .ok();
    }
    assert!(
        !left,
        "kill left the native grandchild running: delegates need a job object"
    );
}

#[test]
#[ignore = "Windows spike"]
fn a_native_program_finds_sh_on_path() {
    let out = sh(r#"cmd //c "sh -c \"echo from-sh\"""#);
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("from-sh"),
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
        pty.wait_for("ready", Duration::from_secs(20)),
        "{}",
        pty.text()
    );
    pty.host.resize(&pty.id, 91, 23).unwrap();
    assert!(
        pty.wait_for("23 91", Duration::from_secs(5)),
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

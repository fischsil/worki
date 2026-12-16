//! Runs Antigravity CLI as a chat for real. Needs `agy` on PATH and network; all but
//! `says_how_to_sign_in` need it signed in:
//! `cargo test -p worki-pty --test acp_chat -- --ignored --nocapture`

use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;
use worki_pty::chat::{AcpAgent, AcpProtocol, ChatProtocol, ChatSetting, PermissionAnswer};
use worki_pty::{ChatSpec, SessionHost, SessionInfo};

fn events(rx: &mpsc::Receiver<Vec<u8>>, until: &str) -> Vec<Value> {
    let mut text = String::new();
    loop {
        let chunk = rx
            .recv_timeout(Duration::from_secs(180))
            .unwrap_or_else(|_| panic!("timed out waiting for {until}; got:\n{text}"));
        text.push_str(&String::from_utf8_lossy(&chunk));
        let all: Vec<Value> = text
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect();
        if all.iter().any(|e| e["type"] == until) {
            return all;
        }
    }
}

fn spawn(
    host: &SessionHost,
    dir: &std::path::Path,
    id: &str,
    protocol: AcpProtocol,
    env: Vec<(String, String)>,
) -> Arc<Mutex<Option<String>>> {
    let recorded = Arc::new(Mutex::new(None));
    let record = recorded.clone();
    host.spawn_chat(ChatSpec {
        id: id.into(),
        worktree_path: dir.into(),
        profile_id: None,
        title: "Antigravity".into(),
        program: "/bin/zsh".into(),
        args: vec!["-l".into(), "-c".into(), "exec agy acp".into()],
        env,
        clear_env: false,
        run_as: None,
        cwd: None,
        protocol: Box::new(protocol),
        transcript: None,
        journal: None,
        reattach: false,
        on_conversation: Some(Box::new(move |c: &str| {
            *record.lock().unwrap() = Some(c.to_owned())
        })),
    })
    .unwrap();
    recorded
}

fn attach(host: &SessionHost, id: &str) -> mpsc::Receiver<Vec<u8>> {
    let (tx, rx) = mpsc::channel();
    host.attach(id, Box::new(move |b: &[u8]| tx.send(b.to_vec()).is_ok()))
        .unwrap();
    rx
}

#[test]
#[ignore]
fn says_how_to_sign_in() {
    let dir = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let id = uuid::Uuid::new_v4().to_string();
    let host = SessionHost::new(Arc::new(|_: &SessionInfo| {}));
    let cwd = dir.path().to_string_lossy().into_owned();
    let env = vec![
        (
            "HOME".to_owned(),
            home.path().to_string_lossy().into_owned(),
        ),
        ("GEMINI_API_KEY".to_owned(), String::new()),
    ];
    spawn(
        &host,
        dir.path(),
        &id,
        AcpProtocol::new(AcpAgent::Antigravity, cwd),
        env,
    );
    let rx = attach(&host, &id);
    let seen = events(&rx, "notice");
    let notice = seen.iter().find(|e| e["type"] == "notice").unwrap();
    println!("notice: {notice}");
    assert!(notice["text"].as_str().unwrap().contains("agy"));
    host.kill(&id).unwrap();
}

#[test]
#[ignore]
fn chats_with_antigravity() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "hello\n").unwrap();
    let cwd = dir.path().to_string_lossy().into_owned();
    let id = uuid::Uuid::new_v4().to_string();
    let host = SessionHost::new(Arc::new(|_: &SessionInfo| {}));
    let recorded = spawn(
        &host,
        dir.path(),
        &id,
        AcpProtocol::new(AcpAgent::Antigravity, cwd.clone()),
        Vec::new(),
    );
    let rx = attach(&host, &id);
    let seen = events(&rx, "options");
    println!(
        "options: {}",
        seen.iter().find(|e| e["type"] == "options").unwrap()
    );

    host.change_setting(&id, &ChatSetting::PermissionMode("default".into()))
        .unwrap();
    host.send_message(
        &id,
        "Run the shell command `printf hi > b.txt`, then reply with just: done",
        &[],
    )
    .unwrap();
    let seen = events(&rx, "permission");
    let request = seen.iter().find(|e| e["type"] == "permission").unwrap();
    println!("permission: {request}");
    assert!(seen.iter().any(|e| e["type"] == "userRead"));
    host.answer_permission(
        &id,
        request["requestId"].as_str().unwrap(),
        &PermissionAnswer::Allow,
    )
    .unwrap();
    let seen = events(&rx, "turnEnded");
    assert!(dir.path().join("b.txt").exists());
    assert!(seen.iter().any(|e| e["type"] == "text"));
    assert!(seen.iter().any(|e| e["type"] == "toolResult"));

    host.send_message(
        &id,
        "Count from 1 to 400, one number per line, nothing else.",
        &[],
    )
    .unwrap();
    events(&rx, "textDelta");
    host.interrupt(&id).unwrap();
    let seen = events(&rx, "turnEnded");
    let ended = seen
        .iter()
        .rev()
        .find(|e| e["type"] == "turnEnded")
        .unwrap();
    println!("interrupted: {ended}");
    host.kill(&id).unwrap();

    let session = recorded
        .lock()
        .unwrap()
        .clone()
        .expect("Antigravity's session wasn't reported");
    let mut resumed = AcpProtocol::new(AcpAgent::Antigravity, cwd);
    resumed.history(&session);
    spawn(&host, dir.path(), &id, resumed, Vec::new());
    let rx = attach(&host, &id);
    let seen = events(&rx, "notice");
    assert!(seen
        .iter()
        .any(|e| e["type"] == "user" && e["text"].as_str().unwrap().contains("b.txt")));
    host.send_message(
        &id,
        "Which file did you create? Reply with just its name.",
        &[],
    )
    .unwrap();
    let seen = events(&rx, "turnEnded");
    let last_text = seen.iter().rev().find(|e| e["type"] == "text").unwrap();
    println!("after resuming: {last_text}");
    assert!(last_text["text"].as_str().unwrap().contains("b.txt"));
    host.kill(&id).unwrap();
}

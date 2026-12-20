use std::sync::mpsc;

use super::*;
use crate::chat::{BackgroundTask, SentAttachment};
use crate::Sink;

#[test]
fn a_chat_works_while_its_background_tasks_run() {
    let task = BackgroundTask {
        id: "t".into(),
        kind: "local_agent".into(),
        description: "Review".into(),
    };
    let mut turn = Turn::default();
    turn.apply(&ChatEvent::BackgroundTasks { tasks: vec![task] });
    turn.apply(&ChatEvent::TurnEnded {
        ok: true,
        interrupted: false,
        error: None,
    });
    assert_eq!(turn.activity().activity, Activity::Working);
    turn.apply(&ChatEvent::BackgroundTasks { tasks: vec![] });
    assert_eq!(turn.activity().activity, Activity::Idle);
}

#[test]
fn keeps_how_turns_that_follow_a_message_ended() {
    let user = |id: Option<&str>| ChatEvent::User {
        id: id.map(str::to_owned),
        text: "go".into(),
        attachments: vec![],
    };
    let text = |text: &str, parent: Option<&str>| ChatEvent::Text {
        id: "t".into(),
        text: text.into(),
        parent: parent.map(str::to_owned),
    };
    let ended = |error: Option<&str>| ChatEvent::TurnEnded {
        ok: error.is_none(),
        interrupted: false,
        error: error.map(str::to_owned),
    };
    let mut turn = Turn::default();
    for event in [user(None), text("earlier", None), ended(None)] {
        turn.apply(&event);
    }
    assert_eq!(turn.activity().outcome, None, "history doesn't count");

    for event in [
        user(Some("m1")),
        text("answer", None),
        text("subagent", Some("tool")),
        ended(None),
    ] {
        turn.apply(&event);
    }
    assert_eq!(turn.activity().outcome.unwrap().text, "answer");

    turn.apply(&user(Some("m2")));
    turn.apply(&ended(Some("overloaded")));
    let outcome = turn.activity().outcome.unwrap();
    assert_eq!(
        (outcome.error.as_deref(), outcome.text.as_str()),
        (Some("overloaded"), "")
    );
}

#[test]
fn tracks_the_first_open_request() {
    let mut turn = Turn::default();
    let ask = |id: &str, command: &str| ChatEvent::Permission {
        request_id: id.into(),
        tool: "Bash".into(),
        input: serde_json::json!({ "command": command }),
        questions: vec![],
    };
    turn.apply(&ask("r1", "pnpm test"));
    turn.apply(&ask("r2", "ls"));
    let request = turn.activity().request.unwrap();
    assert_eq!(
        (request.id.as_str(), request.subject.as_deref()),
        ("r1", Some("pnpm test"))
    );
    turn.apply(&ChatEvent::PermissionResolved {
        request_id: "r1".into(),
        allowed: true,
        elsewhere: false,
    });
    assert_eq!(turn.activity().request.unwrap().id, "r2");
}

#[test]
fn keeps_images_out_of_the_history() {
    let mut images = vec!["data:image/png;base64,old".to_owned()];
    let mut events = vec![ChatEvent::User {
        id: None,
        text: "look".into(),
        attachments: vec![
            SentAttachment::named("notes.md"),
            SentAttachment::image("shot.png", "data:image/png;base64,new".into()),
        ],
    }];
    keep_images(&mut images, &mut events);
    assert_eq!(images[1], "data:image/png;base64,new");
    let line = String::from_utf8(event_lines(&events)).unwrap();
    assert!(line.contains(r#"{"image":1,"name":"shot.png"}"#), "{line}");
    assert!(!line.contains("base64"), "{line}");
}

fn channel_sink() -> (Sink, mpsc::Receiver<Vec<u8>>) {
    let (tx, rx) = mpsc::channel();
    (Box::new(move |b: &[u8]| tx.send(b.to_vec()).is_ok()), rx)
}

fn collect_until(rx: &mpsc::Receiver<Vec<u8>>, needle: &str) -> String {
    let mut out = String::new();
    while !out.contains(needle) {
        let chunk = rx
            .recv_timeout(Duration::from_secs(5))
            .expect("timed out waiting for output");
        out.push_str(&String::from_utf8_lossy(&chunk));
    }
    out
}

/// Talks to `cat`: every line sent comes back and is read as the agent's answer.
struct Echo;

impl ChatProtocol for Echo {
    fn start(&mut self) -> Vec<String> {
        vec!["ready".into()]
    }
    fn message(&mut self, _: &str, text: &str, _: &[Attachment]) -> Vec<String> {
        vec![format!("say {text}"), "ask".into()]
    }
    fn answer(&mut self, request_id: &str, _: &PermissionAnswer) -> Option<Vec<String>> {
        (request_id == "r1").then(|| vec!["done".into()])
    }
    fn interrupt(&mut self) -> Vec<String> {
        Vec::new()
    }
    fn set(&mut self, _: &ChatSetting) -> Option<Vec<String>> {
        None
    }
    fn history(&mut self, transcript: &str) -> Vec<ChatEvent> {
        vec![ChatEvent::Notice {
            text: transcript.into(),
        }]
    }
    fn parse(&mut self, line: &str) -> Vec<ChatEvent> {
        match line {
            "ask" => vec![ChatEvent::Permission {
                request_id: "r1".into(),
                tool: "Write".into(),
                input: serde_json::Value::Null,
                questions: Vec::new(),
            }],
            "done" => vec![ChatEvent::TurnEnded {
                ok: true,
                interrupted: false,
                error: None,
            }],
            _ => match line.strip_prefix("say ") {
                Some(text) => vec![ChatEvent::Text {
                    id: "t".into(),
                    text: text.into(),
                    parent: None,
                }],
                None => Vec::new(),
            },
        }
    }
}

fn spec(program: &str, args: &[&str]) -> ChatSpec {
    ChatSpec {
        id: uuid::Uuid::new_v4().to_string(),
        worktree_path: std::env::temp_dir(),
        profile_id: None,
        title: "chat".into(),
        program: program.into(),
        args: args.iter().map(|a| a.to_string()).collect(),
        env: Vec::new(),
        clear_env: false,
        run_as: None,
        cwd: None,
        protocol: Box::new(Echo),
        transcript: Some("before".into()),
        journal: None,
        reattach: false,
        on_conversation: None,
    }
}

#[test]
fn runs_a_chat_over_the_agents_json_protocol() {
    let (tx, rx) = mpsc::channel();
    let host = SessionHost::new(Arc::new(move |info: &SessionInfo| {
        tx.send((info.activity, info.attention.clone(), info.state.clone()))
            .ok();
    }));
    let info = host
        .spawn_chat(spec(&worki_isolation::os::sh(), &["-c", "exec cat"]))
        .unwrap();
    assert_eq!(info.kind, SessionKind::Chat);
    assert!(host.write(&info.id, b"x").is_err());

    let wait_for = |want: Activity| loop {
        let (activity, attention, _) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        if activity == want {
            break attention;
        }
    };
    host.send_message(&info.id, "hi", &[]).unwrap();
    assert_eq!(wait_for(Activity::Waiting).as_deref(), Some("Allow Write?"));
    host.answer_permission(&info.id, "r1", &PermissionAnswer::Allow)
        .unwrap();
    assert!(host
        .answer_permission(&info.id, "r9", &PermissionAnswer::Allow)
        .is_err());
    wait_for(Activity::Idle);

    let (sink, lines) = channel_sink();
    host.attach(&info.id, sink).unwrap();
    let history = collect_until(&lines, "turnEnded");
    let types: Vec<String> = history
        .lines()
        .map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap()["type"].to_string())
        .collect();
    assert_eq!(
        types,
        [
            "\"notice\"",
            "\"user\"",
            "\"text\"",
            "\"permission\"",
            "\"permissionResolved\"",
            "\"turnEnded\""
        ]
    );

    // `cat` ends once its input closes, without being killed.
    host.kill(&info.id).unwrap();
    loop {
        let (_, _, state) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        if let SessionState::Exited { code } = state {
            assert_eq!(code, 0);
            break;
        }
    }
    assert!(collect_until(&lines, "exited").contains("\"code\""));
}

#[test]
fn catches_up_with_an_agent_that_kept_running() {
    let dir = tempfile::tempdir().unwrap();
    let journal = dir.path().join("chat.jsonl");
    let output = "ready\nsay hi\nask\n";
    Journal::create(&journal, Some("before"), &["ready".into()])
        .unwrap()
        .call(
            "ready\n".len() as u64,
            &Call::Message {
                id: "m1".into(),
                text: "hi".into(),
                attachments: Vec::new(),
            },
        )
        .unwrap();
    let (tx, rx) = mpsc::channel();
    let host = SessionHost::new(Arc::new(move |info: &SessionInfo| {
        tx.send((info.activity, info.attention.clone())).ok();
    }));
    let script = format!(
        "printf 'worki-chat-size {}\\n{}'; exec cat",
        output.len(),
        output.replace('\n', "\\n")
    );
    let reattach = || ChatSpec {
        transcript: None,
        journal: Some(journal.clone()),
        reattach: true,
        ..spec(&worki_isolation::os::sh(), &["-c", &script])
    };
    let started_otherwise = dir.path().join("other.jsonl");
    Journal::create(&started_otherwise, None, &["hello".into()]).unwrap();
    assert!(host
        .spawn_chat(ChatSpec {
            journal: Some(started_otherwise),
            ..reattach()
        })
        .is_err());

    let info = host.spawn_chat(reattach()).unwrap();
    assert!(info.resumable);

    let wait_for = |want: Activity| loop {
        let (activity, attention) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        if activity == want {
            break attention;
        }
    };
    assert_eq!(wait_for(Activity::Waiting).as_deref(), Some("Allow Write?"));
    let deadline = Instant::now() + Duration::from_secs(5);
    while host
        .answer_permission(&info.id, "r1", &PermissionAnswer::Allow)
        .is_err()
    {
        assert!(Instant::now() < deadline, "never caught up");
        std::thread::sleep(Duration::from_millis(10));
    }
    wait_for(Activity::Idle);

    let (sink, lines) = channel_sink();
    host.attach(&info.id, sink).unwrap();
    let types: Vec<String> = collect_until(&lines, "turnEnded")
        .lines()
        .map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap()["type"].to_string())
        .collect();
    assert_eq!(
        types,
        [
            "\"notice\"",
            "\"user\"",
            "\"text\"",
            "\"permission\"",
            "\"permissionResolved\"",
            "\"turnEnded\""
        ]
    );
    host.kill(&info.id).unwrap();

    let (_, recorded) = Journal::open(&journal).unwrap();
    assert_eq!(recorded.transcript.as_deref(), Some("before"));
    assert_eq!(recorded.calls.len(), 2);
    assert_eq!(recorded.calls[1].0, output.len() as u64);
}

#[test]
fn kills_an_agent_that_ignores_its_closed_input() {
    let (tx, rx) = mpsc::channel();
    let host = SessionHost::new(Arc::new(move |info: &SessionInfo| {
        tx.send(info.state.clone()).ok();
    }));
    let info = host
        .spawn_chat(spec(&worki_isolation::os::sh(), &["-c", "exec sleep 60"]))
        .unwrap();
    let started = Instant::now();
    host.kill(&info.id).unwrap();
    loop {
        if let SessionState::Exited { code } = rx.recv_timeout(Duration::from_secs(10)).unwrap() {
            assert_ne!(code, 0);
            break;
        }
    }
    assert!(started.elapsed() >= STOP_GRACE);
}

#[test]
fn reports_an_agent_that_fails_to_start() {
    let host = SessionHost::new(Arc::new(|_: &SessionInfo| {}));
    assert!(host.spawn_chat(spec("/nonexistent/agent", &[])).is_err());
    assert!(host.list().is_empty());
}

#[test]
fn keeps_chat_history_in_whole_lines() {
    let mut replay = VecDeque::new();
    push_lines(&mut replay, b"aaaaaaaaaa\nbb\n", 6);
    assert_eq!(replay.iter().copied().collect::<Vec<_>>(), b"bb\n");
    push_lines(&mut replay, b"cccccccccc\n", 6);
    assert!(replay.is_empty());
}

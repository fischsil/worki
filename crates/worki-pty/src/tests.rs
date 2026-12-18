use super::*;

fn spec(program: &str, args: &[&str]) -> SpawnSpec {
    SpawnSpec {
        id: uuid::Uuid::new_v4().to_string(),
        worktree_path: std::env::temp_dir(),
        profile_id: None,
        title: "test".into(),
        program: program.into(),
        args: args.iter().map(|s| s.to_string()).collect(),
        env: vec![("WORKI_TEST".into(), "yes".into())],
        clear_env: true,
        run_as: None,
        cwd: None,
        resumable: false,
        panel: false,
        cols: 80,
        rows: 24,
    }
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

fn channel_sink() -> (Sink, mpsc::Receiver<Vec<u8>>) {
    let (tx, rx) = mpsc::channel();
    (Box::new(move |b: &[u8]| tx.send(b.to_vec()).is_ok()), rx)
}

#[test]
fn replays_output_and_reports_exit() {
    let (exit_tx, exit_rx) = mpsc::channel();
    let host = SessionHost::new(Arc::new(move |info: &SessionInfo| {
        if let SessionState::Exited { code } = info.state {
            exit_tx.send(code).ok();
        }
    }));
    let info = host
        .spawn(spec(
            &worki_isolation::os::sh(),
            &["-c", "echo hello-$WORKI_TEST; exit 3"],
        ))
        .unwrap();
    assert_eq!(exit_rx.recv_timeout(Duration::from_secs(5)).unwrap(), 3);

    let (sink, rx) = channel_sink();
    host.attach(&info.id, sink).unwrap();
    collect_until(&rx, "hello-yes");
    assert_eq!(host.list()[0].state, SessionState::Exited { code: 3 });

    host.close(&info.id).unwrap();
    assert!(host.list().is_empty());
}

#[test]
fn streams_input_and_output() {
    let host = SessionHost::new(Arc::new(|_: &SessionInfo| {}));
    let info = host
        .spawn(spec(&worki_isolation::os::sh(), &["-c", "exec cat"]))
        .unwrap();
    let (sink, rx) = channel_sink();
    let sink_id = host.attach(&info.id, sink).unwrap();
    host.resize(&info.id, 120, 40).unwrap();
    host.write(&info.id, b"ping\n").unwrap();
    collect_until(&rx, "ping");
    host.detach(&info.id, sink_id);
    host.kill(&info.id).unwrap();
}

#[test]
fn git_bash_reads_its_arguments_unchanged() {
    let sh = worki_isolation::os::sh();
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    let both = [
        r"printf '\\033' a\\b",
        r"\\srv\share x",
        r#"say \"hi\" "q" \\""#,
        "ends in \\",
        "it's * ? [a] {b,c} ~",
        "two\nlines",
        r#"{"type":"x","cwd":"C:\\a"}"#,
        r"a\\b\",
    ];
    let unquoted_by_the_pty = ["*", "it's", "{b,c}", "~"];
    for (value, pty) in both
        .map(|v| (v, true))
        .into_iter()
        .chain(unquoted_by_the_pty.map(|v| (v, false)))
    {
        let args: Vec<String> = [
            "-c",
            r#"printf '%s' "$1" > "$2""#,
            "_",
            value,
            &worki_isolation::os::shell_path(&out),
        ]
        .map(String::from)
        .into();
        let read_back = |spawner| {
            assert_eq!(std::fs::read_to_string(&out).unwrap(), value, "{spawner}");
            std::fs::remove_file(&out).unwrap();
        };
        let status = worki_isolation::os::command(&sh, &args).status().unwrap();
        assert!(status.success());
        read_back("std");
        if !pty {
            continue;
        }
        let code =
            run_captured(&sh, &args, dir.path(), 80, Duration::from_secs(10), |_| {}).unwrap();
        assert_eq!(code, Exit::Code(0));
        read_back("pty");
    }
}

#[test]
fn captures_output_of_short_program() {
    let mut out = Vec::new();
    let code = run_captured(
        &worki_isolation::os::sh(),
        &["-c".into(), "printf 'tok-123'; exit 4".into()],
        &std::env::temp_dir(),
        200,
        Duration::from_secs(5),
        |b| out.extend_from_slice(b),
    )
    .unwrap();
    assert_eq!(code, Exit::Code(4));
    assert!(String::from_utf8_lossy(&out).contains("tok-123"));
}

#[test]
fn reports_activity_changes() {
    let (tx, rx) = mpsc::channel();
    let host = SessionHost::new(Arc::new(move |info: &SessionInfo| {
        tx.send((info.activity, info.attention.clone())).ok();
    }));
    let info = host
        .spawn(spec(
            &worki_isolation::os::sh(),
            &[
                "-c",
                "printf 'work'; sleep 2; printf '\\033]9;Ready for review\\007'; sleep 5",
            ],
        ))
        .unwrap();
    let mut seen = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline {
        if let Ok(change) = rx.recv_timeout(Duration::from_millis(200)) {
            seen.push(change.clone());
            if change.0 == Activity::Waiting {
                break;
            }
        }
    }
    assert!(
        seen.iter().any(|(a, _)| *a == Activity::Working),
        "{seen:?}"
    );
    assert!(seen.iter().any(|(a, _)| *a == Activity::Idle), "{seen:?}");
    assert_eq!(
        seen.last(),
        Some(&(Activity::Waiting, Some("Ready for review".into()))),
        "{seen:?}"
    );
    host.write(&info.id, b"ok\n").unwrap();
    let after = rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_ne!(after.0, Activity::Waiting);
    host.close(&info.id).unwrap();
}

#[test]
fn trims_replay_at_line_boundary() {
    let mut replay = VecDeque::new();
    push_replay(&mut replay, b"aaaa\nbbbb\ncccc\n", 8);
    assert_eq!(replay.iter().copied().collect::<Vec<_>>(), b"cccc\n");
}

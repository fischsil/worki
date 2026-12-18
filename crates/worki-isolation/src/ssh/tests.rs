use super::*;

#[test]
fn quotes_for_the_remote_shell() {
    let cmd = remote_sh("printf '%s|' \"$@\"", &["a b", "it's", "$HOME"]);
    let out = crate::os::sh_c(&cmd).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), "a b|it's|$HOME|");
}

#[test]
fn env_file_round_trips() {
    let env = vec![
        ("A".to_string(), "x'y $z".to_string()),
        ("bad name".into(), "v".into()),
    ];
    let script = format!("{}printf %s \"$A\"", env_file(&env));
    let out = crate::os::sh_c(&script).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), "x'y $z");
    assert!(!env_file(&env).contains("bad name"));
}

#[test]
fn relays_a_chat_agent_across_connections() {
    use std::io::{BufRead, BufReader, Write};
    let home = tempfile::tempdir().unwrap();
    let bin = home.path().join("bin");
    let dir = home.path().join(CHAT_DIRS).join("c1");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(bin.join("tmux"), "#!/bin/sh\nexit 0\n").unwrap();
    crate::os::set_mode(&bin.join("tmux"), crate::os::Mode::Executable).unwrap();
    crate::os::sh_c(&format!(
        "mkfifo {0}/in && : > {0}/out",
        shell_quote(&dir.to_string_lossy())
    ))
    .status()
    .unwrap();
    let path = format!("{}:/usr/bin:/bin", bin.display());
    let agent = "while read l; do [ \"$l\" = quit ] && exit 7; echo \"$l\"; done";
    let mut wrapper = crate::os::sh_c(&chat_wrapper("c1", agent))
        .env("HOME", home.path())
        .env("PATH", &path)
        .spawn()
        .unwrap();
    let attach = || {
        crate::os::sh_c(&remote_sh(&chat_attach_script(), &["c1"]))
            .env("HOME", home.path())
            .env("PATH", &path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let read_line = |out: &mut BufReader<std::process::ChildStdout>| {
        let mut line = String::new();
        out.read_line(&mut line).unwrap();
        line
    };

    let mut first = attach();
    let mut out = BufReader::new(first.stdout.take().unwrap());
    assert_eq!(read_line(&mut out), "worki-chat-size 0\n");
    first.stdin.as_mut().unwrap().write_all(b"hello\n").unwrap();
    assert_eq!(read_line(&mut out), "hello\n");
    drop(first.stdin.take());
    assert_eq!(first.wait().unwrap().code(), Some(1));
    assert!(!dir.join("exit").exists());

    let mut second = attach();
    let mut out = BufReader::new(second.stdout.take().unwrap());
    assert_eq!(read_line(&mut out), "worki-chat-size 6\n");
    assert_eq!(read_line(&mut out), "hello\n");
    second.stdin.as_mut().unwrap().write_all(b"quit\n").unwrap();
    assert_eq!(second.wait().unwrap().code(), Some(7));
    assert!(wrapper.wait().unwrap().success());
}

#[test]
fn parses_tmux_listing() {
    let text = "worki-abc\t/w/feat\tClaude Code\tclaude\t\nother\t\t\t\t\nworki-def\t/w/x\t\t\tchat\nworki-ghi\t\t\t\t\n";
    let s = parse_tmux_sessions(text);
    assert_eq!(s.len(), 2);
    assert_eq!(
        s[0],
        RemoteSession {
            id: "abc".into(),
            worktree: "/w/feat".into(),
            title: "Claude Code".into(),
            profile_id: Some("claude".into()),
            chat: false,
        }
    );
    assert!(s[1].chat);
    assert_eq!(
        (s[1].title.as_str(), s[1].profile_id.as_deref()),
        ("Session", None)
    );
}

#[test]
fn names_and_validates_targets() {
    let t = SshTarget::new("devbox", Some("me".into()), Some(2222));
    assert_eq!(t.display(), "me@devbox:2222");
    assert!(t.validate().is_ok());
    assert_eq!(
        SshTarget::new("devbox", Some(" ".into()), None).display(),
        "devbox"
    );
    assert!(SshTarget::new("devbox", Some("-oX".into()), None)
        .validate()
        .is_err());
    assert!(SshTarget::new("devbox", None, Some(0)).validate().is_err());
}

#[test]
fn validates_hosts() {
    for ok in ["devbox", "me@build-01.example.com", "my_alias"] {
        assert!(valid_host(ok), "{ok}");
    }
    for bad in ["", "-oProxyCommand=x", "a b", "h;rm", "h:22"] {
        assert!(!valid_host(bad), "{bad}");
    }
}

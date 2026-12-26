#[test]
fn writer_command_forks_a_saved_conversation() {
    let home = tempfile::tempdir().unwrap();
    let run = |template: &str, fork: Option<&str>| {
        let command =
            super::writer_command(template, fork).replacen("exec claude", "printf '%s|'", 1);
        let out = sh_c(&command)
            .env("HOME", home.path())
            .env_remove("CLAUDE_CONFIG_DIR")
            .env("WORKI_PROMPT", "say hi")
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap()
    };
    let default = super::DEFAULT_WRITER_COMMAND;
    let lean = "--tools||--strict-mcp-config|--disable-slash-commands";
    let fresh = format!("--model|haiku|--no-session-persistence|{lean}|-p|say hi|");
    assert_eq!(run(default, None), fresh);
    assert_eq!(run(default, Some("abc")), fresh);
    let project = home.path().join(".claude/projects/-w");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("abc.jsonl"), "").unwrap();
    assert_eq!(
        run(default, Some("abc")),
        format!(
            "--model|haiku|--resume|abc|--fork-session|--no-session-persistence|{lean}|-p|say hi|"
        )
    );
    assert_eq!(run("claude -p {prompt}", Some("abc")), "-p|say hi|");
}

#[test]
fn usage_hook_sums_the_transcript_per_model() {
    let dir = tempfile::tempdir().unwrap();
    let transcript = dir.path().join("t.jsonl");
    let line = |id: &str, model: &str, out: u32| {
        format!(
            r#"{{"type":"assistant","message":{{"id":"{id}","model":"{model}","usage":{{"input_tokens":3,"cache_creation_input_tokens":100,"cache_read_input_tokens":1000,"cache_creation":{{"ephemeral_5m_input_tokens":60,"ephemeral_1h_input_tokens":40}},"output_tokens":{out}}}}}}}"#
        )
    };
    std::fs::write(
        &transcript,
        [
            r#"{"type":"user","message":{"content":"hi"}}"#.to_owned(),
            line("msg_1", "claude-opus-5-5", 50),
            line("msg_1", "claude-opus-5-5", 50),
            line("msg_2", "claude-opus-5-5", 7),
            line("msg_3", "<synthetic>", 0),
        ]
        .join("\n"),
    )
    .unwrap();
    let mut child = sh_c(&USAGE_HOOK.replace("> \"$WORKI_TTY\"", ""))
        .env("WORKI_TTY", "/dev/ttys-test")
        .env_remove("TMUX")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    use std::io::Write;
    write!(
        child.stdin.take().unwrap(),
        r#"{{"session_id":"s","transcript_path":"{}","hook_event_name":"Stop"}}"#,
        transcript.display()
    )
    .unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "\x1b]777;worki;usage;claude-opus-5-5:6:57:200:2000:80\x07"
    );
}

#[test]
fn prompt_hook_reports_the_permission_mode() {
    let settings: serde_json::Value =
        serde_json::from_str(&claude_settings(&ClaudeOptions::default())).unwrap();
    let command = settings["hooks"]["UserPromptSubmit"][0]["hooks"][0]["command"]
        .as_str()
        .unwrap();
    let mut child = sh_c(&command.replace("> \"$WORKI_TTY\"", ""))
        .env("WORKI_TTY", "/dev/ttys-test")
        .env_remove("TMUX")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    use std::io::Write;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(br#"{"session_id":"s","permission_mode":"acceptEdits","prompt":"hi"}"#)
        .unwrap();
    assert_eq!(
        child.wait_with_output().unwrap().stdout,
        b"\x1b]777;worki;mode;acceptEdits\x07\x1b]777;worki;working\x07"
    );
}

#[test]
fn status_line_reports_the_state_and_runs_the_users_status_line() {
    let dir = tempfile::tempdir().unwrap();
    let tty = dir.path().join("tty");
    std::fs::write(
        dir.path().join("settings.json"),
        "{\n  \"statusLine\": {\n    \"type\": \"command\",\n    \"command\": \"printf mine\"\n  }\n}\n",
    )
    .unwrap();
    let mut child = sh_c(STATUS_LINE)
        .env("WORKI_TTY", &tty)
        .env("CLAUDE_CONFIG_DIR", dir.path())
        .env_remove("TMUX")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    use std::io::Write;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(
            br#"{"session_id":"s","model":{"id":"claude-opus-5-5","display_name":"Opus 5.5"},"version":"2.1.319","output_style":{"name":"default"},"cost":{"total_cost_usd":1.25,"total_lines_added":3},"context_window":{"total_input_tokens":5,"context_window_size":200000,"used_percentage":34.5,"current_usage":{"input_tokens":1}},"fast_mode":false,"effort":{"level":"high"},"thinking":{"enabled":true}}"#,
        )
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), "mine");
    assert_eq!(
        std::fs::read_to_string(&tty).unwrap(),
        "\x1b]777;worki;state;model=Opus 5.5;effort=high;fast=false;thinking=true;context=34.5;contextSize=200000;cost=1.25;style=default;version=2.1.319\x07"
    );
}

use super::*;

#[test]
fn agent_command_is_execed() {
    let p = AgentProfile {
        id: "a".into(),
        name: "A".into(),
        command: "aider --verbose".into(),
        install: None,
    };
    let req = session_request(
        Some(&p),
        Path::new("/w"),
        session_env("s1", Path::new("/w")),
        None,
        &ClaudeOptions::default(),
        None,
        false,
    );
    assert_eq!(req.command.as_deref(), Some("exec aider --verbose"));
    let with_prompt = session_request(
        Some(&p),
        Path::new("/w"),
        vec![],
        None,
        &ClaudeOptions::default(),
        Some("fix it's tests"),
        false,
    );
    let out = sh_c(
        &with_prompt
            .command
            .unwrap()
            .replacen("exec aider", "printf '%s|'", 1),
    )
    .output()
    .unwrap();
    assert_eq!(out.stdout, b"--verbose|fix it's tests|");
    assert!(req.env.contains(&("WORKI_SESSION_ID".into(), "s1".into())));
    assert_eq!(
        session_request(
            None,
            Path::new("/w"),
            vec![],
            None,
            &ClaudeOptions::default(),
            None,
            false
        )
        .command,
        None
    );
}

#[test]
fn continues_the_conversation_where_it_ran() {
    let wt = Path::new("/w/fix login");
    let in_dir = "cd '/w/fix login' && claude --resume 'abc'";
    assert_eq!(
        continue_command(&Isolation::None, wt, ChatAgent::Claude, "abc"),
        in_dir
    );
    if worki_isolation::os::USER_ISOLATION {
        let as_agent = continue_command(
            &Isolation::MacUser {
                user: "_worki".into(),
            },
            wt,
            ChatAgent::Claude,
            "abc",
        );
        assert!(as_agent.starts_with("'/usr/bin/sudo' '-n' '-u' '_worki' '-H' '--' "));
        assert!(as_agent.ends_with(&format!("'-l' '-i' '-c' {}", shell_quote(in_dir))));
    }
    let sbx = continue_command(
        &Isolation::DockerSandbox { template: None },
        wt,
        ChatAgent::Claude,
        "abc",
    );
    assert!(sbx.starts_with("sbx exec -it -w '/w/fix login' -e IS_SANDBOX=1 worki-fix-login-"));
    assert!(sbx.ends_with(&format!(
        " bash -lc {}",
        shell_quote("claude --resume 'abc'")
    )));
    assert_eq!(
        continue_command(
            &Isolation::Ssh {
                host: "dev".into(),
                user: Some("me".into()),
                port: Some(2222),
                keep_alive: true,
            },
            wt,
            ChatAgent::Claude,
            "abc"
        ),
        format!("ssh -t -p 2222 'me@dev' {}", shell_quote(in_dir))
    );
}

#[test]
fn chat_history_reads_the_saved_transcript() {
    let home = tempfile::tempdir().unwrap();
    let run = || {
        let out = sh_c(&chat_history_command(ChatAgent::Claude, "abc"))
            .env("HOME", home.path())
            .env_remove("CLAUDE_CONFIG_DIR")
            .output()
            .unwrap();
        (out.status.success(), String::from_utf8(out.stdout).unwrap())
    };
    assert_eq!(run(), (true, String::new()));
    let project = home.path().join(".claude/projects/-w");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("abc.jsonl"), "{\"type\":\"user\"}\n").unwrap();
    assert_eq!(run(), (true, "{\"type\":\"user\"}\n".into()));
}

/// Seeds conversations "abc" and "keep" as `files` lays them out (`{id}` is worki's session
/// id, `{t}` the agent's own), deletes "abc" and returns the files left.
fn delete_leaves(agent: ChatAgent, home_env: &str, files: &[&str]) -> Vec<String> {
    let home = tempfile::tempdir().unwrap();
    for (id, t) in [("abc", "t-1"), ("keep", "t-2")] {
        for file in files {
            let path = home.path().join(file.replace("{id}", id).replace("{t}", t));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, t).unwrap();
        }
    }
    let out = sh_c(&delete_conversation_command(agent, "abc", None))
        .env("HOME", home.path())
        .env_remove(home_env)
        .env_remove("WORKI_AGY_DIR")
        .output()
        .unwrap();
    assert!(out.status.success());
    let mut left: Vec<String> = walkdir(home.path())
        .into_iter()
        .map(|p| {
            p.strip_prefix(home.path())
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect();
    left.sort();
    left
}

fn walkdir(dir: &Path) -> Vec<std::path::PathBuf> {
    std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .flat_map(|e| match e.path() {
            p if p.is_dir() => walkdir(&p),
            p => vec![p],
        })
        .collect()
}

#[test]
fn deleting_a_conversation_keeps_the_others() {
    let cases: &[(ChatAgent, &str, &[&str])] = &[
        (
            ChatAgent::Claude,
            "CLAUDE_CONFIG_DIR",
            &[
                ".claude/projects/-w/{id}.jsonl",
                ".claude/projects/-w/{id}/subagents/a.jsonl",
                ".claude/file-history/{id}/v1",
            ],
        ),
        (
            ChatAgent::Codex,
            "CODEX_HOME",
            &[
                ".codex/worki-sessions/{id}",
                ".codex/sessions/2026/12/16/rollout-2026-12-16T10-00-00-{t}.jsonl",
            ],
        ),
        (
            ChatAgent::Antigravity,
            "WORKI_AGY_DIR",
            &[
                ".gemini/antigravity-cli/worki-sessions/{id}",
                ".gemini/antigravity-cli/conversations/{t}.db",
                ".gemini/antigravity-cli/conversations/{t}.db-wal",
                ".gemini/antigravity-cli/brain/{t}/notes.md",
            ],
        ),
        (
            ChatAgent::Grok,
            "GROK_HOME",
            &[
                ".grok/worki-sessions/{id}",
                ".grok/sessions/%2Fw/{t}/updates.jsonl",
            ],
        ),
    ];
    for (agent, home_env, files) in cases {
        let files = &[files, &[".worki/attachments/{id}/1/a.log"][..]].concat();
        let mut kept: Vec<String> = files
            .iter()
            .map(|f| f.replace("{id}", "keep").replace("{t}", "t-2"))
            .collect();
        kept.sort();
        assert_eq!(delete_leaves(*agent, home_env, files), kept, "{agent:?}");
    }
}

#[test]
fn deletes_a_conversation_worki_did_not_record() {
    let home = tempfile::tempdir().unwrap();
    let saved = home.path().join(".grok/sessions/w/t-1");
    std::fs::create_dir_all(&saved).unwrap();
    let command = delete_conversation_command(ChatAgent::Grok, "abc", Some("t-1"));
    let out = sh_c(&command)
        .env("HOME", home.path())
        .env_remove("GROK_HOME")
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(!saved.exists());
}

#[test]
fn deleting_a_conversation_ignores_ids_that_could_widen_a_glob() {
    for id in ["", "*", "../x", "a b"] {
        assert_eq!(
            delete_conversation_command(ChatAgent::Claude, id, None),
            "true"
        );
    }
}

#[test]
fn codex_gets_its_notify_script_as_valid_toml() {
    let setting: toml::Table = toml::from_str(&super::codex_notify_setting()).unwrap();
    let notify = setting["notify"].as_array().unwrap();
    assert_eq!(notify[2].as_str(), Some(super::CODEX_NOTIFY));
}

#[test]
fn codex_gets_its_mcp_settings_as_valid_toml() {
    let settings: toml::Table =
        toml::from_str(&super::codex_mcp_settings(true).join("\n")).unwrap();
    let worki = &settings["mcp_servers"]["worki"];
    assert_eq!(worki["command"].as_str(), Some("sh"));
    let args = worki["args"].as_array().unwrap();
    assert_eq!(args[1].as_str(), Some(super::MCP_SERVER_COMMAND));
    assert_eq!(
        worki["default_tools_approval_mode"].as_str(),
        Some("approve")
    );
}

#[test]
fn codex_notify_records_the_conversation_and_tells_worki() {
    for payload in [
        r#"{"type":"agent-turn-complete","thread-id":"01a1cc36-bd4a","turn-id":"1"}"#,
        r#"{\type:agent-turn-complete,thread-id:01a1cc36-bd4a,turn-id:1}"#,
        r#"{"type":"agent-turn-complete","thread-id":"01a1cc36-bd4a","cwd":"C:\\w","last-assistant-message":"Done, see \"a b\"."}"#,
    ]
    .into_iter()
    .filter(|p| !cfg!(windows) || p.contains(' '))
    {
        let dir = tempfile::tempdir().unwrap();
        let tty = dir.path().join("tty");
        std::fs::write(&tty, "").unwrap();
        let out = std::process::Command::new(worki_isolation::os::sh())
            .args(["-c", super::CODEX_NOTIFY, "worki", payload])
            .env_remove("TMUX")
            .env("WORKI_SESSION_ID", "s1")
            .env("WORKI_CODEX_SESSIONS", dir.path().join("sessions"))
            .env("WORKI_TTY", &tty)
            .output()
            .unwrap();
        assert!(out.status.success());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("sessions/s1")).ok(),
            Some("01a1cc36-bd4a".into()),
            "{payload}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(
            std::fs::read_to_string(&tty).unwrap(),
            "\x1b]777;notify;Codex;Codex finished\x07"
        );
    }
}

/// Stands in for Codex: logs how it was started to `$LOG`.
const FAKE_CODEX: &str = r#"#!/bin/sh
case "$1" in resume) echo "resume $2" ;; *) echo new ;; esac >> "$LOG"
"#;

/// Runs worki's Codex command for session `s1` against [`FAKE_CODEX`] in `home`.
fn run_codex(home: &Path) {
    use worki_isolation::os::{set_mode, Mode};
    let fake = home.join("codex");
    if !fake.exists() {
        std::fs::write(&fake, FAKE_CODEX).unwrap();
        set_mode(&fake, Mode::Executable).unwrap();
    }
    let profile = AgentProfile {
        id: "codex".into(),
        name: "Codex".into(),
        command: "codex".into(),
        install: None,
    };
    let command =
        super::agent_command(&profile, Some("s1"), &ClaudeOptions::default(), None, false);
    let ok = sh_c(&command)
        .env("PATH", path_with(home))
        .env("HOME", home)
        .env_remove("CODEX_HOME")
        .env("LOG", home.join("log"))
        .status()
        .unwrap()
        .success();
    assert!(ok);
}

#[test]
fn codex_resumes_the_conversation_its_notify_recorded() {
    let home = tempfile::tempdir().unwrap();
    let sessions = home.path().join(".codex/worki-sessions");
    std::fs::create_dir_all(&sessions).unwrap();
    std::fs::write(sessions.join("s1"), "01a1cc36").unwrap();
    run_codex(home.path());
    let log = std::fs::read_to_string(home.path().join("log")).unwrap();
    assert_eq!(log, "resume 01a1cc36\n");
}

#[test]
fn chat_runs_codex_as_an_app_server() {
    let profile = AgentProfile {
        id: "x".into(),
        name: "Codex".into(),
        command: "codex --yolo".into(),
        install: None,
    };
    let (agent, req) = chat_request(
        &profile,
        Path::new("/w"),
        vec![],
        "s1",
        &ClaudeOptions::default(),
        false,
        false,
    )
    .unwrap();
    assert_eq!(agent, ChatAgent::Codex);
    assert_eq!(req.command.as_deref(), Some("exec codex app-server"));
}

#[test]
fn codex_chats_find_the_thread_recorded_for_the_session() {
    let home = tempfile::tempdir().unwrap();
    let sessions = home.path().join(".codex/worki-sessions");
    std::fs::create_dir_all(&sessions).unwrap();
    std::fs::write(sessions.join("s1"), "01a1cc36").unwrap();
    let run = |command: &str| {
        let out = sh_c(command)
            .env("HOME", home.path())
            .env_remove("CODEX_HOME")
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap()
    };
    assert_eq!(
        run(&chat_history_command(ChatAgent::Codex, "s1")),
        "01a1cc36"
    );
    assert_eq!(run(&chat_history_command(ChatAgent::Codex, "s2")), "");
    let resume = continue_command(&Isolation::None, Path::new("/w"), ChatAgent::Codex, "s1");
    assert_eq!(
        run(&resume
            .replace("&& codex", "&& printf '%s|'")
            .replace("cd '/w'", "true")),
        "resume|01a1cc36|"
    );
}

#[test]
fn runs_grok_as_an_acp_server_and_continues_its_conversations() {
    let profile = AgentProfile {
        id: "grok".into(),
        name: "Grok".into(),
        command: "grok --always-approve".into(),
        install: None,
    };
    let (agent, req) = chat_request(
        &profile,
        Path::new("/w"),
        vec![],
        "s1",
        &ClaudeOptions::default(),
        false,
        false,
    )
    .unwrap();
    assert_eq!(agent, ChatAgent::Grok);
    assert_eq!(
        req.command.as_deref(),
        Some("exec grok agent --always-approve stdio")
    );

    let home = tempfile::tempdir().unwrap();
    let run = |command: &str| {
        let out = sh_c(command)
            .env("HOME", home.path())
            .env_remove("GROK_HOME")
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap()
    };
    let resume = |id| {
        continue_command(&Isolation::None, Path::new("/w"), ChatAgent::Grok, id)
            .replace("&& grok", "&& printf '%s|'")
            .replace("cd '/w'", "true")
    };
    assert_eq!(run(&resume("s1")), "--resume|s1|");
    run(&record_acp_session_command(ChatAgent::Grok, "s1", "019a"));
    assert_eq!(run(&chat_history_command(ChatAgent::Grok, "s1")), "019a");
    assert_eq!(run(&resume("s1")), "--resume|019a|");
}

fn run_opencode(command: &str, home: &Path) -> (String, serde_json::Value) {
    let out = sh_c(&command.replace(
        "exec opencode",
        "printf '%s\\n' \"$OPENCODE_CONFIG_CONTENT\"; printf '%s|'",
    ))
    .env("HOME", home)
    .env("WORKI_SESSION_ID", "s1")
    .env_remove("XDG_DATA_HOME")
    .env_remove("OPENCODE_CONFIG_CONTENT")
    .output()
    .unwrap();
    let out = String::from_utf8(out.stdout).unwrap();
    let (config, args) = out.split_once('\n').unwrap();
    (args.to_owned(), serde_json::from_str(config).unwrap())
}

#[test]
fn runs_opencode_as_an_acp_server_with_the_chat_prompt_in_its_config() {
    let (agent, req) = chat_request(
        &profile("opencode --model a/b"),
        Path::new("/w"),
        vec![],
        "s1",
        &ClaudeOptions::default(),
        true,
        false,
    )
    .unwrap();
    assert_eq!(agent, ChatAgent::OpenCode);
    let home = tempfile::tempdir().unwrap();
    let (args, config) = run_opencode(&req.command.unwrap(), home.path());
    assert_eq!(args, "acp|");
    let instructions = config["instructions"][0].as_str().unwrap();
    assert_eq!(
        std::fs::read_to_string(instructions).unwrap(),
        format!("{}\n", chat_prompt(true))
    );
    assert!(config.get("mcp").is_none());
    assert_eq!(
        config["experimental"]["mcp_timeout"],
        MCP_TOOL_TIMEOUT_SECS * 1000
    );
}

#[test]
fn gives_opencode_terminals_the_prompt_and_workis_mcp_server() {
    let request = |mcp| {
        session_request(
            Some(&profile("opencode")),
            Path::new("/w"),
            vec![],
            None,
            &ClaudeOptions::default(),
            Some("fix it"),
            mcp,
        )
        .command
        .unwrap()
    };
    assert_eq!(
        request(false),
        "exec opencode --standalone --prompt 'fix it'"
    );
    let home = tempfile::tempdir().unwrap();
    let (args, config) = run_opencode(&request(true), home.path());
    assert_eq!(args, "--standalone|--prompt|fix it|");
    assert_eq!(
        config["mcp"]["worki"]["command"],
        serde_json::json!(["sh", "-c", MCP_SERVER_COMMAND])
    );
    let instructions = config["instructions"][0].as_str().unwrap();
    assert!(std::fs::read_to_string(instructions)
        .unwrap()
        .starts_with(ORCHESTRATOR_PROMPT));
}

#[test]
fn continues_and_deletes_opencode_conversations() {
    let home = tempfile::tempdir().unwrap();
    let bin = tempfile::tempdir().unwrap();
    let log = home.path().join("log");
    let fake = bin.path().join("opencode");
    std::fs::write(
        &fake,
        format!("#!/bin/sh\necho \"$*\" >> '{}'\n", log.display()),
    )
    .unwrap();
    worki_isolation::os::set_mode(&fake, worki_isolation::os::Mode::Executable).unwrap();
    let run = |command: &str| {
        let out = sh_c(command)
            .env("HOME", home.path())
            .env("PATH", path_with(bin.path()))
            .env_remove("XDG_DATA_HOME")
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap()
    };
    run(&record_acp_session_command(
        ChatAgent::OpenCode,
        "s1",
        "ses_01a",
    ));
    assert_eq!(
        run(&chat_history_command(ChatAgent::OpenCode, "s1")),
        "ses_01a"
    );
    let resume = continue_command(&Isolation::None, Path::new("/w"), ChatAgent::OpenCode, "s1")
        .replace("cd '/w' && ", "");
    run(&resume);
    run(&delete_conversation_command(
        ChatAgent::OpenCode,
        "s1",
        None,
    ));
    assert_eq!(
        std::fs::read_to_string(&log).unwrap(),
        "--standalone --session ses_01a\nsession delete --standalone ses_01a\n"
    );
    assert_eq!(run(&chat_history_command(ChatAgent::OpenCode, "s1")), "");
}

#[test]
fn names_grok_terminal_conversations_after_the_session() {
    let home = tempfile::tempdir().unwrap();
    let command = || {
        let req = session_request(
            Some(&AgentProfile {
                id: "grok".into(),
                name: "Grok".into(),
                command: "grok".into(),
                install: None,
            }),
            Path::new("/w"),
            vec![],
            Some(SessionMeta {
                id: "s1".into(),
                title: "t".into(),
                profile_id: None,
            }),
            &ClaudeOptions::default(),
            Some("hi"),
            true,
        );
        let out = sh_c(&req.command.unwrap().replace("exec grok", "printf '%s|'"))
            .env("HOME", home.path())
            .env_remove("GROK_HOME")
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap()
    };
    assert_eq!(command(), "--session-id|s1|hi|");
    std::fs::create_dir_all(home.path().join(".grok/sessions/%2Fw/s1")).unwrap();
    assert_eq!(command(), "--resume|s1|hi|");
}

#[test]
fn runs_antigravity_as_an_acp_server_and_continues_its_conversations() {
    let profile = AgentProfile {
        id: "agy".into(),
        name: "Antigravity".into(),
        command: "agy --dangerously-skip-permissions".into(),
        install: None,
    };
    let (agent, req) = chat_request(
        &profile,
        Path::new("/w"),
        vec![],
        "s1",
        &ClaudeOptions::default(),
        false,
        false,
    )
    .unwrap();
    assert_eq!(agent, ChatAgent::Antigravity);
    let home = tempfile::tempdir().unwrap();
    let launched = sh_c(
        &req.command
            .unwrap()
            .replace("exec agy", "exec printf '%s|' agy"),
    )
    .env("HOME", home.path())
    .env("WORKI_SESSION_ID", "s1")
    .output()
    .unwrap();
    let folder = home.path().join(".worki/mcp/s1/agy");
    assert_eq!(
        String::from_utf8(launched.stdout).unwrap(),
        format!(
            "agy|acp|--dangerously-skip-permissions|--add-dir|{}/.worki/mcp/s1/agy|",
            shell_home(home.path())
        )
    );
    assert_eq!(
        std::fs::read_to_string(folder.join(".agents/AGENTS.md")).unwrap(),
        format!("{CHAT_PROMPT}\n")
    );

    let run = |command: &str| {
        let out = sh_c(command).env("HOME", home.path()).output().unwrap();
        String::from_utf8(out.stdout).unwrap()
    };
    run(&record_acp_session_command(
        ChatAgent::Antigravity,
        "s1",
        "01d27783",
    ));
    assert!(home
        .path()
        .join(".gemini/antigravity-cli/worki-sessions/s1")
        .exists());
    assert_eq!(
        run(&chat_history_command(ChatAgent::Antigravity, "s1")),
        "01d27783"
    );
    let resume = continue_command(
        &Isolation::None,
        Path::new("/w"),
        ChatAgent::Antigravity,
        "s1",
    );
    assert_eq!(
        run(&resume
            .replace("&& agy", "&& printf '%s|'")
            .replace("cd '/w'", "true")),
        "--conversation|01d27783|"
    );
}

#[test]
fn chat_runs_claude_in_its_json_mode() {
    let profile = |command: &str| AgentProfile {
        id: "c".into(),
        name: "C".into(),
        command: command.into(),
        install: None,
    };
    assert!(chat_request(
        &profile("aider"),
        Path::new("/w"),
        vec![],
        "abc",
        &ClaudeOptions::default(),
        false,
        false
    )
    .is_none());
    let (agent, req) = chat_request(
        &profile("claude --model opus"),
        Path::new("/w"),
        vec![],
        "abc",
        &ClaudeOptions {
            name: "acme/w".into(),
            settings: crate::model::default_claude_settings(),
            ..ClaudeOptions::default()
        },
        false,
        false,
    )
    .unwrap();
    assert_eq!(agent, ChatAgent::Claude);
    assert!(req.stdin && !req.interactive);
    let home = tempfile::tempdir().unwrap();
    let out = sh_c(&req.command.unwrap().replacen(
        "exec claude",
        "printf '%s\\n' \"$HOME\"; printf '%s|'",
        1,
    ))
    .env("HOME", home.path())
    .env_remove("CLAUDE_CONFIG_DIR")
    .output()
    .unwrap();
    let out = String::from_utf8(out.stdout).unwrap();
    let (shell_home, args) = out.split_once('\n').unwrap();
    assert_eq!(
        args,
        "--model|opus|--name|acme/w|-p|--input-format|stream-json|--output-format|stream-json|--verbose|\
--include-partial-messages|--replay-user-messages|--permission-prompt-tool|stdio|--add-dir|HOME/.worki/attachments/abc|--append-system-prompt|PROMPT|\
--settings|{\"sandbox\":{\"allowUnsandboxedCommands\":true,\"enabled\":false,\"filesystem\":{\"allowWrite\":[\"/\"]},\"network\":{\"allowAllUnixSockets\":true}}}|--session-id|abc|"
            .replace("PROMPT", CHAT_PROMPT)
            .replace("HOME", shell_home)
    );
}

#[test]
fn claude_resumes_its_conversation_once_saved() {
    let p = AgentProfile {
        id: "c".into(),
        name: "C".into(),
        command: "claude".into(),
        install: None,
    };
    let meta = SessionMeta {
        id: "abc".into(),
        title: "C".into(),
        profile_id: None,
    };
    let command = session_request(
        Some(&p),
        Path::new("/w"),
        vec![],
        Some(meta),
        &ClaudeOptions::default(),
        None,
        false,
    )
    .command
    .unwrap();
    let run = |home: &Path| {
        let out = sh_c(&command.replacen("exec claude --settings", "printf '%s ' x", 1))
            .env("HOME", home)
            .env_remove("CLAUDE_CONFIG_DIR")
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap()
    };
    let home = tempfile::tempdir().unwrap();
    assert!(run(home.path()).ends_with("--session-id abc "));
    let project = home.path().join(".claude/projects/-w");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("abc.jsonl"), "").unwrap();
    assert!(run(home.path()).ends_with("--resume abc "));
}

#[test]
fn claude_gets_status_hooks_that_survive_the_shell() {
    let p = AgentProfile {
        id: "c".into(),
        name: "C".into(),
        command: "claude".into(),
        install: None,
    };
    let command = session_request(
        Some(&p),
        Path::new("/w"),
        vec![],
        None,
        &ClaudeOptions::default(),
        None,
        false,
    )
    .command
    .unwrap();
    assert!(command.starts_with("export WORKI_TTY=\"$(tty)\"; exec claude --settings '"));
    let named = ClaudeOptions {
        name: "acme/w".into(),
        ..ClaudeOptions::default()
    };
    let named = session_request(Some(&p), Path::new("/w"), vec![], None, &named, None, false);
    assert!(named
        .command
        .unwrap()
        .contains("exec claude --name 'acme/w' --settings '"));

    let out = sh_c(&command.replacen("exec claude --settings", "printf %s", 1))
        .output()
        .unwrap();
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(json.get("sandbox").is_none());
    let isolated: serde_json::Value =
        serde_json::from_str(&super::claude_settings(&ClaudeOptions {
            settings: crate::model::default_claude_settings(),
            ..ClaudeOptions::default()
        }))
        .unwrap();
    assert_eq!(
        isolated["sandbox"],
        crate::model::default_claude_settings()["sandbox"]
    );
    assert!(isolated["hooks"]["Stop"].is_array());
    assert!(json.get("remoteControlAtStartup").is_none());
    let remote: serde_json::Value = serde_json::from_str(&super::claude_settings(&ClaudeOptions {
        remote_control: true,
        ..ClaudeOptions::default()
    }))
    .unwrap();
    assert_eq!(remote["remoteControlAtStartup"], true);
    let hook = json["hooks"]["Stop"][0]["hooks"][0]["command"]
        .as_str()
        .unwrap();
    let printed = sh_c(&hook.replace("> \"$WORKI_TTY\"", ""))
        .env("WORKI_TTY", "/dev/ttys-test")
        .env_remove("TMUX")
        .output()
        .unwrap();
    assert_eq!(printed.stdout, b"\x1b]777;worki;waiting\x07");
    let wrapped = sh_c(&hook.replace("> \"$WORKI_TTY\"", ""))
        .env("WORKI_TTY", "/dev/ttys-test")
        .env("TMUX", "/tmp/tmux-1/worki,1,0")
        .output()
        .unwrap();
    assert_eq!(
        wrapped.stdout,
        b"\x1bPtmux;\x1b\x1b]777;worki;waiting\x07\x1b\\"
    );
}

#[test]
fn tool_calls_mark_working_except_questions() {
    use std::io::Write;
    let settings: serde_json::Value =
        serde_json::from_str(&super::claude_settings(&ClaudeOptions::default())).unwrap();
    let hooks = &settings["hooks"];
    assert!(hooks["PermissionRequest"].is_array() && hooks["PostToolUse"].is_array());
    let hook = hooks["PreToolUse"][0]["hooks"][0]["command"]
        .as_str()
        .unwrap();
    let run = |input: &str| {
        let mut child = sh_c(&hook.replace("> \"$WORKI_TTY\"", ""))
            .env("WORKI_TTY", "/dev/ttys-test")
            .env_remove("TMUX")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap().stdout
    };
    assert_eq!(
        run(r#"{"tool_name":"Bash"}"#),
        b"\x1b]777;worki;working\x07"
    );
    assert_eq!(
        run(r#"{"tool_name": "AskUserQuestion"}"#),
        b"\x1b]777;worki;waiting\x07"
    );
}

fn sh(command: &str, home: &Path) -> std::process::Child {
    sh_c(command)
        .env("HOME", home)
        .env("WORKI_SESSION_ID", "s1")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap()
}

#[test]
fn mcp_link_joins_the_agent_to_worki_across_restarts() {
    use std::io::Write;
    let home = tempfile::tempdir().unwrap();
    let unlinked = Running(sh(MCP_SERVER_COMMAND, home.path()));
    assert!(!unlinked.wait("the unlinked server").success());
    assert!(!home.path().join(".worki/mcp/s1/up").exists());

    let mut link = Running(sh(&mcp_link_command("s1"), home.path()));
    let from_agent = link.lines();
    let mut to_agent = link.0.stdin.take().unwrap();
    assert_eq!(next(&from_agent, "ready"), "ready");
    for round in ["1", "2"] {
        let mut server = Running(sh(MCP_SERVER_COMMAND, home.path()));
        let from_worki = server.lines();
        writeln!(server.0.stdin.as_mut().unwrap(), "ask {round}").unwrap();
        assert_eq!(next(&from_agent, "the ask"), format!("ask {round}"));
        writeln!(to_agent, "answer {round}").unwrap();
        assert_eq!(next(&from_worki, "the answer"), format!("answer {round}"));
    }

    let server = Running(sh(MCP_SERVER_COMMAND, home.path()));
    std::thread::sleep(std::time::Duration::from_millis(200));
    drop(to_agent);
    assert!(link.wait("the link").success());
    assert!(server.wait("the last server").success());
}

/// A child that is killed if the test ends first, so a hang fails in seconds.
struct Running(std::process::Child);

const HANG: std::time::Duration = std::time::Duration::from_secs(20);

impl Running {
    fn lines(&mut self) -> std::sync::mpsc::Receiver<String> {
        use std::io::BufRead;
        let stdout = std::io::BufReader::new(self.0.stdout.take().unwrap());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for line in stdout.lines().map_while(Result::ok) {
                tx.send(line).ok();
            }
        });
        rx
    }

    fn wait(mut self, what: &str) -> std::process::ExitStatus {
        let deadline = std::time::Instant::now() + HANG;
        while std::time::Instant::now() < deadline {
            if let Some(status) = self.0.try_wait().unwrap() {
                return status;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        panic!("{what} still runs after {HANG:?}");
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.0.kill().ok();
        self.0.wait().ok();
    }
}

fn next(lines: &std::sync::mpsc::Receiver<String>, what: &str) -> String {
    lines
        .recv_timeout(HANG)
        .unwrap_or_else(|_| panic!("no {what} within {HANG:?}"))
}

#[test]
fn agy_terminals_find_worki_in_a_folder_of_their_session() {
    let home = tempfile::tempdir().unwrap();
    let command = agent_command(
        &profile("agy --model m"),
        None,
        &ClaudeOptions::default(),
        Some("hi"),
        true,
    )
    .replace("exec agy", "exec printf '%s|' agy");
    let out = sh(&command, home.path()).wait_with_output().unwrap();
    let dir = home.path().join(".worki/mcp/s1/agy");
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        format!(
            "agy|--model|m|--add-dir|{}/.worki/mcp/s1/agy|hi|",
            shell_home(home.path())
        )
    );
    let config: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(dir.join(".agents/mcp_config.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(config["mcpServers"], mcp_servers());
    assert_eq!(
        std::fs::read_to_string(dir.join(".agents/AGENTS.md")).unwrap(),
        format!("{ORCHESTRATOR_PROMPT}\n")
    );
    let plain = agent_command(
        &profile("agy"),
        None,
        &ClaudeOptions::default(),
        None,
        false,
    );
    assert_eq!(plain, "exec agy");
    let remote = agent_command(
        &profile("agy --model m"),
        None,
        &ClaudeOptions {
            remote_control: true,
            ..Default::default()
        },
        Some("hi"),
        false,
    );
    assert_eq!(remote, "exec agy --model m --remote-control 'hi'");
}

fn profile(command: &str) -> AgentProfile {
    AgentProfile {
        id: "p".into(),
        name: "P".into(),
        command: command.into(),
        install: None,
    }
}

#[test]
fn delegates_get_autonomy_by_isolation_and_no_mcp_server() {
    let command = |cmd: &str, confined: bool| {
        delegate_request(&profile(cmd), confined, Path::new("/w"), vec![], "fix it")
            .unwrap()
            .command
            .unwrap()
    };
    assert!(command("claude", true).contains("claude --dangerously-skip-permissions -p 'fix it'"));
    assert!(command("claude", false).contains("claude --permission-mode acceptEdits -p 'fix it'"));
    assert!(command("codex --yolo", true)
        .contains("codex exec --dangerously-bypass-approvals-and-sandbox --skip-git-repo-check"));
    assert!(command("codex", false).contains("codex exec -s workspace-write"));
    assert!(command("agy", true).contains("agy --dangerously-skip-permissions -p 'fix it'"));
    assert!(command("agy", false).contains("agy --mode accept-edits -p 'fix it'"));
    assert!(command("agy --dangerously-skip-permissions", true)
        .contains("agy --dangerously-skip-permissions -p 'fix it'"));
    assert!(command("opencode --model a/b", true).contains(
        "OPENCODE_CONFIG_CONTENT='{}' opencode run --standalone --model a/b --auto 'fix it'"
    ));
    assert!(command("opencode", false).contains(
        "OPENCODE_CONFIG_CONTENT='{\"permission\":{\"bash\":\"ask\",\"webfetch\":\"ask\"}}' opencode run --standalone 'fix it'"
    ));
    for cmd in ["claude", "codex", "agy", "opencode"] {
        assert!(!command(cmd, true).contains("mcp"));
    }
    assert!(delegate_request(&profile("aider"), true, Path::new("/w"), vec![], "x").is_none());
}

use worki_isolation::os::sh_c;

fn shell_home(home: &Path) -> String {
    let out = sh_c("printf %s \"$HOME\"")
        .env("HOME", home)
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap()
}

fn path_with(dir: &Path) -> std::ffi::OsString {
    let rest = std::env::var_os("PATH").unwrap_or_default();
    std::env::join_paths(std::iter::once(dir.to_path_buf()).chain(std::env::split_paths(&rest)))
        .unwrap()
}

fn delegate_with(fake: &str, task: &str) -> std::process::Child {
    let dir = tempfile::tempdir().unwrap().keep();
    let bin = dir.join("claude");
    std::fs::write(&bin, format!("#!/bin/sh\n{fake}\n")).unwrap();
    worki_isolation::os::set_mode(&bin, worki_isolation::os::Mode::Executable).unwrap();
    let req = delegate_request(&profile("claude"), true, &dir, vec![], task).unwrap();
    let path = path_with(&dir);
    sh_c(&req.command.unwrap())
        .env("PATH", path)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap()
}

#[test]
fn a_delegate_answers_on_stdout_and_keeps_its_exit_code() {
    use std::io::Read;
    let mut child = delegate_with("sleep 0.3; echo \"done: $3\"; exit 3", "it's done");
    let _open = child.stdin.take();
    let mut stderr = child.stderr.take().unwrap();
    let (closed, is_closed) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        stderr.read_to_end(&mut Vec::new()).ok();
        closed.send(()).ok();
    });
    assert!(
        is_closed
            .recv_timeout(std::time::Duration::from_secs(5))
            .is_ok(),
        "nothing may keep the output open once the agent is done"
    );
    let mut out = String::new();
    child
        .stdout
        .take()
        .unwrap()
        .read_to_string(&mut out)
        .unwrap();
    assert_eq!(child.wait().unwrap().code(), Some(3));
    assert_eq!(out, "done: it's done\n");
}

#[test]
fn closing_a_delegates_stdin_stops_it() {
    let mut child = delegate_with("sleep 30", "wait");
    std::thread::sleep(std::time::Duration::from_millis(300));
    drop(child.stdin.take());
    let started = std::time::Instant::now();
    let status = child.wait().unwrap();
    assert!(!status.success());
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
}

#[test]
fn callers_get_worki_mcp_server_without_secrets() {
    let claude = session_request(
        Some(&profile("claude")),
        Path::new("/w"),
        vec![("ANTHROPIC_API_KEY".into(), "sk-secret".into())],
        None,
        &ClaudeOptions::default(),
        None,
        true,
    )
    .command
    .unwrap();
    assert!(claude.contains("--mcp-config") && claude.contains("MCP_TOOL_TIMEOUT=3600000"));
    assert!(claude.contains("--append-system-prompt"));
    let codex = agent_command(
        &profile("codex"),
        None,
        &ClaudeOptions::default(),
        None,
        true,
    );
    assert!(codex.contains("mcp_servers.worki.env_vars=[\"WORKI_SESSION_ID\"]"));
    assert!(codex.contains("developer_instructions="));
    assert!(takes_mcp(&profile("agy")) && !takes_mcp(&profile("aider")));
    let (_, chat) = chat_request(
        &profile("codex"),
        Path::new("/w"),
        vec![],
        "s1",
        &ClaudeOptions::default(),
        true,
        false,
    )
    .unwrap();
    assert!(chat
        .command
        .unwrap()
        .starts_with("exec codex app-server -c "));
    for command in [&claude, &codex] {
        assert!(!command.contains("sk-secret"));
    }
}

#[test]
fn codex_callers_that_never_ask_have_run_agent_approved() {
    let approved = "default_tools_approval_mode";
    let terminal = |command| {
        agent_command(
            &profile(command),
            None,
            &ClaudeOptions::default(),
            None,
            true,
        )
    };
    assert!(!terminal("codex").contains(approved));
    for command in [
        "codex --yolo",
        "codex -a never",
        "codex --ask-for-approval=never",
    ] {
        assert!(terminal(command).contains(approved), "{command}");
    }
    let chat = |confined| {
        let (_, req) = chat_request(
            &profile("codex"),
            Path::new("/w"),
            vec![],
            "s1",
            &ClaudeOptions::default(),
            true,
            confined,
        )
        .unwrap();
        req.command.unwrap()
    };
    assert!(chat(true).contains(approved));
    assert!(!chat(false).contains(approved));
}

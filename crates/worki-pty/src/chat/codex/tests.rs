use super::*;

const THREAD: &str = "01a1cc4b-22b1-78f0-a7a9-10d3e94af059";

fn options() -> CodexOptions {
    CodexOptions {
        developer_instructions: Some("be brief".into()),
        confined: false,
        remote_control: false,
    }
}

fn protocol() -> CodexProtocol {
    CodexProtocol::new("worki-1", options())
}

fn sent(lines: &[String]) -> Vec<Value> {
    lines
        .iter()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn parse_all(p: &mut CodexProtocol, lines: &[&str]) -> Vec<ChatEvent> {
    lines.iter().flat_map(|l| p.parse(l)).collect()
}

/// Lines Codex 0.167 printed for a turn that read a file and changed it.
const TURN: &[&str] = &[
    r#"{"id": 1, "result": {"userAgent": "worki/0.167.1 (Mac OS 26.6.2; arm64) claude-desktop (worki; 0)", "codexHome": "/Users/me/.codex", "platformFamily": "unix", "platformOs": "macos"}}"#,
    r#"{"id": 2, "result": {"thread": {"id": "01a1cc4b-22b1-78f0-a7a9-10d3e94af059", "turns": []}, "model": "gpt-6-luna", "modelProvider": "openai", "approvalPolicy": "untrusted", "sandbox": {"type": "workspaceWrite"}, "reasoningEffort": null}}"#,
    r#"{"id": 3, "result": {"data": [{"id": "gpt-6-luna", "model": "gpt-6-luna", "displayName": "GPT-6 Luna", "description": "Fast", "hidden": false, "supportedReasoningEfforts": [{"reasoningEffort": "low", "description": ""}, {"reasoningEffort": "high", "description": ""}], "isDefault": true}, {"id": "secret", "displayName": "Secret", "hidden": true, "supportedReasoningEfforts": []}], "nextCursor": null}}"#,
];

fn started() -> CodexProtocol {
    let mut p = protocol();
    p.start();
    parse_all(&mut p, TURN);
    p.take_replies();
    p.take_state();
    p
}

#[test]
fn reads_the_signed_in_account() {
    let mut p = protocol();
    let start = sent(&p.start());
    assert_eq!(start[5]["method"], "account/read");
    parse_all(&mut p, TURN);
    p.parse(r#"{"id": 5, "result": {"account": {"type": "chatgpt", "email": "me@example.com", "planType": "plus", "workspaceName": null}, "requiresOpenaiAuth": true}}"#);
    let account = p.take_state().unwrap().agent.unwrap().account.unwrap();
    assert_eq!(account.email.as_deref(), Some("me@example.com"));
    assert_eq!(account.plan.as_deref(), Some("plus"));
    assert_eq!(account.organization, None);
}

#[test]
fn offers_skills_and_sends_the_ones_a_message_names() {
    let mut p = started();
    let commands = p.parse(&json!({ "id": 4, "result": { "data": [{ "cwd": "/w", "errors": [], "skills": [
        { "name": "deploy", "description": "Deploys it", "enabled": true, "path": "/s/deploy/SKILL.md", "scope": "user" },
        { "name": "off", "description": "", "enabled": false, "path": "/s/off/SKILL.md", "scope": "user" },
    ]}]}}).to_string());
    assert_eq!(
        commands,
        [ChatEvent::Commands {
            commands: vec![ChatCommand {
                trigger: "$deploy".into(),
                description: Some("Deploys it".into()),
                argument_hint: None,
            }],
        }]
    );
    let sent = sent(&p.message("m1", "$deploy to staging", &[]));
    assert_eq!(
        sent[0]["params"]["input"][0],
        json!({ "type": "skill", "name": "deploy", "path": "/s/deploy/SKILL.md" })
    );
}

#[test]
fn turns_remote_control_on_and_pairs_a_device() {
    let mut p = protocol();
    let start = sent(&p.start());
    assert_eq!(start[0]["params"]["capabilities"]["experimentalApi"], true);
    let remote = |p: &mut CodexProtocol| p.take_state().and_then(|s| s.agent?.remote_control);
    let expect = |state: &str, code: Option<&str>| {
        Some(RemoteControl {
            state: state.into(),
            pairing: true,
            pairing_code: code.map(Into::into),
            pairing_expires: code.map(|_| 33_336_362_096),
            ..Default::default()
        })
    };
    p.parse(r#"{"id": 1, "result": {"userAgent": "worki/0.167.1", "codexHome": "/h"}}"#);
    assert_eq!(remote(&mut p), expect("off", None));

    let enable = sent(&p.set(&ChatSetting::RemoteControl(true)).unwrap()).remove(0);
    assert_eq!(enable["method"], "remoteControl/enable");
    assert_eq!(enable["params"], json!({ "ephemeral": true }));
    assert_eq!(remote(&mut p), expect("connecting", None));
    p.parse(
        r#"{"method": "remoteControl/status/changed", "params": {"status": "connected", "serverName": "mac", "installationId": "i", "environmentId": "e"}}"#,
    );
    assert_eq!(remote(&mut p), expect("connected", None));

    let pair = sent(&p.set(&ChatSetting::RemotePairing).unwrap()).remove(0);
    assert_eq!(pair["method"], "remoteControl/pairing/start");
    assert_eq!(pair["params"], json!({ "manualCode": true }));
    p.parse(
        &json!({
            "id": pair["id"],
            "result": {
                "pairingCode": "long",
                "manualPairingCode": "ABCD-EFGH",
                "environmentId": "e",
                "expiresAt": 33_336_362_096_i64,
            },
        })
        .to_string(),
    );
    assert_eq!(remote(&mut p), expect("connected", Some("ABCD-EFGH")));

    let disable = sent(&p.set(&ChatSetting::RemoteControl(false)).unwrap()).remove(0);
    assert_eq!(disable["method"], "remoteControl/disable");
    p.parse(&json!({ "id": disable["id"], "result": { "status": "disabled" } }).to_string());
    assert_eq!(remote(&mut p), expect("off", None));
}

#[test]
fn starts_with_remote_control_when_asked_to() {
    let mut p = CodexProtocol::new(
        "worki-1",
        CodexOptions {
            remote_control: true,
            ..options()
        },
    );
    let start = sent(&p.start());
    assert_eq!(start.last().unwrap()["method"], "remoteControl/enable");
    parse_all(&mut p, TURN);
    let remote = p.take_state().and_then(|s| s.agent?.remote_control);
    assert_eq!(remote.map(|r| r.state), Some("connecting".into()));
}

#[test]
fn says_why_remote_control_did_not_start() {
    let mut p = protocol();
    let enable = sent(&p.set(&ChatSetting::RemoteControl(true)).unwrap()).remove(0);
    let events = p.parse(
        &json!({ "id": enable["id"], "error": { "code": -32600, "message": "sign in with ChatGPT" } })
            .to_string(),
    );
    assert_eq!(
        events,
        vec![ChatEvent::Notice {
            text: "Couldn't turn on Remote Control: sign in with ChatGPT".into()
        }]
    );
    assert_eq!(
        p.take_state()
            .and_then(|s| s.agent?.remote_control)
            .map(|r| r.state),
        Some("off".into())
    );
}

#[test]
fn shows_what_a_paired_device_sends_and_skips_its_other_threads() {
    let mut p = protocol();
    p.start();
    parse_all(&mut p, TURN);
    let from_device = r#"{"method": "item/started", "params": {"threadId": "01a1cc4b-22b1-78f0-a7a9-10d3e94af059", "item": {"type": "userMessage", "id": "u9", "clientId": "phone-1", "content": [{"type": "text", "text": "from my phone"}]}}}"#;
    assert!(p.parse(from_device).is_empty());

    p.set(&ChatSetting::RemoteControl(true));
    assert_eq!(
        p.parse(from_device),
        vec![ChatEvent::User {
            id: None,
            text: "from my phone".into(),
            attachments: Vec::new(),
        }]
    );
    assert!(p
        .parse(
            r#"{"method": "turn/started", "params": {"threadId": "other", "turn": {"id": "t9"}}}"#
        )
        .is_empty());
}

#[test]
fn starts_a_thread_and_records_it_for_resuming() {
    let mut p = protocol();
    let start = sent(&p.start());
    assert_eq!(start[0]["method"], "initialize");
    assert_eq!(start[1], json!({ "method": "initialized" }));
    assert_eq!(start[2]["method"], "thread/start");
    assert_eq!(start[2]["params"]["sandbox"], "workspace-write");
    assert_eq!(start[2]["params"]["developerInstructions"], "be brief");
    assert_eq!(start[3]["method"], "model/list");

    let events = parse_all(&mut p, TURN);
    assert!(events.contains(&ChatEvent::Session {
        model: Some("gpt-6-luna".into()),
        permission_mode: Some("untrusted".into()),
        effort: None,
    }));
    let Some(ChatEvent::Options {
        models,
        permission_modes,
    }) = events.last()
    else {
        panic!("no options: {events:?}")
    };
    assert_eq!(models.len(), 1);
    assert_eq!(models[0].label, "GPT-6 Luna");
    assert_eq!(models[0].effort_levels, ["low", "high"]);
    assert_eq!(permission_modes, &APPROVAL_POLICIES.map(String::from));

    let replies = sent(&p.take_replies());
    assert_eq!(replies[0]["method"], "fs/createDirectory");
    assert_eq!(
        replies[0]["params"]["path"],
        "/Users/me/.codex/worki-sessions"
    );
    assert_eq!(replies[1]["method"], "fs/writeFile");
    assert_eq!(
        replies[1]["params"]["path"],
        "/Users/me/.codex/worki-sessions/worki-1"
    );
    assert_eq!(
        replies[1]["params"]["dataBase64"],
        base64::engine::general_purpose::STANDARD.encode(THREAD)
    );

    let state = p.take_state().unwrap().agent.unwrap();
    assert_eq!(state.model.as_deref(), Some("GPT-6 Luna"));
    assert_eq!(state.version.as_deref(), Some("0.167.1"));
}

#[test]
fn confined_sessions_turn_codexs_sandbox_off() {
    let mut p = CodexProtocol::new(
        "s",
        CodexOptions {
            developer_instructions: None,
            confined: true,
            remote_control: false,
        },
    );
    let start = sent(&p.start());
    assert_eq!(start[2]["params"]["sandbox"], "danger-full-access");
    assert!(start[2]["params"].get("developerInstructions").is_none());
}

#[test]
fn holds_messages_until_the_thread_exists() {
    let mut p = protocol();
    p.start();
    assert!(p.message("m1", "hi", &[]).is_empty());
    parse_all(&mut p, &TURN[..2]);
    let replies = sent(&p.take_replies());
    let turn = replies
        .iter()
        .find(|r| r["method"] == "turn/start")
        .unwrap();
    assert_eq!(turn["params"]["threadId"], THREAD);
    assert_eq!(turn["params"]["clientUserMessageId"], "m1");
    assert_eq!(turn["params"]["input"][0]["text"], "hi");
}

#[test]
fn reads_a_turn_with_commands_and_streamed_text() {
    let mut p = started();
    let turn = sent(&p.message("m1", "change a.txt", &[]));
    assert_eq!(turn[0]["method"], "turn/start");
    let id = turn[0]["id"].as_u64().unwrap();
    let events = parse_all(
        &mut p,
        &[
            &format!(
                r#"{{"id": {id}, "result": {{"turn": {{"id": "t1", "status": "inProgress"}}}}}}"#
            ),
            r#"{"method": "turn/started", "params": {"threadId": "01a1cc4b-22b1-78f0-a7a9-10d3e94af059", "turn": {"id": "t1"}}}"#,
            r#"{"method": "item/started", "params": {"item": {"type": "userMessage", "id": "u1", "clientId": "m1", "content": []}}}"#,
            r#"{"method": "item/started", "params": {"item": {"type": "agentMessage", "id": "msg1", "text": ""}}}"#,
            r#"{"method": "item/agentMessage/delta", "params": {"itemId": "msg1", "delta": "I'll"}}"#,
            r#"{"method": "item/completed", "params": {"item": {"type": "agentMessage", "id": "msg1", "text": "I'll do it."}}}"#,
            r#"{"method": "item/started", "params": {"item": {"type": "commandExecution", "id": "exec1", "command": "/bin/bash -lc 'cat a.txt'", "status": "inProgress", "commandActions": [{"type": "read", "command": "cat a.txt", "name": "a.txt", "path": "/w/a.txt"}], "aggregatedOutput": null, "exitCode": null}}}"#,
            r#"{"method": "item/completed", "params": {"item": {"type": "commandExecution", "id": "exec1", "command": "/bin/bash -lc 'cat a.txt'", "status": "completed", "commandActions": [{"type": "read", "command": "cat a.txt", "name": "a.txt", "path": "/w/a.txt"}], "aggregatedOutput": "hello\n", "exitCode": 0}}}"#,
            r#"{"method": "item/completed", "params": {"item": {"type": "fileChange", "id": "fc1", "status": "completed", "changes": [{"path": "/w/a.txt", "kind": {"type": "update", "move_path": null}, "diff": "-hello\n+hi\n"}]}}}"#,
            r#"{"method": "thread/tokenUsage/updated", "params": {"tokenUsage": {"total": {"inputTokens": 1000, "cachedInputTokens": 800, "cacheWriteInputTokens": 0, "outputTokens": 50}, "last": {"inputTokens": 500}, "modelContextWindow": 10000}}}"#,
            r#"{"method": "turn/completed", "params": {"turn": {"id": "t1", "status": "completed", "error": null}}}"#,
        ],
    );
    let status = |s: &str| ChatEvent::Status {
        status: s.into(),
        tool: None,
    };
    assert_eq!(
        events,
        vec![
            status("requesting"),
            ChatEvent::UserRead { id: "m1".into() },
            status("writing"),
            ChatEvent::TextDelta {
                id: "msg1".into(),
                text: "I'll".into(),
                parent: None
            },
            ChatEvent::Text {
                id: "msg1".into(),
                text: "I'll do it.".into(),
                parent: None
            },
            ChatEvent::ToolCall {
                id: "exec1".into(),
                name: "Bash".into(),
                input: json!({ "command": "cat a.txt" }),
                parent: None
            },
            ChatEvent::ToolCall {
                id: "exec1".into(),
                name: "Bash".into(),
                input: json!({ "command": "cat a.txt" }),
                parent: None
            },
            ChatEvent::ToolResult {
                id: "exec1".into(),
                output: "hello\n".into(),
                images: Vec::new(),
                is_error: false,
                parent: None
            },
            ChatEvent::ToolCall {
                id: "fc1".into(),
                name: "Edit".into(),
                input: json!({ "file_path": "/w/a.txt", "diff": "-hello\n+hi\n" }),
                parent: None
            },
            ChatEvent::ToolResult {
                id: "fc1".into(),
                output: String::new(),
                images: Vec::new(),
                is_error: false,
                parent: None
            },
            ChatEvent::TurnEnded {
                ok: true,
                interrupted: false,
                error: None
            },
        ]
    );
    let state = p.take_state().unwrap();
    assert_eq!(state.agent.unwrap().context_used, Some(5.0));
    assert_eq!(
        state.usage.unwrap(),
        vec![ModelUsage {
            model: "gpt-6-luna".into(),
            input: 200,
            output: 50,
            cache_write: 0,
            cache_write_1h: 0,
            cache_read: 800,
        }]
    );

    let steer = sent(&p.message("m2", "more", &[]));
    assert_eq!(steer[0]["method"], "turn/start");
}

#[test]
fn steers_and_interrupts_a_running_turn() {
    let mut p = started();
    assert!(p.interrupt().is_empty());
    parse_all(
        &mut p,
        &[r#"{"method": "turn/started", "params": {"turn": {"id": "t1"}}}"#],
    );
    let steer = sent(&p.message("m2", "also this", &[]));
    assert_eq!(steer[0]["method"], "turn/steer");
    assert_eq!(steer[0]["params"]["expectedTurnId"], "t1");
    let interrupt = sent(&p.interrupt());
    assert_eq!(interrupt[0]["method"], "turn/interrupt");
    assert_eq!(interrupt[0]["params"]["turnId"], "t1");
    let events = parse_all(
        &mut p,
        &[
            r#"{"method": "turn/completed", "params": {"turn": {"id": "t1", "status": "interrupted", "error": null}}}"#,
        ],
    );
    assert_eq!(
        events,
        vec![ChatEvent::TurnEnded {
            ok: false,
            interrupted: true,
            error: None
        }]
    );
}

#[test]
fn asks_to_approve_commands_and_edits() {
    let mut p = started();
    let events = parse_all(
        &mut p,
        &[
            r#"{"method": "item/commandExecution/requestApproval", "id": 0, "params": {"itemId": "exec1", "command": "/bin/bash -lc \"printf 'hi' > a.txt\"", "commandActions": [{"type": "unknown", "command": "printf 'hi' > a.txt"}], "reason": null}}"#,
        ],
    );
    assert_eq!(
        events,
        vec![ChatEvent::Permission {
            request_id: "0".into(),
            tool: "Bash".into(),
            input: json!({ "command": "printf 'hi' > a.txt", "description": null }),
            questions: Vec::new(),
        }]
    );
    assert_eq!(
        sent(&p.answer("0", &PermissionAnswer::Allow).unwrap()),
        vec![json!({ "id": 0, "result": { "decision": "accept" } })]
    );
    assert!(p.answer("0", &PermissionAnswer::Allow).is_none());

    parse_all(
        &mut p,
        &[
            r#"{"method": "item/started", "params": {"item": {"type": "fileChange", "id": "fc1", "status": "inProgress", "changes": [{"path": "/w/a.txt", "diff": "+hi\n"}]}}}"#,
            r#"{"method": "item/fileChange/requestApproval", "id": 1, "params": {"itemId": "fc1", "reason": "outside the workspace"}}"#,
        ],
    );
    assert_eq!(
        sent(
            &p.answer("1", &PermissionAnswer::Deny { message: None })
                .unwrap()
        ),
        vec![json!({ "id": 1, "result": { "decision": "decline" } })]
    );
}

#[test]
fn answers_questions_by_their_ids() {
    let mut p = started();
    let events = parse_all(
        &mut p,
        &[
            r#"{"method": "item/tool/requestUserInput", "id": 7, "params": {"itemId": "q", "isBlocking": true, "questions": [{"id": "lang", "header": "Language", "question": "Which language?", "isOther": true, "isSecret": false, "options": [{"label": "Rust", "description": "fast"}]}]}}"#,
        ],
    );
    let Some(ChatEvent::Permission { questions, .. }) = events.first() else {
        panic!("{events:?}")
    };
    assert_eq!(questions[0].question, "Which language?");
    assert_eq!(questions[0].options[0].label, "Rust");
    let answers = [("Which language?".to_owned(), "Rust".to_owned())].into();
    assert_eq!(
        sent(
            &p.answer("7", &PermissionAnswer::Answers { answers })
                .unwrap()
        ),
        vec![json!({ "id": 7, "result": { "answers": { "lang": { "answers": ["Rust"] } } } })]
    );
}

#[test]
fn asks_before_an_mcp_tool_runs() {
    let mut p = started();
    let events = parse_all(
        &mut p,
        &[
            r#"{"method": "mcpServer/elicitation/request", "id": 4, "params": {"serverName": "worki", "mode": "form", "_meta": {"codex_approval_kind": "mcp_tool_call", "tool_name": "run_agent", "tool_params": {"agent": "agy", "task": "ping"}}, "message": "Allow?", "requestedSchema": {"type": "object", "properties": {}}}}"#,
        ],
    );
    assert_eq!(
        events,
        vec![ChatEvent::Permission {
            request_id: "4".into(),
            tool: "worki.run_agent".into(),
            input: json!({ "agent": "agy", "task": "ping" }),
            questions: Vec::new(),
        }]
    );
    assert_eq!(
        sent(&p.answer("4", &PermissionAnswer::Allow).unwrap()),
        vec![json!({ "id": 4, "result": { "action": "accept", "content": {} } })]
    );
}

#[test]
fn refuses_requests_it_doesnt_handle_and_reports_resolved_ones() {
    let mut p = started();
    assert!(parse_all(
        &mut p,
        &[r#"{"method": "mcpServer/elicitation/request", "id": 9, "params": {}}"#]
    )
    .is_empty());
    assert_eq!(sent(&p.take_replies())[0]["error"]["code"], -32601);

    parse_all(
        &mut p,
        &[
            r#"{"method": "item/commandExecution/requestApproval", "id": 3, "params": {"command": "ls"}}"#,
        ],
    );
    assert_eq!(
        parse_all(
            &mut p,
            &[r#"{"method": "serverRequest/resolved", "params": {"requestId": 3}}"#]
        ),
        vec![ChatEvent::PermissionResolved {
            request_id: "3".into(),
            allowed: false,
            elsewhere: false,
        }]
    );
}

#[test]
fn applies_settings_to_the_next_turn() {
    let mut p = started();
    assert_eq!(
        p.set(&ChatSetting::Model("gpt-5.6-terra".into())),
        Some(Vec::new())
    );
    p.set(&ChatSetting::Effort("high".into()));
    p.set(&ChatSetting::PermissionMode("never".into()));
    assert!(p.set(&ChatSetting::PermissionMode("plan".into())).is_none());
    assert_eq!(
        p.take_events().last(),
        Some(&ChatEvent::Session {
            model: Some("gpt-5.6-terra".into()),
            permission_mode: Some("never".into()),
            effort: Some("high".into()),
        })
    );
    let turn = sent(&p.message("m", "go", &[]));
    assert_eq!(turn[0]["params"]["model"], "gpt-5.6-terra");
    assert_eq!(turn[0]["params"]["effort"], "high");
    assert_eq!(turn[0]["params"]["approvalPolicy"], "never");
}

#[test]
fn keeps_settings_chosen_before_the_thread_started() {
    let mut p = protocol();
    p.start();
    p.set(&ChatSetting::PermissionMode("never".into()));
    let events = parse_all(&mut p, &TURN[..2]);
    assert!(matches!(
        events.last(),
        Some(ChatEvent::Session { permission_mode: Some(m), model: Some(_), .. }) if m == "never"
    ));
}

#[test]
fn resumes_the_recorded_thread_with_its_conversation() {
    let mut p = protocol();
    assert!(p.history(&format!("{THREAD}\n")).is_empty());
    let start = sent(&p.start());
    assert_eq!(start[2]["method"], "thread/resume");
    assert_eq!(start[2]["params"]["threadId"], THREAD);
    let events = parse_all(
        &mut p,
        &[
            TURN[0],
            r#"{"id": 2, "result": {"thread": {"id": "01a1cc4b-22b1-78f0-a7a9-10d3e94af059", "turns": [{"id": "t1", "items": [{"type": "userMessage", "id": "u1", "clientId": null, "content": [{"type": "text", "text": "Run 'cat a.txt'", "text_elements": []}]}, {"type": "commandExecution", "id": "exec1", "command": "/bin/bash -lc 'cat a.txt'", "status": "completed", "commandActions": [], "aggregatedOutput": "hello\n", "exitCode": 0}, {"type": "agentMessage", "id": "msg1", "text": "It says hello."}]}]}, "model": "gpt-6-luna", "approvalPolicy": "untrusted", "reasoningEffort": "high"}}"#,
        ],
    );
    assert_eq!(
        events[0],
        ChatEvent::User {
            id: None,
            text: "Run 'cat a.txt'".into(),
            attachments: Vec::new()
        }
    );
    assert_eq!(
        events[1],
        ChatEvent::ToolCall {
            id: "exec1".into(),
            name: "Bash".into(),
            input: json!({ "command": "/bin/bash -lc 'cat a.txt'" }),
            parent: None
        }
    );
    assert!(matches!(&events[3], ChatEvent::Text { text, .. } if text == "It says hello."));
    assert!(matches!(&events[4], ChatEvent::Notice { .. }));
    assert!(matches!(&events[5], ChatEvent::TurnEnded { ok: true, .. }));
    assert!(matches!(&events[6], ChatEvent::Session { effort: Some(e), .. } if e == "high"));
}

#[test]
fn starts_over_when_the_thread_cant_be_resumed() {
    let mut p = protocol();
    p.history(THREAD);
    p.start();
    let events = parse_all(
        &mut p,
        &[r#"{"id": 2, "error": {"code": -32600, "message": "no rollout found"}}"#],
    );
    assert!(matches!(&events[0], ChatEvent::Notice { text } if text.contains("no rollout found")));
    let replies = sent(&p.take_replies());
    assert_eq!(replies[0]["method"], "thread/start");
}

#[test]
fn sends_attachments_as_input() {
    let mut p = started();
    let lines = sent(&p.message(
        "m",
        "",
        &[
            Attachment::Text {
                name: "a.md".into(),
                text: "# A".into(),
            },
            Attachment::Image {
                name: "s.png".into(),
                media_type: "image/png".into(),
                data: "AAAA".into(),
            },
        ],
    ));
    let input = &lines[0]["params"]["input"];
    assert_eq!(input.as_array().unwrap().len(), 2);
    assert!(input[0]["text"].as_str().unwrap().contains("# A"));
    assert_eq!(input[1]["url"], "data:image/png;base64,AAAA");
}

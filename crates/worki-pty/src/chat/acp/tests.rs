use super::*;

const SESSION: &str = "9f1c2d3e-0000-4000-8000-000000000001";

fn sent(lines: &[String]) -> Vec<Value> {
    lines
        .iter()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn parse_all(p: &mut AcpProtocol, lines: &[&str]) -> Vec<ChatEvent> {
    lines.iter().flat_map(|l| p.parse(l)).collect()
}

/// An agent's answers to `initialize` and `session/new`.
const STARTED: &[&str] = &[
    r#"{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1,"authMethods":[],"agentInfo":{"name":"gemini-cli","title":"Gemini CLI","version":"0.72.0"},"agentCapabilities":{"loadSession":true}}}"#,
    r#"{"jsonrpc":"2.0","id":2,"result":{"sessionId":"9f1c2d3e-0000-4000-8000-000000000001","modes":{"availableModes":[{"id":"default","name":"Default"},{"id":"autoEdit","name":"Auto Edit"},{"id":"yolo","name":"YOLO"}],"currentModeId":"default"},"models":{"availableModels":[{"modelId":"auto","name":"Auto","description":"Picks for you"},{"modelId":"gemini-3-pro","name":"Gemini 3 Pro"}],"currentModelId":"auto"}}}"#,
];

fn started() -> AcpProtocol {
    let mut p = AcpProtocol::new(AcpAgent::Antigravity, "/w");
    p.start();
    parse_all(&mut p, STARTED);
    p.take_replies();
    p.take_state();
    p
}

#[test]
fn names_mcp_tools_with_their_input() {
    let (name, input) = tool(&json!({
        "name": "mcp_worki_run_agent",
        "kind": "other",
        "title": "Run mcp_worki_run_agent",
        "rawInput": { "agent": "claude", "task": "ping" },
    }));
    assert_eq!(name, "mcp_worki_run_agent");
    assert_eq!(input, json!({ "agent": "claude", "task": "ping" }));
    let (name, _) = tool(&json!({ "name": "subagent", "kind": "think", "rawInput": {} }));
    assert_eq!(name, "Agent");
}

#[test]
fn gives_each_session_its_mcp_servers() {
    let server = json!({ "name": "worki", "command": "sh", "args": [], "env": [] });
    let mut p = AcpProtocol::new(AcpAgent::Antigravity, "/w").with_mcp_server(server.clone());
    let start = sent(&p.start());
    assert_eq!(start[1]["params"]["mcpServers"], json!([server]));
    assert_eq!(
        sent(&AcpProtocol::new(AcpAgent::Antigravity, "/w").start())[1]["params"]["mcpServers"],
        json!([])
    );
}

#[test]
fn opens_a_session_and_offers_its_models_and_modes() {
    let mut p = AcpProtocol::new(AcpAgent::Antigravity, "/w");
    let start = sent(&p.start());
    assert_eq!(start[0]["method"], "initialize");
    assert_eq!(start[1]["method"], "session/new");
    assert_eq!(start[1]["params"]["cwd"], "/w");

    let events = parse_all(&mut p, STARTED);
    let Some(ChatEvent::Options {
        models,
        permission_modes,
    }) = events.first()
    else {
        panic!("{events:?}")
    };
    assert_eq!(models[1].label, "Gemini 3 Pro");
    assert_eq!(permission_modes, &["default", "autoEdit", "yolo"]);
    assert_eq!(
        events[1],
        ChatEvent::Session {
            model: Some("auto".into()),
            permission_mode: Some("default".into()),
            effort: None,
        }
    );
    let state = p.take_state().unwrap();
    assert_eq!(state.conversation.as_deref(), Some(SESSION));
    let agent = state.agent.unwrap();
    assert_eq!(agent.version.as_deref(), Some("0.72.0"));
    assert_eq!(agent.model.as_deref(), Some("Auto"));
}

#[test]
fn runs_a_prompt_with_text_and_tools() {
    let mut p = started();
    let prompt = sent(&p.message("m1", "list files", &[]));
    assert_eq!(prompt[0]["method"], "session/prompt");
    assert_eq!(prompt[0]["params"]["sessionId"], SESSION);
    assert_eq!(prompt[0]["params"]["prompt"][0]["text"], "list files");
    let id = prompt[0]["id"].as_u64().unwrap();

    let events = parse_all(
        &mut p,
        &[
            r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s","update":{"sessionUpdate":"agent_thought_chunk","content":{"type":"text","text":"**Plan**"}}}}"#,
            r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Let me "}}}}"#,
            r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"look."}}}}"#,
            r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s","update":{"sessionUpdate":"tool_call","toolCallId":"ls-1","status":"in_progress","title":"ls -la","content":[],"locations":[],"kind":"execute"}}}"#,
            r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s","update":{"sessionUpdate":"tool_call_update","toolCallId":"ls-1","status":"completed","content":[{"type":"content","content":{"type":"text","text":"a.txt"}}],"kind":"execute"}}}"#,
            r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"One file."}}}}"#,
            r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s","update":{"sessionUpdate":"usage_update","used":2000,"size":1000000}}}"#,
            &format!(
                r#"{{"jsonrpc":"2.0","id":{id},"result":{{"stopReason":"end_turn","usage":{{"inputTokens":1500,"outputTokens":500,"cachedReadTokens":1000,"totalTokens":2000}}}}}}"#
            ),
        ],
    );
    let delta = |id: &str, text: &str| ChatEvent::TextDelta {
        id: id.into(),
        text: text.into(),
        parent: None,
    };
    let text = |id: &str, text: &str| ChatEvent::Text {
        id: id.into(),
        text: text.into(),
        parent: None,
    };
    let status = |s: &str| ChatEvent::Status {
        status: s.into(),
        tool: None,
    };
    assert_eq!(
        events,
        vec![
            ChatEvent::UserRead { id: "m1".into() },
            status("requesting"),
            status("thinking"),
            delta("text-1", "Let me "),
            delta("text-1", "look."),
            text("text-1", "Let me look."),
            ChatEvent::ToolCall {
                id: "ls-1".into(),
                name: "Bash".into(),
                input: json!({ "command": "ls -la" }),
                parent: None
            },
            ChatEvent::ToolResult {
                id: "ls-1".into(),
                output: "a.txt".into(),
                images: Vec::new(),
                is_error: false,
                parent: None
            },
            delta("text-2", "One file."),
            text("text-2", "One file."),
            ChatEvent::TurnEnded {
                ok: true,
                interrupted: false,
                error: None
            },
        ]
    );
    let state = p.take_state().unwrap();
    assert_eq!(state.agent.unwrap().context_used, Some(0.2));
    assert_eq!(state.usage.unwrap()[0].cache_read, 1000);
}

#[test]
fn sends_settings_asked_before_the_session_ahead_of_the_first_prompt() {
    let mut p = AcpProtocol::new(AcpAgent::Antigravity, "/w");
    p.start();
    assert_eq!(
        p.set(&ChatSetting::Model("gemini-3-pro".into())),
        Some(Vec::new())
    );
    assert_eq!(
        p.set(&ChatSetting::PermissionMode("yolo".into())),
        Some(Vec::new())
    );
    assert!(p.set(&ChatSetting::Effort("high".into())).is_none());
    p.message("m1", "first", &[]);
    parse_all(&mut p, STARTED);
    let methods: Vec<_> = sent(&p.take_replies())
        .iter()
        .map(|r| r["method"].as_str().unwrap_or_default().to_owned())
        .collect();
    assert_eq!(
        methods,
        ["session/set_model", "session/set_mode", "session/prompt"]
    );
}

#[test]
fn holds_messages_until_the_prompt_before_them_ends() {
    let mut p = AcpProtocol::new(AcpAgent::Antigravity, "/w");
    p.start();
    assert!(p.message("m1", "first", &[]).is_empty());
    parse_all(&mut p, STARTED);
    let replies = sent(&p.take_replies());
    assert_eq!(replies[0]["params"]["prompt"][0]["text"], "first");
    let first = replies[0]["id"].as_u64().unwrap();

    assert!(p.message("m2", "second", &[]).is_empty());
    p.parse(&format!(
        r#"{{"jsonrpc":"2.0","id":{first},"result":{{"stopReason":"end_turn"}}}}"#
    ));
    let replies = sent(&p.take_replies());
    assert_eq!(replies[0]["params"]["prompt"][0]["text"], "second");
}

#[test]
fn asks_to_allow_an_edit_and_answers_with_the_agents_options() {
    let mut p = started();
    let events = parse_all(
        &mut p,
        &[
            r#"{"jsonrpc":"2.0","id":0,"method":"session/request_permission","params":{"sessionId":"s","options":[{"optionId":"proceed_always","name":"Allow for this session","kind":"allow_always"},{"optionId":"proceed_once","name":"Allow","kind":"allow_once"},{"optionId":"cancel","name":"Reject","kind":"reject_once"}],"toolCall":{"toolCallId":"edit-1","status":"pending","title":"a.txt","content":[{"type":"diff","path":"/w/a.txt","oldText":"hello","newText":"hi"}],"locations":[{"path":"/w/a.txt"}],"kind":"edit"}}}"#,
        ],
    );
    assert_eq!(
        events,
        vec![ChatEvent::Permission {
            request_id: "0".into(),
            tool: "Edit".into(),
            input: json!({ "file_path": "/w/a.txt", "old_string": "hello", "new_string": "hi" }),
            questions: Vec::new(),
        }]
    );
    assert_eq!(
        sent(&p.answer("0", &PermissionAnswer::Allow).unwrap())[0]["result"],
        json!({ "outcome": { "outcome": "selected", "optionId": "proceed_once" } })
    );
    assert!(p.answer("0", &PermissionAnswer::Allow).is_none());
}

#[test]
fn denies_with_the_reject_option() {
    let mut p = started();
    p.parse(r#"{"jsonrpc":"2.0","id":"r","method":"session/request_permission","params":{"options":[{"optionId":"proceed_once","kind":"allow_once"},{"optionId":"cancel","kind":"reject_once"}],"toolCall":{"title":"rm -rf x","kind":"execute"}}}"#);
    let reply = sent(
        &p.answer("r", &PermissionAnswer::Deny { message: None })
            .unwrap(),
    );
    assert_eq!(reply[0]["id"], "r");
    assert_eq!(reply[0]["result"]["outcome"]["optionId"], "cancel");
}

#[test]
fn interrupting_cancels_the_prompt_and_open_requests() {
    let mut p = started();
    assert!(p.interrupt().is_empty());
    let id = sent(&p.message("m1", "go", &[]))[0]["id"].as_u64().unwrap();
    p.parse(r#"{"jsonrpc":"2.0","id":5,"method":"session/request_permission","params":{"options":[],"toolCall":{"title":"x","kind":"execute"}}}"#);
    let lines = sent(&p.interrupt());
    assert_eq!(
        p.take_events(),
        vec![ChatEvent::PermissionResolved {
            request_id: "5".into(),
            allowed: false,
            elsewhere: false
        }]
    );
    assert_eq!(lines[0]["result"]["outcome"]["outcome"], "cancelled");
    assert_eq!(lines[1]["method"], "session/cancel");
    assert_eq!(lines[1]["params"]["sessionId"], SESSION);
    let events = p.parse(&format!(
        r#"{{"jsonrpc":"2.0","id":{id},"result":{{"stopReason":"cancelled"}}}}"#
    ));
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
fn changes_mode_and_model_once_the_agent_accepts() {
    let mut p = started();
    assert!(p
        .set(&ChatSetting::PermissionMode("bypassPermissions".into()))
        .is_none());
    assert!(p.set(&ChatSetting::Effort("high".into())).is_none());
    let line = sent(&p.set(&ChatSetting::PermissionMode("yolo".into())).unwrap());
    assert_eq!(line[0]["method"], "session/set_mode");
    assert_eq!(line[0]["params"]["modeId"], "yolo");
    let id = line[0]["id"].as_u64().unwrap();
    let events = p.parse(&format!(r#"{{"jsonrpc":"2.0","id":{id},"result":{{}}}}"#));
    assert!(
        matches!(&events[0], ChatEvent::Session { permission_mode: Some(m), .. } if m == "yolo")
    );

    let line = sent(&p.set(&ChatSetting::Model("gemini-3-pro".into())).unwrap());
    assert_eq!(line[0]["method"], "session/set_model");
    let id = line[0]["id"].as_u64().unwrap();
    p.parse(&format!(r#"{{"jsonrpc":"2.0","id":{id},"result":{{}}}}"#));
    assert_eq!(
        p.take_state().unwrap().agent.unwrap().model.as_deref(),
        Some("Gemini 3 Pro")
    );
}

#[test]
fn reads_models_and_modes_from_config_options_and_sets_them_there() {
    let mut p = AcpProtocol::new(AcpAgent::OpenCode, "/w");
    p.start();
    let events = parse_all(
        &mut p,
        &[
            r#"{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1,"agentInfo":{"name":"OpenCode","version":"2.6.6"}}}"#,
            r#"{"jsonrpc":"2.0","id":2,"result":{"sessionId":"ses_1","configOptions":[{"id":"model","category":"model","type":"select","currentValue":"opencode/big-pickle","options":[{"value":"opencode/big-pickle","name":"OpenCode / Big Pickle"},{"value":"anthropic/claude-sonnet-5-5","name":"Anthropic / Claude Sonnet 5.5"}]},{"id":"effort","category":"thought_level","type":"select","currentValue":"default","options":[{"value":"low","name":"Low"}]},{"id":"mode","category":"mode","type":"select","currentValue":"build","options":[{"value":"build","name":"Build"},{"value":"plan","name":"Plan"}]}]}}"#,
        ],
    );
    let Some(ChatEvent::Options {
        models,
        permission_modes,
    }) = events.first()
    else {
        panic!("{events:?}")
    };
    assert_eq!(models[1].value, "anthropic/claude-sonnet-5-5");
    assert_eq!(permission_modes, &["build", "plan"]);
    assert_eq!(
        p.take_state().unwrap().agent.unwrap().model.as_deref(),
        Some("OpenCode / Big Pickle")
    );

    let line = sent(&p.set(&ChatSetting::PermissionMode("plan".into())).unwrap());
    assert_eq!(line[0]["method"], "session/set_config_option");
    assert_eq!(
        line[0]["params"],
        json!({ "sessionId": "ses_1", "configId": "mode", "value": "plan" })
    );
    let line = sent(
        &p.set(&ChatSetting::Model("anthropic/claude-sonnet-5-5".into()))
            .unwrap(),
    );
    assert_eq!(line[0]["params"]["configId"], "model");
    let id = line[0]["id"].as_u64().unwrap();
    p.parse(&format!(
        r#"{{"jsonrpc":"2.0","id":{id},"result":{{"configOptions":[]}}}}"#
    ));
    assert_eq!(
        p.take_state().unwrap().agent.unwrap().model.as_deref(),
        Some("Anthropic / Claude Sonnet 5.5")
    );
}

#[test]
fn loads_the_recorded_session_with_its_conversation() {
    let mut p = AcpProtocol::new(AcpAgent::Antigravity, "/w");
    assert!(p.history(&format!("{SESSION}\n")).is_empty());
    let start = sent(&p.start());
    assert_eq!(start[1]["method"], "session/load");
    assert_eq!(start[1]["params"]["sessionId"], SESSION);
    let events = parse_all(
        &mut p,
        &[
            STARTED[0],
            r#"{"jsonrpc":"2.0","method":"session/update","params":{"update":{"sessionUpdate":"user_message_chunk","content":{"type":"text","text":"hi"}}}}"#,
            r#"{"jsonrpc":"2.0","method":"session/update","params":{"update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Hello!"}}}}"#,
            r#"{"jsonrpc":"2.0","id":2,"result":{"modes":{"availableModes":[{"id":"default"}],"currentModeId":"default"},"models":{"availableModels":[],"currentModelId":"auto"}}}"#,
        ],
    );
    assert_eq!(
        events[0],
        ChatEvent::User {
            id: None,
            text: "hi".into(),
            attachments: Vec::new()
        }
    );
    assert!(matches!(&events[1], ChatEvent::Text { text, .. } if text == "Hello!"));
    assert!(matches!(&events[2], ChatEvent::Notice { .. }));
    assert!(matches!(&events[3], ChatEvent::TurnEnded { ok: true, .. }));
    let prompt = sent(&p.message("m", "more", &[]));
    assert_eq!(prompt[0]["params"]["sessionId"], SESSION);
}

#[test]
fn starts_over_when_the_session_cant_be_loaded() {
    let mut p = AcpProtocol::new(AcpAgent::Antigravity, "/w");
    p.history(SESSION);
    p.start();
    let events = parse_all(
        &mut p,
        &[
            r#"{"jsonrpc":"2.0","id":2,"error":{"code":-32000,"message":"Invalid session identifier"}}"#,
        ],
    );
    assert!(matches!(&events[0], ChatEvent::Notice { text } if text.contains("Invalid session")));
    assert_eq!(sent(&p.take_replies())[0]["method"], "session/new");
    p.take_state();
    p.parse(
        &STARTED[1]
            .replace("\"id\":2", "\"id\":3")
            .replace(SESSION, "new-session"),
    );
    assert_eq!(
        p.take_state().unwrap().conversation.as_deref(),
        Some("new-session")
    );
}

#[test]
fn says_how_to_sign_in_when_antigravity_has_no_login() {
    let mut p = AcpProtocol::new(AcpAgent::Antigravity, "/w");
    p.start();
    let events = parse_all(
        &mut p,
        &[
            r#"{"jsonrpc":"2.0","id":2,"error":{"code":-32000,"message":"Authentication required"}}"#,
        ],
    );
    assert!(matches!(&events[0], ChatEvent::Notice { text } if text.contains("Run `agy`")));
}

#[test]
fn signs_antigravity_in_with_an_api_key_before_the_session_opens() {
    let mut p = AcpProtocol::new(AcpAgent::Antigravity, "/w").with_auth("gemini-api-key");
    let start = sent(&p.start());
    assert_eq!(start[1]["method"], "authenticate");
    assert_eq!(start[1]["params"]["methodId"], "gemini-api-key");
    assert_eq!(start[2]["method"], "session/new");
    parse_all(
        &mut p,
        &[
            r#"{"jsonrpc":"2.0","result":{},"id":2}"#,
            r#"{"jsonrpc":"2.0","result":{"sessionId":"01d27783-3c4d-4f52-b954-6c4fd24a8240","models":{"availableModels":[{"modelId":"gemini-3.1-pro-low","name":"Gemini 3.1 Pro (Low)"}],"currentModelId":"gemini-3.1-pro-low"},"modes":{"currentModeId":"default","availableModes":[{"id":"default","name":"Default"},{"id":"accept-edits","name":"Accept edits"},{"id":"plan","name":"Plan"}]}},"id":3}"#,
        ],
    );
    let line = sent(
        &p.set(&ChatSetting::PermissionMode("accept-edits".into()))
            .unwrap(),
    );
    assert_eq!(
        line[0]["params"]["sessionId"],
        "01d27783-3c4d-4f52-b954-6c4fd24a8240"
    );
}

#[test]
fn gives_grok_the_chat_rules_and_its_own_sign_in_hint() {
    let mut p = AcpProtocol::new(AcpAgent::Grok, "/w").with_rules("Use mermaid.");
    let start = sent(&p.start());
    assert_eq!(start[1]["method"], "session/new");
    assert_eq!(start[1]["params"]["_meta"]["rules"], "Use mermaid.");
    let events = parse_all(
        &mut p,
        &[
            r#"{"jsonrpc":"2.0","id":2,"error":{"code":-32000,"message":"Authentication required"}}"#,
        ],
    );
    assert!(matches!(
        &events[0],
        ChatEvent::Notice { text } if text.starts_with("Grok isn't signed in") && text.contains("grok login")
    ));
    let plain = sent(
        &AcpProtocol::new(AcpAgent::Antigravity, "/w")
            .with_rules("Use mermaid.")
            .start(),
    );
    assert!(plain[1]["params"].get("_meta").is_none());
}

#[test]
fn tells_how_to_sign_antigravity_in_where_it_runs() {
    let error =
        r#"{"jsonrpc":"2.0","error":{"code":-32000,"message":"Authentication required"},"id":2}"#;
    let notice = |mut p: AcpProtocol| {
        p.start();
        match parse_all(&mut p, &[error]).remove(0) {
            ChatEvent::Notice { text } => text,
            other => panic!("{other:?}"),
        }
    };
    let on_mac = notice(AcpProtocol::new(AcpAgent::Antigravity, "/w"));
    assert!(on_mac.starts_with("Antigravity isn't signed in") && on_mac.contains("Run `agy`"));
    let in_container = notice(AcpProtocol::new(AcpAgent::Antigravity, "/w").in_container());
    assert!(in_container.contains("Antigravity account") && !in_container.contains("Run `agy`"));
}

#[test]
fn tells_how_to_sign_opencode_in_where_it_runs() {
    let error =
        r#"{"jsonrpc":"2.0","error":{"code":-32000,"message":"Authentication required"},"id":2}"#;
    let notice = |mut p: AcpProtocol| {
        p.start();
        match parse_all(&mut p, &[error]).remove(0) {
            ChatEvent::Notice { text } => text,
            other => panic!("{other:?}"),
        }
    };
    let on_mac = notice(AcpProtocol::new(AcpAgent::OpenCode, "/w").with_rules("Use mermaid."));
    assert!(
        on_mac.starts_with("OpenCode isn't signed in") && on_mac.contains("opencode auth login")
    );
    let in_container = notice(AcpProtocol::new(AcpAgent::OpenCode, "/w").in_container());
    assert!(in_container.contains("API key as a secret"));
    let start = sent(
        &AcpProtocol::new(AcpAgent::OpenCode, "/w")
            .with_rules("Use mermaid.")
            .start(),
    );
    assert!(start[1]["params"].get("_meta").is_none());
}

#[test]
fn sends_attachments_as_content_blocks() {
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
    let prompt = &lines[0]["params"]["prompt"];
    assert!(prompt[0]["text"].as_str().unwrap().contains("# A"));
    assert_eq!(
        prompt[1],
        json!({ "type": "image", "mimeType": "image/png", "data": "AAAA" })
    );
}

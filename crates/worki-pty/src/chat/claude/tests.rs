use std::collections::BTreeMap;

use serde_json::{json, Value};

use super::*;

/// Lines as Claude Code 2.1.319 printed them, trimmed to the fields worki reads.
const TURN: &[&str] = &[
    r#"{"type":"system","subtype":"init","model":"claude-haiku-5-5","permissionMode":"default","claude_code_version":"2.1.319","output_style":"default","session_id":"s"}"#,
    r#"{"type":"system","subtype":"status","status":"requesting","session_id":"s"}"#,
    r#"{"type":"stream_event","event":{"type":"message_start","message":{"id":"msg_1","model":"claude-haiku-5-5"}},"parent_tool_use_id":null}"#,
    r#"{"type":"stream_event","event":{"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"toolu_1","name":"Bash","input":{}}},"parent_tool_use_id":null}"#,
    r#"{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"command\": \"ls\"}"}},"parent_tool_use_id":null}"#,
    r#"{"type":"assistant","message":{"id":"msg_1","content":[{"type":"tool_use","id":"toolu_1","name":"Bash","input":{"command":"ls"}}]},"parent_tool_use_id":null}"#,
    r#"{"type":"user","message":{"role":"user","content":[{"tool_use_id":"toolu_1","type":"tool_result","content":"hello.txt","is_error":false}]},"parent_tool_use_id":null}"#,
    r#"{"type":"stream_event","event":{"type":"message_start","message":{"id":"msg_2"}},"parent_tool_use_id":null}"#,
    r#"{"type":"stream_event","event":{"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}},"parent_tool_use_id":null}"#,
    r#"{"type":"assistant","message":{"id":"msg_2","content":[{"type":"thinking","thinking":""}]},"parent_tool_use_id":null}"#,
    r#"{"type":"stream_event","event":{"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}},"parent_tool_use_id":null}"#,
    r#"{"type":"stream_event","event":{"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"do"}},"parent_tool_use_id":null}"#,
    r#"{"type":"stream_event","event":{"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"ne"}},"parent_tool_use_id":null}"#,
    r#"{"type":"assistant","message":{"id":"msg_2","content":[{"type":"text","text":"done"}]},"parent_tool_use_id":null}"#,
    r#"{"type":"stream_event","event":{"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"input_tokens":4,"cache_creation_input_tokens":96,"cache_read_input_tokens":900,"output_tokens":5}},"parent_tool_use_id":null}"#,
    r#"{"type":"result","subtype":"success","is_error":false,"result":"done","total_cost_usd":0.0084,"terminal_reason":"completed","modelUsage":{"claude-haiku-5-5":{"inputTokens":1193,"outputTokens":216,"cacheReadInputTokens":34439,"cacheCreationInputTokens":39011,"cacheCreationEphemeral1hInputTokens":39011,"contextWindow":10000}}}"#,
];

fn parse_all(p: &mut ClaudeProtocol, lines: &[&str]) -> Vec<ChatEvent> {
    lines.iter().flat_map(|l| p.parse(l)).collect()
}

#[test]
fn keeps_the_images_a_tool_returns() {
    let mut p = ClaudeProtocol::new("s");
    let events = p.parse(
        r#"{"type":"user","message":{"role":"user","content":[{"tool_use_id":"t1","type":"tool_result","content":[{"type":"text","text":"a.png"},{"type":"image","source":{"type":"base64","media_type":"image/png","data":"iVBO"}}]}]},"parent_tool_use_id":null}"#,
    );
    assert_eq!(
        events,
        vec![ChatEvent::ToolResult {
            id: "t1".into(),
            output: "a.png".into(),
            images: vec![SentAttachment::image(
                "image",
                "data:image/png;base64,iVBO".into()
            )],
            is_error: false,
            parent: None,
        }]
    );
}

#[test]
fn shows_a_finished_background_job_by_its_summary() {
    let mut p = ClaudeProtocol::new("s");
    let notification = "<task-notification>\n<task-id>b1</task-id>\n<status>completed</status>\n<summary>Background command \"Run the tests\" completed (exit code 0)</summary>\n</task-notification>";
    let expected = [ChatEvent::Notice {
        text: "Background command \"Run the tests\" completed (exit code 0)".into(),
    }];
    let live = json!({ "type": "user", "message": { "role": "user", "content": notification } });
    assert_eq!(p.parse(&live.to_string()), expected);
    let replayed = json!({ "type": "user", "isReplay": true, "message": { "role": "user", "content": [{ "type": "text", "text": notification }] } });
    assert_eq!(p.parse(&replayed.to_string()), expected);
}

#[test]
fn reads_the_account_from_initialize() {
    let mut p = ClaudeProtocol::new("s");
    let start: Value = serde_json::from_str(&p.start()[0]).unwrap();
    let init = start["request_id"].clone();
    p.parse(
        &json!({
            "type": "control_response",
            "response": { "subtype": "success", "request_id": init, "response": { "account": {
                "email": "me@example.com",
                "organization": "Acme",
                "subscriptionType": "Claude Max",
                "apiProvider": "firstParty",
            }}},
        })
        .to_string(),
    );
    let account = p.take_state().unwrap().agent.unwrap().account.unwrap();
    assert_eq!(account.email.as_deref(), Some("me@example.com"));
    assert_eq!(account.plan.as_deref(), Some("Claude Max"));
    assert_eq!(account.organization.as_deref(), Some("Acme"));
}

#[test]
fn reads_a_turn_with_a_tool_call_and_streamed_text() {
    let mut p = ClaudeProtocol::new("s");
    let events = parse_all(&mut p, TURN);
    assert_eq!(
        events,
        [
            ChatEvent::Session {
                model: Some("claude-haiku-5-5".into()),
                permission_mode: Some("default".into()),
                effort: None,
            },
            ChatEvent::Status {
                status: "requesting".into(),
                tool: None,
            },
            ChatEvent::Status {
                status: "tool".into(),
                tool: Some("Bash".into()),
            },
            ChatEvent::ToolCall {
                id: "toolu_1".into(),
                name: "Bash".into(),
                input: json!({ "command": "ls" }),
                parent: None,
            },
            ChatEvent::ToolResult {
                id: "toolu_1".into(),
                output: "hello.txt".into(),
                images: Vec::new(),
                is_error: false,
                parent: None,
            },
            ChatEvent::Status {
                status: "thinking".into(),
                tool: None,
            },
            ChatEvent::Status {
                status: "writing".into(),
                tool: None,
            },
            ChatEvent::TextDelta {
                id: "msg_2:1".into(),
                text: "do".into(),
                parent: None,
            },
            ChatEvent::TextDelta {
                id: "msg_2:1".into(),
                text: "ne".into(),
                parent: None,
            },
            ChatEvent::Text {
                id: "msg_2:1".into(),
                text: "done".into(),
                parent: None,
            },
            ChatEvent::TurnEnded {
                ok: true,
                interrupted: false,
                error: None,
            },
        ]
    );
    let state = p.take_state().unwrap();
    let agent = state.agent.unwrap();
    assert_eq!(agent.model.as_deref(), Some("claude-haiku-5-5"));
    assert_eq!(agent.version.as_deref(), Some("2.1.319"));
    assert_eq!(agent.cost_usd, Some(0.0084));
    assert_eq!(
        (agent.context_used, agent.context_size),
        (Some(10.0), Some(10_000))
    );
    assert_eq!(
        state.usage.unwrap(),
        [ModelUsage {
            model: "claude-haiku-5-5".into(),
            input: 1193,
            output: 216,
            cache_write: 39011,
            cache_write_1h: 39011,
            cache_read: 34439,
        }]
    );
    assert_eq!(p.take_state(), None);
}

#[test]
fn reports_when_a_queued_message_is_read() {
    let mut p = ClaudeProtocol::new("s");
    p.message("u1", "Now run: echo second", &[]);
    let replay = |uuid: &str, text: &str| {
        json!({
            "type": "user",
            "message": { "role": "user", "content": [{ "type": "text", "text": text }] },
            "session_id": "s",
            "parent_tool_use_id": null,
            "uuid": uuid,
            "isReplay": true,
        })
        .to_string()
    };
    assert_eq!(
        p.parse(&replay("u1", "Now run: echo second")),
        [ChatEvent::UserRead { id: "u1".into() }]
    );
    assert_eq!(
        p.parse(&replay("phone-1", "run date in the shell")),
        [ChatEvent::User {
            id: None,
            text: "run date in the shell".into(),
            attachments: Vec::new(),
        }]
    );
}

#[test]
fn stops_a_background_task() {
    let mut p = ClaudeProtocol::new("s");
    let request: Value = serde_json::from_str(&p.stop_task("byn260eu5").unwrap()[0]).unwrap();
    assert_eq!(
        request["request"],
        json!({ "subtype": "stop_task", "task_id": "byn260eu5" })
    );
}

#[test]
fn moves_foreground_commands_to_the_background() {
    let mut p = ClaudeProtocol::new("s");
    let sent = p.message("u1", "run cms tests", &[]);
    assert_eq!(
        serde_json::from_str::<Value>(&sent[0]).unwrap()["uuid"],
        "u1"
    );
    let request: Value = serde_json::from_str(&p.background().unwrap()[0]).unwrap();
    assert_eq!(request["request"], json!({ "subtype": "background_tasks" }));
    let id = request["request_id"].as_str().unwrap();
    let events = p.parse(
        &json!({ "type": "control_response", "response": { "subtype": "error", "request_id": id, "error": "disabled" } })
            .to_string(),
    );
    assert_eq!(
        events,
        [ChatEvent::Notice {
            text: "Couldn't move the command to the background: disabled".into()
        }]
    );
}

#[test]
fn lists_background_tasks() {
    let mut p = ClaudeProtocol::new("s");
    let events = p.parse(
        r#"{"type":"system","subtype":"background_tasks_changed","tasks":[{"task_id":"b0hq7vzs2","run_id":"r","task_type":"local_bash","description":"Sleep for four seconds"}],"session_id":"s"}"#,
    );
    assert_eq!(
        events,
        [ChatEvent::BackgroundTasks {
            tasks: vec![BackgroundTask {
                id: "b0hq7vzs2".into(),
                kind: "local_bash".into(),
                description: "Sleep for four seconds".into(),
            }],
        }]
    );
    let events = p.parse(
        r#"{"type":"system","subtype":"background_tasks_changed","tasks":[],"session_id":"s"}"#,
    );
    assert_eq!(events, [ChatEvent::BackgroundTasks { tasks: vec![] }]);
}

#[test]
fn asks_permission_and_sends_the_answers() {
    let mut p = ClaudeProtocol::new("s");
    let events = p.parse(
        r#"{"type":"control_request","request_id":"r1","request":{"subtype":"can_use_tool","tool_name":"AskUserQuestion","input":{"questions":[{"question":"Red or blue?","header":"Color","options":[{"label":"Red","description":"Pick red"},{"label":"Blue"}],"multiSelect":false}]},"tool_use_id":"toolu_9"}}"#,
    );
    let [ChatEvent::Permission {
        questions, tool, ..
    }] = &events[..]
    else {
        panic!("{events:?}");
    };
    assert_eq!(tool, "AskUserQuestion");
    assert_eq!(questions[0].options[1].label, "Blue");
    assert_eq!(questions[0].options[1].description, None);

    let answers = BTreeMap::from([("Red or blue?".to_string(), "Blue".to_string())]);
    let reply: Value = serde_json::from_str(
        &p.answer("r1", &PermissionAnswer::Answers { answers })
            .unwrap()[0],
    )
    .unwrap();
    assert_eq!(reply["response"]["request_id"], "r1");
    assert_eq!(reply["response"]["response"]["behavior"], "allow");
    assert_eq!(
        reply["response"]["response"]["updatedInput"]["answers"]["Red or blue?"],
        "Blue"
    );
    assert_eq!(p.answer("r1", &PermissionAnswer::Allow), None);
}

#[test]
fn denies_and_reports_cancelled_requests() {
    let mut p = ClaudeProtocol::new("s");
    let request = |id: &str| {
        format!(
            r#"{{"type":"control_request","request_id":"{id}","request":{{"subtype":"can_use_tool","tool_name":"Write","input":{{"file_path":"/w/a.txt"}}}}}}"#
        )
    };
    p.parse(&request("r1"));
    let reply: Value = serde_json::from_str(
        &p.answer("r1", &PermissionAnswer::Deny { message: None })
            .unwrap()[0],
    )
    .unwrap();
    assert_eq!(reply["response"]["response"]["behavior"], "deny");

    p.parse(&request("r2"));
    assert_eq!(
        p.parse(r#"{"type":"control_cancel_request","request_id":"r2"}"#),
        [ChatEvent::PermissionResolved {
            request_id: "r2".into(),
            allowed: false,
            elsewhere: false,
        }]
    );

    p.set(&ChatSetting::RemoteControl(true));
    p.parse(&request("r3"));
    assert_eq!(
        p.parse(r#"{"type":"control_cancel_request","request_id":"r3"}"#),
        [ChatEvent::PermissionResolved {
            request_id: "r3".into(),
            allowed: false,
            elsewhere: true,
        }]
    );
}

#[test]
fn answers_unknown_control_requests_with_an_error() {
    let mut p = ClaudeProtocol::new("s");
    assert_eq!(
        p.parse(
            r#"{"type":"control_request","request_id":"h1","request":{"subtype":"hook_callback"}}"#
        ),
        []
    );
    let reply: Value = serde_json::from_str(&p.take_replies()[0]).unwrap();
    assert_eq!(reply["response"]["subtype"], "error");
    assert_eq!(reply["response"]["request_id"], "h1");
}

#[test]
fn reports_an_interrupted_turn() {
    let mut p = ClaudeProtocol::new("s");
    let events = parse_all(
        &mut p,
        &[
            r#"{"type":"user","message":{"role":"user","content":[{"type":"text","text":"[Request interrupted by user]"}]},"parent_tool_use_id":null}"#,
            r#"{"type":"result","subtype":"error_during_execution","is_error":true,"result":null,"terminal_reason":"aborted_streaming","errors":["[ede_diagnostic] result_type=user"]}"#,
        ],
    );
    assert_eq!(
        events,
        [
            ChatEvent::Notice {
                text: "Request interrupted by user".into(),
            },
            ChatEvent::TurnEnded {
                ok: false,
                interrupted: true,
                error: None,
            },
        ]
    );
}

#[test]
fn offers_models_and_switches_settings() {
    let mut p = ClaudeProtocol::new("s");
    let init: Value = serde_json::from_str(&p.start()[0]).unwrap();
    let events = p.parse(
        &json!({
            "type": "control_response",
            "response": {
                "subtype": "success",
                "request_id": init["request_id"],
                "response": {
                    "current_permission_mode": "default",
                    "commands": [
                        { "name": "compact", "description": "Clear the history but keep a summary", "argumentHint": "<instructions>" },
                        { "name": "review", "description": "", "argumentHint": "" }
                    ],
                    "models": [
                        { "value": "opus", "resolvedModel": "claude-opus-5-5", "displayName": "Opus 5.5",
                          "description": "For complex work", "supportedEffortLevels": ["low", "high"] },
                        { "value": "haiku", "resolvedModel": "claude-haiku-5-5", "displayName": "Haiku 5.5" },
                        { "value": "default", "resolvedModel": "claude-opus-5-5", "displayName": "Default (recommended)" }
                    ]
                }
            }
        })
        .to_string(),
    );
    let ChatEvent::Options {
        models,
        permission_modes,
    } = &events[0]
    else {
        panic!("{events:?}");
    };
    assert_eq!(models[0].label, "Opus 5.5");
    assert_eq!(models[0].effort_levels, ["low", "high"]);
    assert!(models[1].effort_levels.is_empty());
    assert!(permission_modes.contains(&"acceptEdits".to_string()));
    assert_eq!(
        events[1],
        ChatEvent::Commands {
            commands: vec![
                ChatCommand {
                    trigger: "/compact".into(),
                    description: Some("Clear the history but keep a summary".into()),
                    argument_hint: Some("<instructions>".into()),
                },
                ChatCommand {
                    trigger: "/review".into(),
                    description: None,
                    argument_hint: None,
                },
            ],
        }
    );
    // The status bar shows the default model by name before the first turn.
    let state = p.take_state().unwrap().agent.unwrap();
    assert_eq!(state.model.as_deref(), Some("Opus 5.5"));
    assert_eq!(state.permission_mode.as_deref(), Some("default"));

    let respond = |p: &mut ClaudeProtocol, line: &str, answer: Value| {
        let request: Value = serde_json::from_str(line).unwrap();
        p.parse(
            &json!({
                "type": "control_response",
                "response": { "subtype": "success", "request_id": request["request_id"], "response": answer }
            })
            .to_string(),
        )
    };
    let line = p
        .set(&ChatSetting::Model("sonnet".into()))
        .unwrap()
        .remove(0);
    assert!(line.contains("set_model"));
    let line2 = p.set(&ChatSetting::Effort("low".into())).unwrap().remove(0);
    assert!(line2.contains("\"effortLevel\":\"low\""));
    respond(&mut p, &line, json!({ "model": "claude-sonnet-5-5" }));
    assert_eq!(
        respond(&mut p, &line2, Value::Null),
        [ChatEvent::Session {
            model: Some("claude-sonnet-5-5".into()),
            permission_mode: Some("default".into()),
            effort: Some("low".into()),
        }]
    );

    let line = p
        .set(&ChatSetting::PermissionMode("bypassPermissions".into()))
        .unwrap()
        .remove(0);
    let request: Value = serde_json::from_str(&line).unwrap();
    let refused = p.parse(
        &json!({
            "type": "control_response",
            "response": { "subtype": "error", "request_id": request["request_id"], "error": "not allowed" }
        })
        .to_string(),
    );
    assert!(matches!(&refused[..], [ChatEvent::Notice { text }] if text.contains("not allowed")));
}

#[test]
fn reads_the_earlier_conversation_from_the_transcript() {
    let mut p = ClaudeProtocol::new("s");
    let transcript = [
        r#"{"type":"session-owner","sessionId":"s"}"#,
        r#"{"type":"user","message":{"role":"user","content":[{"type":"image","source":{"type":"base64","media_type":"image/png","data":"iVBO"}},{"type":"text","text":"<attached-file name=\"notes.md\">\nx\n</attached-file>"},{"type":"text","text":"Fix it"}]},"isSidechain":false}"#,
        r#"{"type":"user","message":{"role":"user","content":"<system-reminder>hidden</system-reminder>"},"isMeta":true}"#,
        r#"{"type":"assistant","message":{"id":"m1","content":[{"type":"thinking","thinking":""}]}}"#,
        r#"{"type":"assistant","message":{"id":"m1","content":[{"type":"tool_use","id":"t1","name":"Read","input":{"file_path":"/w/a"}}]}}"#,
        r#"{"type":"assistant","message":{"id":"x","content":[{"type":"text","text":"subagent"}]},"isSidechain":true}"#,
        r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"a"}]}}"#,
        r#"{"type":"assistant","message":{"id":"m2","content":[{"type":"text","text":"Done"}]}}"#,
        r#"{"type":"user","message":{"role":"user","content":[{"type":"text","text":"[Request interrupted by user]"}]}}"#,
        "not json",
    ]
    .join("\n");
    let events = p.history(&transcript);
    assert_eq!(
        events,
        [
            ChatEvent::User {
                id: None,
                text: "Fix it".into(),
                attachments: vec![
                    SentAttachment::image("image", "data:image/png;base64,iVBO".into()),
                    SentAttachment::named("notes.md"),
                ],
            },
            ChatEvent::ToolCall {
                id: "t1".into(),
                name: "Read".into(),
                input: json!({ "file_path": "/w/a" }),
                parent: None,
            },
            ChatEvent::ToolResult {
                id: "t1".into(),
                output: "a".into(),
                images: Vec::new(),
                is_error: false,
                parent: None,
            },
            ChatEvent::Text {
                id: "m2:history1".into(),
                text: "Done".into(),
                parent: None,
            },
            ChatEvent::Notice {
                text: "Request interrupted by user".into(),
            },
            ChatEvent::Notice {
                text: "Continued from an earlier session".into(),
            },
        ]
    );
    assert!(p.history("").is_empty());
}

#[test]
fn reads_prompt_suggestions() {
    let mut p = ClaudeProtocol::new("s");
    let events = parse_all(
        &mut p,
        &[
            r#"{"type":"prompt_suggestion","suggestion":"Run the tests","uuid":"u1","session_id":"s"}"#,
            r#"{"type":"prompt_suggestion","suggestion":"  ","uuid":"u2","session_id":"s"}"#,
        ],
    );
    assert_eq!(
        events,
        vec![ChatEvent::Suggestion {
            text: "Run the tests".into()
        }]
    );
}

#[test]
fn writes_messages_and_interrupts() {
    let mut p = ClaudeProtocol::new("s");
    let start: Value = serde_json::from_str(&p.start()[0]).unwrap();
    assert_eq!(start["request"]["subtype"], "initialize");
    assert_eq!(start["request"]["promptSuggestions"], true);
    let message: Value = serde_json::from_str(&p.message("m1", "hi", &[])[0]).unwrap();
    assert_eq!(message["type"], "user");
    assert_eq!(message["message"]["content"][0]["text"], "hi");
    let attachments = [
        Attachment::Image {
            name: "shot.png".into(),
            media_type: "image/png".into(),
            data: "AAAA".into(),
        },
        Attachment::Text {
            name: "notes.md".into(),
            text: "# Notes".into(),
        },
    ];
    let message: Value = serde_json::from_str(&p.message("m1", "look", &attachments)[0]).unwrap();
    let content = &message["message"]["content"];
    assert_eq!(content[0]["source"]["media_type"], "image/png");
    assert_eq!(
        content[1]["text"],
        "<attached-file name=\"notes.md\">\n# Notes\n</attached-file>"
    );
    assert_eq!(content[2]["text"], "look");
    assert_eq!(message["session_id"], "s");
    let interrupt: Value = serde_json::from_str(&p.interrupt()[0]).unwrap();
    assert_eq!(interrupt["request"]["subtype"], "interrupt");
    assert_ne!(interrupt["request_id"], start["request_id"]);
}

#[test]
fn turns_remote_control_on_and_reports_its_link() {
    let mut p = ClaudeProtocol::new("s").with_remote_control(true);
    let start = p.start();
    let enable: Value = serde_json::from_str(&start[1]).unwrap();
    assert_eq!(enable["request"]["subtype"], "remote_control");
    assert_eq!(enable["request"]["enabled"], true);

    let bridge = |state: &str| {
        json!({ "type": "system", "subtype": "bridge_state", "state": state, "session_id": "s" })
            .to_string()
    };
    let remote = |p: &mut ClaudeProtocol| p.take_state().and_then(|s| s.agent?.remote_control);
    let expect = |state: &str, url: Option<&str>| {
        Some(RemoteControl {
            state: state.into(),
            url: url.map(Into::into),
            ..Default::default()
        })
    };
    let url = "https://claude.ai/code/session_1";
    assert!(p.parse(&bridge("ready")).is_empty());
    assert_eq!(remote(&mut p), expect("ready", None));
    let answer = json!({
        "type": "control_response",
        "response": {
            "subtype": "success",
            "request_id": enable["request_id"],
            "response": { "session_url": url, "bridge_session_id": "cse_1" }
        }
    });
    assert!(p.parse(&answer.to_string()).is_empty());
    assert_eq!(remote(&mut p), expect("ready", Some(url)));
    p.parse(&bridge("reconnecting"));
    assert_eq!(remote(&mut p), expect("reconnecting", Some(url)));

    let disable: Value =
        serde_json::from_str(&p.set(&ChatSetting::RemoteControl(false)).unwrap()[0]).unwrap();
    assert_eq!(disable["request"]["enabled"], false);
    let answer = json!({
        "type": "control_response",
        "response": { "subtype": "success", "request_id": disable["request_id"] }
    });
    p.parse(&answer.to_string());
    assert_eq!(remote(&mut p), expect("off", None));
    p.parse(&bridge("disconnected"));
    assert!(p.take_state().is_none());
}

#[test]
fn says_why_remote_control_did_not_start() {
    let mut p = ClaudeProtocol::new("s");
    let line = p.set(&ChatSetting::RemoteControl(true)).unwrap().remove(0);
    let state = |p: &mut ClaudeProtocol| {
        p.take_state()
            .and_then(|s| s.agent?.remote_control)
            .map(|r| r.state)
    };
    assert_eq!(state(&mut p).as_deref(), Some("connecting"));
    let request: Value = serde_json::from_str(&line).unwrap();
    let refused = json!({
        "type": "control_response",
        "response": {
            "subtype": "error",
            "request_id": request["request_id"],
            "error": "Remote Control is disabled by your organization"
        }
    });
    assert_eq!(
        p.parse(&refused.to_string()),
        [ChatEvent::Notice {
            text:
                "Couldn't turn on Remote Control: Remote Control is disabled by your organization"
                    .into()
        }]
    );
    assert_eq!(state(&mut p).as_deref(), Some("off"));
}

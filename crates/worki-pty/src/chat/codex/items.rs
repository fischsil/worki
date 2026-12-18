use super::*;

/// JSON-RPC ids may be numbers or strings; worki keys requests by their text.
pub(super) fn rpc_key(id: &Value) -> String {
    match id {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// The command as the agent wrote it, without the shell Codex wraps it in.
pub(super) fn command_text(item: &Value) -> String {
    let actions = item["commandActions"].as_array();
    match actions.map(Vec::as_slice) {
        Some([only]) => only["command"].as_str().map(str::to_owned),
        _ => None,
    }
    .or_else(|| item["command"].as_str().map(str::to_owned))
    .unwrap_or_default()
}

/// What an item adds to the conversation; `done` once Codex completed it.
pub(super) fn item_events(item: &Value, done: bool) -> Vec<ChatEvent> {
    let id = item["id"].as_str().unwrap_or_default().to_owned();
    let call = |name: &str, input: Value| ChatEvent::ToolCall {
        id: id.clone(),
        name: name.to_owned(),
        input,
        parent: None,
    };
    let result = |output: String, is_error: bool| ChatEvent::ToolResult {
        id: id.clone(),
        output,
        images: Vec::new(),
        is_error,
        parent: None,
    };
    let failed = matches!(item["status"].as_str(), Some("failed" | "declined"));
    match item["type"].as_str() {
        Some("agentMessage") if done => vec![ChatEvent::Text {
            id: id.clone(),
            text: item["text"].as_str().unwrap_or_default().to_owned(),
            parent: None,
        }],
        Some("commandExecution") => {
            let mut events = vec![call("Bash", json!({ "command": command_text(item) }))];
            if done {
                let exit = item["exitCode"].as_i64();
                let mut output = item["aggregatedOutput"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                if item["status"] == "declined" {
                    output = "Declined".into();
                }
                events.push(result(output, failed || exit.is_some_and(|c| c != 0)));
            }
            events
        }
        Some("fileChange") => {
            let changes = item["changes"].as_array().cloned().unwrap_or_default();
            let mut events = vec![call(
                "Edit",
                json!({
                    "file_path": changes.first().map(|c| c["path"].clone()),
                    "diff": changes
                        .iter()
                        .filter_map(|c| c["diff"].as_str())
                        .collect::<Vec<_>>()
                        .join("\n"),
                }),
            )];
            if done {
                let output = if failed {
                    "The change wasn't applied"
                } else {
                    ""
                };
                events.push(result(output.into(), failed));
            }
            events
        }
        Some("mcpToolCall") => {
            let name = format!(
                "{}.{}",
                item["server"].as_str().unwrap_or_default(),
                item["tool"].as_str().unwrap_or_default()
            );
            let mut events = vec![call(&name, item["arguments"].clone())];
            if done {
                let output = match item["error"]["message"].as_str() {
                    Some(error) => error.to_owned(),
                    None => texts(&item["result"]["content"]),
                };
                events.push(result(output, failed || !item["error"].is_null()));
            }
            events
        }
        Some("dynamicToolCall") => {
            let mut events = vec![call(
                item["tool"].as_str().unwrap_or_default(),
                item["arguments"].clone(),
            )];
            if done {
                let output = texts(&item["contentItems"]);
                events.push(result(output, failed || item["success"] == false));
            }
            events
        }
        Some("webSearch") => {
            let mut events = vec![call("WebSearch", json!({ "query": item["query"] }))];
            if done {
                events.push(result(String::new(), false));
            }
            events
        }
        _ => Vec::new(),
    }
}

/// The `text` of every block in `blocks` that has one, one per line.
pub(super) fn texts(blocks: &Value) -> String {
    blocks
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|b| b["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The conversation of a resumed thread, from the turns Codex returns with it.
pub(super) fn past_turns(turns: &Value) -> Vec<ChatEvent> {
    let mut events = Vec::new();
    for item in turns
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|t| t["items"].as_array().cloned().unwrap_or_default())
    {
        if item["type"] == "userMessage" {
            events.push(user_message(&item));
        } else {
            events.extend(item_events(&item, true));
        }
    }
    events
}

pub(super) fn user_message(item: &Value) -> ChatEvent {
    let content = item["content"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let text = content
        .iter()
        .filter(|c| c["type"] == "text")
        .filter_map(|c| c["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let attachments = content
        .iter()
        .filter(|c| c["type"] != "text")
        .map(|c| {
            let name = c["type"].as_str().unwrap_or("attachment");
            match c["url"].as_str() {
                Some(url) => SentAttachment::image(name, url.to_owned()),
                None => SentAttachment::named(name),
            }
        })
        .collect();
    ChatEvent::User {
        id: None,
        text,
        attachments,
    }
}

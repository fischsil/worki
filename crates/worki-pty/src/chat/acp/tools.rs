use super::*;

/// What to tell the user when the agent can't open a session, which is mostly a missing sign-in.
pub(super) fn session_error(name: &str, hint: &str, error: &str) -> String {
    let lower = error.to_lowercase();
    if lower.contains("api key") || lower.contains("auth") || lower.contains("credential") {
        format!(
            "{name} isn't signed in ({}). {hint} Then start the chat again.",
            error.trim_end_matches('.'),
        )
    } else {
        format!("{name} couldn't start the conversation: {error}")
    }
}

/// The worki tool an ACP tool call is shown as, by its ACP kind, and its input.
pub(super) fn tool(call: &Value) -> (String, Value) {
    let title = call["title"].as_str().unwrap_or_default();
    let path = call["locations"][0]["path"].as_str();
    let diff = call["content"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|c| c["type"] == "diff");
    match (call["kind"].as_str(), diff) {
        (_, Some(diff)) => (
            "Edit".into(),
            json!({
                "file_path": diff["path"],
                "old_string": diff["oldText"].as_str().unwrap_or_default(),
                "new_string": diff["newText"].as_str().unwrap_or_default(),
            }),
        ),
        (Some("execute"), None) => ("Bash".into(), json!({ "command": title })),
        (Some("read"), None) => ("Read".into(), json!({ "file_path": path.unwrap_or(title) })),
        (Some("edit" | "delete" | "move"), None) => {
            ("Edit".into(), json!({ "file_path": path.unwrap_or(title) }))
        }
        (Some("search"), None) => ("Grep".into(), json!({ "pattern": title })),
        (Some("fetch"), None) => ("WebFetch".into(), json!({ "url": title })),
        (_, None)
            if call["name"].as_str().is_some_and(|n| n.starts_with("mcp_"))
                && call["rawInput"].is_object() =>
        {
            (
                call["name"].as_str().unwrap_or_default().to_owned(),
                call["rawInput"].clone(),
            )
        }
        (kind, None) => {
            let name = match kind {
                Some("think") => "Agent",
                _ => "Tool",
            };
            (name.into(), json!({ "description": title }))
        }
    }
}

/// The result of a tool call that finished, from its last update.
pub(super) fn tool_result(id: &str, update: &Value) -> Option<ChatEvent> {
    let status = update["status"].as_str()?;
    if status != "completed" && status != "failed" {
        return None;
    }
    let output = update["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c["content"]["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n");
    Some(ChatEvent::ToolResult {
        id: id.to_owned(),
        output,
        images: Vec::new(),
        is_error: status == "failed",
        parent: None,
    })
}

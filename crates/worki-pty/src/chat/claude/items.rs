use super::*;

/// A `user` line of the transcript: what the user wrote (with what worki attached to it), tool
/// results, or a notice such as an interruption.
pub(super) fn past_user_message(content: &Value) -> Vec<ChatEvent> {
    let blocks = match content {
        Value::String(text) => vec![json!({ "type": "text", "text": text })],
        Value::Array(blocks) => blocks.clone(),
        _ => return Vec::new(),
    };
    let mut events = Vec::new();
    let mut text = Vec::new();
    let mut attachments = Vec::new();
    for block in &blocks {
        match block["type"].as_str() {
            Some("tool_result") => events.push(tool_result(block, None)),
            Some("image") => attachments.push(image(block)),
            Some("text") => {
                let t = block["text"].as_str().unwrap_or_default();
                if let Some(name) = t
                    .strip_prefix("<attached-file name=\"")
                    .and_then(|rest| rest.split_once('"'))
                {
                    attachments.push(SentAttachment::named(name.0));
                } else if t.starts_with("[Request interrupted")
                    || t.trim_start().starts_with("<task-notification>")
                {
                    events.extend(notice(t, &None));
                } else if !t.starts_with("<system-reminder>")
                    && !t.starts_with("<command-")
                    && !t.starts_with("<local-command")
                {
                    text.push(t.to_owned());
                }
            }
            _ => {}
        }
    }
    if !text.is_empty() || !attachments.is_empty() {
        events.insert(
            0,
            ChatEvent::User {
                id: None,
                text: text.join("\n\n"),
                attachments,
            },
        );
    }
    events
}

/// Text the agent's side adds to the conversation, such as "[Request interrupted by user]" or
/// a finished background job's `<task-notification>`. Subagents' prompts aren't shown.
pub(super) fn notice(text: &str, parent: &Option<String>) -> Vec<ChatEvent> {
    let text = text.trim();
    if parent.is_some() || text.is_empty() {
        return Vec::new();
    }
    if text.starts_with("<task-notification>") {
        return element(text, "summary")
            .map(|summary| ChatEvent::Notice {
                text: summary.trim().into(),
            })
            .into_iter()
            .collect();
    }
    let text = text
        .strip_prefix('[')
        .and_then(|t| t.strip_suffix(']'))
        .unwrap_or(text);
    vec![ChatEvent::Notice { text: text.into() }]
}

/// The text of the first `<name>` element in `text`.
pub(super) fn element<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let (_, rest) = text.split_once(&format!("<{name}>"))?;
    Some(rest.split_once(&format!("</{name}>"))?.0)
}

/// A `tool_result` block, whose content is a string or blocks of text and images.
pub(super) fn tool_result(block: &Value, parent: Option<String>) -> ChatEvent {
    let content = &block["content"];
    let blocks = content.as_array().map(Vec::as_slice).unwrap_or_default();
    let output = match content.as_str() {
        Some(s) => s.to_owned(),
        None => blocks
            .iter()
            .filter_map(|b| b["text"].as_str().filter(|_| b["type"] == "text"))
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n"),
    };
    ChatEvent::ToolResult {
        id: block["tool_use_id"].as_str().unwrap_or_default().to_owned(),
        output,
        images: blocks
            .iter()
            .filter(|b| b["type"] == "image")
            .map(image)
            .collect(),
        is_error: block["is_error"].as_bool().unwrap_or(false),
        parent,
    }
}

pub(super) fn image(block: &Value) -> SentAttachment {
    let source = &block["source"];
    match (source["media_type"].as_str(), source["data"].as_str()) {
        (Some(media_type), Some(data)) => {
            SentAttachment::image("image", data_url(media_type, data))
        }
        _ => SentAttachment::named("image"),
    }
}

//! The Agent Client Protocol as Antigravity CLI (`agy acp`) and Grok (`grok agent stdio`) speak
//! it: JSON-RPC 2.0, one message per line both ways. worki opens or loads a session, sends each message as a prompt and answers
//! the agent's permission requests.

use std::collections::{HashMap, VecDeque};

use serde_json::{json, Value};

use super::{
    non_empty, Attachment, ChatCommand, ChatEvent, ChatProtocol, ChatSetting, ModelChoice,
    PermissionAnswer, StateUpdate,
};
use crate::{AgentState, ModelUsage};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Asked {
    Initialize,
    Session,
    Prompt,
    Mode,
    Model,
}

/// The agents worki talks ACP with.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AcpAgent {
    Antigravity,
    Grok,
}

impl AcpAgent {
    /// What the chat calls the agent.
    pub fn name(self) -> &'static str {
        match self {
            Self::Antigravity => "Antigravity",
            Self::Grok => "Grok",
        }
    }

    pub fn sign_in_hint(self, in_container: bool) -> &'static str {
        match (self, in_container) {
            (Self::Antigravity, true) => {
                "Sign an Antigravity account in under Settings › Accounts, or add a GEMINI_API_KEY secret."
            }
            (Self::Antigravity, false) => "Run `agy` once in a terminal and sign in with Google.",
            (Self::Grok, true) => {
                "Sign a Grok account in under Settings › Accounts, or add an XAI_API_KEY secret."
            }
            (Self::Grok, false) => "Run `grok login` once in a terminal.",
        }
    }

    /// Whether it takes instructions for its system prompt with a new session; agy reads them
    /// from files.
    fn takes_rules(self) -> bool {
        self == Self::Grok
    }
}

pub struct AcpProtocol {
    agent: AcpAgent,
    /// Instructions added to the agent's system prompt in each session it opens.
    rules: Option<String>,
    /// The ACP sign-in method to choose before opening a session, such as `gemini-api-key`.
    auth: Option<String>,
    in_container: bool,
    /// MCP servers the agent gets in each session it opens or loads.
    mcp_servers: Vec<Value>,
    cwd: String,
    /// The agent's id for the conversation: recorded once known, loaded when the chat continues.
    session: Option<String>,
    loading: bool,
    next_request: u64,
    asked: HashMap<u64, Asked>,
    /// Requested settings, by request id, confirmed once the agent accepts them.
    asked_settings: HashMap<u64, String>,
    /// A prompt runs until its response; a new one would cancel it, so later messages wait.
    prompting: bool,
    waiting: VecDeque<(String, Vec<Value>)>,
    /// Settings asked for before the session existed, sent as soon as it does.
    queued_settings: Vec<ChatSetting>,
    /// The text block the agent is writing, which a tool call or thought ends.
    text: Option<(String, String)>,
    next_text: u64,
    /// The agent's open permission requests, by the id worki shows, with their JSON-RPC id and
    /// options.
    open: HashMap<String, (Value, Vec<Value>)>,
    tool_names: HashMap<String, String>,
    model: Option<String>,
    mode: Option<String>,
    modes: Vec<String>,
    model_names: HashMap<String, String>,
    replies: Vec<String>,
    events: Vec<ChatEvent>,
    /// The message of the prompt just sent, reported read with what the agent says next.
    sent: Option<String>,
    state: AgentState,
    usage: Option<Vec<ModelUsage>>,
    changed: bool,
}

impl AcpProtocol {
    /// `cwd` is the worktree as the agent sees it.
    pub fn new(agent: AcpAgent, cwd: impl Into<String>) -> Self {
        Self {
            agent,
            rules: None,
            auth: None,
            in_container: false,
            mcp_servers: Vec::new(),
            cwd: cwd.into(),
            session: None,
            loading: false,
            next_request: 0,
            asked: HashMap::new(),
            asked_settings: HashMap::new(),
            prompting: false,
            waiting: VecDeque::new(),
            queued_settings: Vec::new(),
            text: None,
            next_text: 0,
            open: HashMap::new(),
            tool_names: HashMap::new(),
            model: None,
            mode: None,
            modes: Vec::new(),
            model_names: HashMap::new(),
            replies: Vec::new(),
            events: Vec::new(),
            sent: None,
            state: AgentState::default(),
            usage: None,
            changed: false,
        }
    }

    /// Signs in with the ACP method `method` before the session opens.
    pub fn with_auth(mut self, method: impl Into<String>) -> Self {
        self.auth = Some(method.into());
        self
    }

    /// Sends `rules` to add to the system prompt with each new session, to agents that take them
    /// (Grok's `_meta.rules`).
    pub fn with_rules(mut self, rules: impl Into<String>) -> Self {
        self.rules = Some(rules.into());
        self
    }

    pub fn with_mcp_server(mut self, server: Value) -> Self {
        self.mcp_servers.push(server);
        self
    }

    /// The agent runs in a container or sandbox, where it signs in differently than on the Mac.
    pub fn in_container(mut self) -> Self {
        self.in_container = true;
        self
    }

    fn request(&mut self, kind: Asked, method: &str, params: Value) -> String {
        self.next_request += 1;
        self.asked.insert(self.next_request, kind);
        json!({ "jsonrpc": "2.0", "id": self.next_request, "method": method, "params": params })
            .to_string()
    }

    fn new_session(&mut self) -> String {
        let mut params = json!({ "cwd": self.cwd, "mcpServers": self.mcp_servers });
        if let Some(rules) = self.rules.as_ref().filter(|_| self.agent.takes_rules()) {
            params["_meta"] = json!({ "rules": rules });
        }
        self.request(Asked::Session, "session/new", params)
    }

    fn session_event(&self) -> ChatEvent {
        ChatEvent::Session {
            model: self.model.clone(),
            permission_mode: self.mode.clone(),
            effort: None,
        }
    }

    fn update_state(&mut self) {
        self.state.model = self
            .model
            .as_ref()
            .map(|m| self.model_names.get(m).cloned().unwrap_or(m.clone()));
        self.state.permission_mode = self.mode.clone();
        self.changed = true;
    }

    fn prompt(&mut self, id: String, prompt: Vec<Value>) -> Vec<String> {
        let Some(session) = self.session.clone() else {
            self.waiting.push_back((id, prompt));
            return Vec::new();
        };
        self.prompting = true;
        self.sent = Some(id);
        vec![self.request(
            Asked::Prompt,
            "session/prompt",
            json!({ "sessionId": session, "prompt": prompt }),
        )]
    }

    fn next_waiting(&mut self) {
        if self.prompting {
            return;
        }
        if let Some((id, prompt)) = self.waiting.pop_front() {
            let lines = self.prompt(id, prompt);
            self.replies.extend(lines);
        }
    }

    /// Withdraws the agent's open permission requests, which a prompt that ended can't use anymore.
    fn withdraw_requests(&mut self) -> Vec<ChatEvent> {
        std::mem::take(&mut self.open)
            .into_keys()
            .map(|request_id| ChatEvent::PermissionResolved {
                request_id,
                allowed: false,
                elsewhere: false,
            })
            .collect()
    }

    /// Ends the text block being written, so the next text starts a new one.
    fn end_text(&mut self) -> Vec<ChatEvent> {
        match self.text.take() {
            Some((id, text)) => vec![ChatEvent::Text {
                id,
                text,
                parent: None,
            }],
            None => Vec::new(),
        }
    }

    fn response(&mut self, id: u64, msg: &Value) -> Vec<ChatEvent> {
        let Some(kind) = self.asked.remove(&id) else {
            return Vec::new();
        };
        let setting = self.asked_settings.remove(&id);
        let result = &msg["result"];
        if let Some(error) = msg["error"]["message"].as_str() {
            return match kind {
                Asked::Session if std::mem::take(&mut self.loading) => {
                    self.session = None;
                    let start = self.new_session();
                    self.replies.push(start);
                    vec![ChatEvent::Notice {
                        text: format!("Couldn't continue the earlier conversation: {error}"),
                    }]
                }
                Asked::Session => vec![ChatEvent::Notice {
                    text: session_error(
                        self.agent.name(),
                        self.agent.sign_in_hint(self.in_container),
                        error,
                    ),
                }],
                Asked::Prompt => {
                    self.prompting = false;
                    let mut events = self.end_text();
                    events.extend(self.withdraw_requests());
                    events.push(ChatEvent::TurnEnded {
                        ok: false,
                        interrupted: false,
                        error: Some(error.to_owned()),
                    });
                    self.next_waiting();
                    events
                }
                Asked::Mode | Asked::Model => vec![ChatEvent::Notice {
                    text: format!("{} didn't change the setting: {error}", self.agent.name()),
                }],
                Asked::Initialize => Vec::new(),
            };
        }
        match kind {
            Asked::Initialize => {
                self.state.version = non_empty(&result["agentInfo"]["version"]);
                self.changed = true;
                Vec::new()
            }
            Asked::Session => self.session_ready(result),
            Asked::Prompt => {
                self.prompting = false;
                self.prompt_usage(&result["usage"]);
                let stop = result["stopReason"].as_str().unwrap_or("end_turn");
                let mut events = self.end_text();
                events.extend(self.withdraw_requests());
                events.push(ChatEvent::TurnEnded {
                    ok: stop != "cancelled" && stop != "refusal",
                    interrupted: stop == "cancelled",
                    error: (stop == "refusal")
                        .then(|| format!("{} refused to continue", self.agent.name())),
                });
                self.next_waiting();
                events
            }
            Asked::Mode => {
                self.mode = setting.or(self.mode.take());
                self.update_state();
                vec![self.session_event()]
            }
            Asked::Model => {
                self.model = setting.or(self.model.take());
                self.update_state();
                vec![self.session_event()]
            }
        }
    }

    fn session_ready(&mut self, result: &Value) -> Vec<ChatEvent> {
        if let Some(id) = result["sessionId"].as_str() {
            self.session = Some(id.to_owned());
            self.changed = true;
        }
        self.mode = result["modes"]["currentModeId"].as_str().map(str::to_owned);
        self.modes = result["modes"]["availableModes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|m| m["id"].as_str().map(str::to_owned))
            .collect();
        self.model = result["models"]["currentModelId"]
            .as_str()
            .map(str::to_owned);
        let models: Vec<ModelChoice> = result["models"]["availableModels"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|m| {
                let value = m["modelId"].as_str()?.to_owned();
                Some(ModelChoice {
                    label: non_empty(&m["name"]).unwrap_or(value.clone()),
                    model: Some(value.clone()),
                    value,
                    description: non_empty(&m["description"]),
                    effort_levels: Vec::new(),
                })
            })
            .collect();
        for m in &models {
            self.model_names.insert(m.value.clone(), m.label.clone());
        }
        self.update_state();
        let mut events = Vec::new();
        if std::mem::take(&mut self.loading) {
            events.extend(self.end_text());
            events.push(ChatEvent::Notice {
                text: "Continued from an earlier session".into(),
            });
            events.push(ChatEvent::TurnEnded {
                ok: true,
                interrupted: false,
                error: None,
            });
        }
        events.push(ChatEvent::Options {
            models,
            permission_modes: self.modes.clone(),
        });
        events.push(self.session_event());
        for setting in std::mem::take(&mut self.queued_settings) {
            let lines = self.set(&setting).unwrap_or_default();
            self.replies.extend(lines);
        }
        self.next_waiting();
        events
    }

    fn prompt_usage(&mut self, usage: &Value) {
        let (Some(model), Some(input)) = (self.model.clone(), usage["inputTokens"].as_u64()) else {
            return;
        };
        let cached = usage["cachedReadTokens"].as_u64().unwrap_or(0);
        self.usage = Some(vec![ModelUsage {
            model,
            input: input.saturating_sub(cached),
            output: usage["outputTokens"].as_u64().unwrap_or(0),
            cache_write: 0,
            cache_write_1h: 0,
            cache_read: cached,
        }]);
        self.changed = true;
    }

    fn update(&mut self, update: &Value) -> Vec<ChatEvent> {
        let text = || update["content"]["text"].as_str().unwrap_or_default();
        match update["sessionUpdate"].as_str() {
            Some("agent_message_chunk") => {
                let delta = text().to_owned();
                let id = match &mut self.text {
                    Some((id, text)) => {
                        text.push_str(&delta);
                        id.clone()
                    }
                    None => {
                        self.next_text += 1;
                        let id = format!("text-{}", self.next_text);
                        self.text = Some((id.clone(), delta.clone()));
                        id
                    }
                };
                if self.loading {
                    return Vec::new();
                }
                vec![ChatEvent::TextDelta {
                    id,
                    text: delta,
                    parent: None,
                }]
            }
            Some("agent_thought_chunk") if !self.loading => {
                let mut events = self.end_text();
                events.push(ChatEvent::Status {
                    status: "thinking".into(),
                    tool: None,
                });
                events
            }
            Some("user_message_chunk") => {
                let mut events = self.end_text();
                events.push(ChatEvent::User {
                    id: None,
                    text: text().to_owned(),
                    attachments: Vec::new(),
                });
                events
            }
            Some("tool_call") => {
                let mut events = self.end_text();
                let id = update["toolCallId"].as_str().unwrap_or_default().to_owned();
                let (name, input) = tool(update);
                self.tool_names.insert(id.clone(), name.clone());
                events.push(ChatEvent::ToolCall {
                    id: id.clone(),
                    name,
                    input,
                    parent: None,
                });
                if let Some(result) = tool_result(&id, update) {
                    events.push(result);
                }
                events
            }
            Some("tool_call_update") => {
                let id = update["toolCallId"].as_str().unwrap_or_default();
                tool_result(id, update).into_iter().collect()
            }
            Some("available_commands_update") => {
                let commands = update["availableCommands"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|c| {
                        Some(ChatCommand {
                            trigger: format!("/{}", c["name"].as_str()?),
                            description: non_empty(&c["description"]),
                            argument_hint: non_empty(&c["input"]["hint"]),
                        })
                    })
                    .collect();
                vec![ChatEvent::Commands { commands }]
            }
            Some("current_mode_update") => {
                self.mode = update["currentModeId"].as_str().map(str::to_owned);
                self.update_state();
                vec![self.session_event()]
            }
            Some("usage_update") => {
                if let (Some(used), Some(size)) = (
                    update["used"].as_u64(),
                    update["size"].as_u64().filter(|s| *s > 0),
                ) {
                    self.state.context_size = Some(size);
                    self.state.context_used =
                        Some((used as f64 / size as f64 * 1000.0).round() / 10.0);
                    self.changed = true;
                }
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    fn parse_message(&mut self, msg: &Value) -> Vec<ChatEvent> {
        match (msg["method"].as_str(), msg.get("id")) {
            (Some("session/request_permission"), Some(_)) => self.permission_request(msg),
            (Some(_), Some(id)) => {
                self.replies.push(
                    json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": { "code": -32601, "message": "worki doesn't handle this request" },
                    })
                    .to_string(),
                );
                Vec::new()
            }
            (Some("session/update"), None) => self.update(&msg["params"]["update"]),
            (Some(_), None) => Vec::new(),
            (None, Some(id)) => match id.as_u64() {
                Some(id) => self.response(id, msg),
                None => Vec::new(),
            },
            (None, None) => Vec::new(),
        }
    }

    fn permission_request(&mut self, msg: &Value) -> Vec<ChatEvent> {
        let rpc_id = msg["id"].clone();
        let request_id = match &rpc_id {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        let params = &msg["params"];
        let (tool, input) = tool(&params["toolCall"]);
        let options = params["options"].as_array().cloned().unwrap_or_default();
        self.open.insert(request_id.clone(), (rpc_id, options));
        let mut events = self.end_text();
        events.push(ChatEvent::Permission {
            request_id,
            tool,
            input,
            questions: Vec::new(),
        });
        events
    }
}

impl ChatProtocol for AcpProtocol {
    fn start(&mut self) -> Vec<String> {
        let initialize = self.request(
            Asked::Initialize,
            "initialize",
            json!({
                "protocolVersion": 1,
                "clientCapabilities": { "fs": { "readTextFile": false, "writeTextFile": false }, "terminal": false },
                "clientInfo": { "name": "worki", "title": "worki", "version": env!("CARGO_PKG_VERSION") },
            }),
        );
        let auth = self.auth.clone().map(|method| {
            self.request(
                Asked::Initialize,
                "authenticate",
                json!({ "methodId": method }),
            )
        });
        let session = match self.session.clone() {
            Some(session) => {
                self.loading = true;
                let params = json!({ "sessionId": session, "cwd": self.cwd, "mcpServers": self.mcp_servers });
                self.request(Asked::Session, "session/load", params)
            }
            None => self.new_session(),
        };
        [Some(initialize), auth, Some(session)]
            .into_iter()
            .flatten()
            .collect()
    }

    fn message(&mut self, id: &str, text: &str, attachments: &[Attachment]) -> Vec<String> {
        let mut prompt: Vec<Value> = attachments
            .iter()
            .map(|a| match a {
                Attachment::Image {
                    media_type, data, ..
                } => json!({ "type": "image", "mimeType": media_type, "data": data }),
                Attachment::Text { name, text } => json!({
                    "type": "text",
                    "text": super::attached_file(name, text),
                }),
            })
            .collect();
        if !text.trim().is_empty() {
            prompt.push(json!({ "type": "text", "text": text }));
        }
        if self.prompting || self.session.is_none() {
            self.waiting.push_back((id.to_owned(), prompt));
            return Vec::new();
        }
        self.prompt(id.to_owned(), prompt)
    }

    fn answer(&mut self, request_id: &str, answer: &PermissionAnswer) -> Option<Vec<String>> {
        let (rpc_id, options) = self.open.remove(request_id)?;
        let kinds: &[&str] = match answer {
            PermissionAnswer::Deny { .. } => &["reject_once", "reject_always"],
            _ => &["allow_once", "allow_always"],
        };
        let option = kinds.iter().find_map(|kind| {
            options
                .iter()
                .find(|o| o["kind"] == *kind)
                .and_then(|o| o["optionId"].as_str())
        });
        let outcome = match option {
            Some(option) => json!({ "outcome": "selected", "optionId": option }),
            None => json!({ "outcome": "cancelled" }),
        };
        Some(vec![json!({
            "jsonrpc": "2.0",
            "id": rpc_id,
            "result": { "outcome": outcome },
        })
        .to_string()])
    }

    fn interrupt(&mut self) -> Vec<String> {
        let Some(session) = self.session.clone().filter(|_| self.prompting) else {
            return Vec::new();
        };
        let open = std::mem::take(&mut self.open);
        self.events
            .extend(open.keys().map(|request_id| ChatEvent::PermissionResolved {
                request_id: request_id.clone(),
                allowed: false,
                elsewhere: false,
            }));
        let mut lines: Vec<String> = open
            .into_values()
            .map(|(rpc_id, _)| {
                json!({ "jsonrpc": "2.0", "id": rpc_id, "result": { "outcome": { "outcome": "cancelled" } } })
                    .to_string()
            })
            .collect();
        lines.push(
            json!({ "jsonrpc": "2.0", "method": "session/cancel", "params": { "sessionId": session } })
                .to_string(),
        );
        lines
    }

    fn set(&mut self, setting: &ChatSetting) -> Option<Vec<String>> {
        let Some(session) = self.session.clone() else {
            let queued = matches!(
                setting,
                ChatSetting::Model(_) | ChatSetting::PermissionMode(_)
            );
            return queued.then(|| {
                self.queued_settings.push(setting.clone());
                Vec::new()
            });
        };
        let (kind, method, params, value) = match setting {
            ChatSetting::Model(model) => (
                Asked::Model,
                "session/set_model",
                json!({ "sessionId": session, "modelId": model }),
                model,
            ),
            ChatSetting::PermissionMode(mode) if self.modes.contains(mode) => (
                Asked::Mode,
                "session/set_mode",
                json!({ "sessionId": session, "modeId": mode }),
                mode,
            ),
            _ => return None,
        };
        let line = self.request(kind, method, params);
        self.asked_settings.insert(self.next_request, value.clone());
        Some(vec![line])
    }

    fn parse(&mut self, line: &str) -> Vec<ChatEvent> {
        let Ok(msg) = serde_json::from_str::<Value>(line) else {
            return Vec::new();
        };
        let mut events = match self.sent.take() {
            Some(id) => vec![
                ChatEvent::UserRead { id },
                ChatEvent::Status {
                    status: "requesting".into(),
                    tool: None,
                },
            ],
            None => Vec::new(),
        };
        events.extend(self.parse_message(&msg));
        events
    }

    fn take_replies(&mut self) -> Vec<String> {
        std::mem::take(&mut self.replies)
    }

    fn take_events(&mut self) -> Vec<ChatEvent> {
        std::mem::take(&mut self.events)
    }

    /// The "transcript" is the id of the session worki recorded for this chat; the agent
    /// replays the conversation itself when it loads the session.
    fn history(&mut self, transcript: &str) -> Vec<ChatEvent> {
        let session = transcript.trim();
        if !session.is_empty() {
            self.session = Some(session.to_owned());
        }
        Vec::new()
    }

    fn take_state(&mut self) -> Option<StateUpdate> {
        if !std::mem::take(&mut self.changed) {
            return None;
        }
        Some(StateUpdate {
            agent: Some(self.state.clone()),
            usage: self.usage.take(),
            conversation: self.session.clone(),
        })
    }
}

/// What to tell the user when the agent can't open a session, which is mostly a missing sign-in.
fn session_error(name: &str, hint: &str, error: &str) -> String {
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
fn tool(call: &Value) -> (String, Value) {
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
fn tool_result(id: &str, update: &Value) -> Option<ChatEvent> {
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

#[cfg(test)]
mod tests {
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
        assert!(
            matches!(&events[0], ChatEvent::Notice { text } if text.contains("Invalid session"))
        );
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
        let error = r#"{"jsonrpc":"2.0","error":{"code":-32000,"message":"Authentication required"},"id":2}"#;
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
        assert!(
            in_container.contains("Antigravity account") && !in_container.contains("Run `agy`")
        );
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
}

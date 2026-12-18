//! Codex's app-server protocol (`codex app-server`): JSON-RPC 2.0 without the `jsonrpc` field,
//! one message per line both ways. worki starts or resumes a thread, runs each message as a turn
//! and answers Codex's approval requests.

use std::collections::{HashMap, HashSet};

use base64::Engine;
use serde_json::{json, Value};

use super::{
    data_url, non_empty, Attachment, ChatCommand, ChatEvent, ChatProtocol, ChatSetting,
    ModelChoice, PermissionAnswer, Question, QuestionOption, SentAttachment, StateUpdate,
};
use crate::{AgentState, ModelUsage, RemoteControl};

/// Codex's approval policies worki offers, as permission modes.
const APPROVAL_POLICIES: [&str; 3] = ["untrusted", "on-request", "never"];

/// Where Codex's thread for each worki session is recorded, under `CODEX_HOME`; shared with
/// Codex running in a terminal.
const SESSIONS_DIR: &str = "worki-sessions";

pub struct CodexOptions {
    pub developer_instructions: Option<String>,
    /// worki already confines the agent, so Codex's own sandbox would only get in the way.
    pub confined: bool,
    pub remote_control: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Asked {
    Initialize,
    Thread,
    Models,
    Skills,
    Account,
    Turn,
    /// Turning Remote Control on (`true`) or off.
    Remote(bool),
    Pairing,
    Other,
}

pub struct CodexProtocol {
    session_id: String,
    options: CodexOptions,
    thread: Option<String>,
    resuming: bool,
    codex_home: Option<String>,
    next_request: u64,
    asked: HashMap<u64, Asked>,
    turn: Option<String>,
    /// Messages sent before the thread exists, sent once it does.
    waiting: Vec<(String, Vec<Value>)>,
    /// Codex's open requests, by the id worki shows, with what answers them.
    open: HashMap<String, OpenRequest>,
    /// File changes Codex announced, by item id, for approvals that only name the item.
    file_changes: HashMap<String, Value>,
    model: Option<String>,
    effort: Option<String>,
    approval_policy: Option<String>,
    model_names: HashMap<String, String>,
    /// Paths of the skills Codex offers, by name.
    skills: HashMap<String, String>,
    replies: Vec<String>,
    events: Vec<ChatEvent>,
    state: AgentState,
    usage: Option<Vec<ModelUsage>>,
    remote: RemoteControl,
    /// Ids of the messages worki sent, to tell them from those a paired device sends.
    sent: HashSet<String>,
    changed: bool,
}

struct OpenRequest {
    rpc_id: Value,
    kind: RequestKind,
}

enum RequestKind {
    Approval,
    Elicitation,
    Permissions(Value),
    /// Question ids by question text.
    Questions(HashMap<String, String>),
}

impl CodexProtocol {
    pub fn new(session_id: impl Into<String>, options: CodexOptions) -> Self {
        Self {
            session_id: session_id.into(),
            options,
            thread: None,
            resuming: false,
            codex_home: None,
            next_request: 0,
            asked: HashMap::new(),
            turn: None,
            waiting: Vec::new(),
            open: HashMap::new(),
            file_changes: HashMap::new(),
            model: None,
            effort: None,
            approval_policy: None,
            model_names: HashMap::new(),
            skills: HashMap::new(),
            replies: Vec::new(),
            events: Vec::new(),
            state: AgentState::default(),
            usage: None,
            remote: RemoteControl {
                state: "off".into(),
                pairing: true,
                ..Default::default()
            },
            sent: HashSet::new(),
            changed: false,
        }
    }

    fn remote_control(&mut self, on: bool) -> String {
        let method = if on {
            self.remote_status("connecting");
            "remoteControl/enable"
        } else {
            "remoteControl/disable"
        };
        // Ephemeral: for this app-server only, not what the user's own Codex remembers.
        self.request(Asked::Remote(on), method, json!({ "ephemeral": true }))
    }

    fn report_remote(&mut self) {
        self.state.remote_control = Some(self.remote.clone());
        self.changed = true;
    }

    fn remote_status(&mut self, status: &str) {
        if status == "disabled" {
            self.remote.state = "off".into();
            self.remote.pairing_code = None;
            self.remote.pairing_expires = None;
        } else {
            self.remote.state = status.to_owned();
        }
        self.report_remote();
    }

    fn request(&mut self, kind: Asked, method: &str, params: Value) -> String {
        self.next_request += 1;
        self.asked.insert(self.next_request, kind);
        json!({ "method": method, "id": self.next_request, "params": params }).to_string()
    }

    fn sandbox(&self) -> &'static str {
        if self.options.confined {
            "danger-full-access"
        } else {
            "workspace-write"
        }
    }

    fn session(&self) -> ChatEvent {
        ChatEvent::Session {
            model: self.model.clone(),
            permission_mode: self.approval_policy.clone(),
            effort: self.effort.clone(),
        }
    }

    fn update_state(&mut self) {
        self.state.model = self
            .model
            .as_ref()
            .map(|m| self.model_names.get(m).cloned().unwrap_or(m.clone()));
        self.state.effort = self.effort.clone();
        self.state.permission_mode = self.approval_policy.clone();
        self.changed = true;
    }

    fn turn_start(&mut self, id: &str, input: Vec<Value>) -> String {
        let thread = self.thread.clone().unwrap_or_default();
        let mut params = json!({
            "threadId": thread,
            "clientUserMessageId": id,
            "input": input,
        });
        if let Some(model) = &self.model {
            params["model"] = json!(model);
        }
        if let Some(effort) = &self.effort {
            params["effort"] = json!(effort);
        }
        if let Some(policy) = &self.approval_policy {
            params["approvalPolicy"] = json!(policy);
        }
        self.request(Asked::Turn, "turn/start", params)
    }

    #[allow(clippy::too_many_lines)]
    fn response(&mut self, id: u64, msg: &Value) -> Vec<ChatEvent> {
        let Some(kind) = self.asked.remove(&id) else {
            return Vec::new();
        };
        let result = &msg["result"];
        if let Some(error) = msg["error"]["message"].as_str() {
            return match kind {
                Asked::Thread if self.resuming => {
                    // The thread is gone (or never saved): start a new one.
                    self.resuming = false;
                    self.thread = None;
                    let start = self.thread_start();
                    self.replies.push(start);
                    vec![ChatEvent::Notice {
                        text: format!("Couldn't continue the earlier conversation: {error}"),
                    }]
                }
                Asked::Turn => {
                    vec![ChatEvent::TurnEnded {
                        ok: false,
                        interrupted: false,
                        error: Some(error.to_owned()),
                    }]
                }
                Asked::Thread => vec![ChatEvent::Notice {
                    text: format!("Codex couldn't start the conversation: {error}"),
                }],
                Asked::Remote(on) => {
                    let to = if on {
                        self.remote_status("disabled");
                        "on"
                    } else {
                        "off"
                    };
                    vec![ChatEvent::Notice {
                        text: format!("Couldn't turn {to} Remote Control: {error}"),
                    }]
                }
                Asked::Pairing => vec![ChatEvent::Notice {
                    text: format!("Couldn't create a pairing code: {error}"),
                }],
                Asked::Initialize
                | Asked::Models
                | Asked::Skills
                | Asked::Account
                | Asked::Other => Vec::new(),
            };
        }
        match kind {
            Asked::Initialize => {
                self.codex_home = result["codexHome"].as_str().map(str::to_owned);
                self.state.version = result["userAgent"]
                    .as_str()
                    .and_then(|ua| ua.split_whitespace().next())
                    .and_then(|first| first.split('/').nth(1))
                    .map(str::to_owned);
                self.remember_thread();
                self.report_remote();
                Vec::new()
            }
            Asked::Remote(_) => {
                if let Some(status) = result["status"].as_str() {
                    self.remote_status(status);
                }
                Vec::new()
            }
            Asked::Pairing => {
                self.remote.pairing_code = result["manualPairingCode"]
                    .as_str()
                    .or(result["pairingCode"].as_str())
                    .map(str::to_owned);
                self.remote.pairing_expires = result["expiresAt"].as_i64();
                self.report_remote();
                Vec::new()
            }
            Asked::Thread => {
                let thread = &result["thread"];
                self.thread = thread["id"].as_str().map(str::to_owned);
                let given = |key: &str| result[key].as_str().map(str::to_owned);
                self.model = self.model.take().or_else(|| given("model"));
                self.effort = self.effort.take().or_else(|| given("reasoningEffort"));
                self.approval_policy = self
                    .approval_policy
                    .take()
                    .or_else(|| given("approvalPolicy"));
                self.update_state();
                self.remember_thread();
                let mut events = Vec::new();
                if std::mem::take(&mut self.resuming) {
                    events.extend(past_turns(&thread["turns"]));
                    if !events.is_empty() {
                        events.push(ChatEvent::Notice {
                            text: "Continued from an earlier session".into(),
                        });
                        // History isn't a turn the agent is working on.
                        events.push(ChatEvent::TurnEnded {
                            ok: true,
                            interrupted: false,
                            error: None,
                        });
                    }
                }
                events.push(self.session());
                for (id, input) in std::mem::take(&mut self.waiting) {
                    let line = self.turn_start(&id, input);
                    self.replies.push(line);
                }
                events
            }
            Asked::Account => {
                let account = &result["account"];
                self.state.account = (account["type"] == "chatgpt")
                    .then(|| super::account(account, "planType", "workspaceName"))
                    .flatten();
                self.changed = true;
                Vec::new()
            }
            Asked::Models => {
                let models: Vec<ModelChoice> = result["data"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|m| m["hidden"] != true)
                    .map(|m| ModelChoice {
                        value: m["id"].as_str().unwrap_or_default().to_owned(),
                        model: m["model"].as_str().map(str::to_owned),
                        label: m["displayName"].as_str().unwrap_or_default().to_owned(),
                        description: non_empty(&m["description"]),
                        effort_levels: m["supportedReasoningEfforts"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|e| e["reasoningEffort"].as_str().map(str::to_owned))
                            .collect(),
                    })
                    .filter(|m| !m.value.is_empty())
                    .collect();
                for m in &models {
                    self.model_names.insert(m.value.clone(), m.label.clone());
                }
                self.update_state();
                vec![ChatEvent::Options {
                    models,
                    permission_modes: APPROVAL_POLICIES.map(String::from).to_vec(),
                }]
            }
            Asked::Skills => {
                let commands = result["data"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .flat_map(|entry| entry["skills"].as_array().into_iter().flatten())
                    .filter(|s| s["enabled"] != false)
                    .filter_map(|s| Some((s["name"].as_str()?, s["path"].as_str()?, s)))
                    .filter(|(name, path, _)| {
                        self.skills.insert((*name).into(), (*path).into()).is_none()
                    })
                    .map(|(name, _, skill)| ChatCommand {
                        trigger: format!("${name}"),
                        description: non_empty(&skill["shortDescription"])
                            .or_else(|| non_empty(&skill["description"])),
                        argument_hint: None,
                    })
                    .collect();
                vec![ChatEvent::Commands { commands }]
            }
            Asked::Turn => {
                if let Some(turn) = result["turn"]["id"].as_str() {
                    self.turn = Some(turn.to_owned());
                }
                Vec::new()
            }
            Asked::Other => Vec::new(),
        }
    }

    fn thread_start(&mut self) -> String {
        let mut params = json!({ "sandbox": self.sandbox() });
        if let Some(instructions) = &self.options.developer_instructions {
            params["developerInstructions"] = json!(instructions);
        }
        self.request(Asked::Thread, "thread/start", params)
    }

    /// Records the session's thread where Codex keeps its files, so worki resumes it next time.
    fn remember_thread(&mut self) {
        let (Some(home), Some(thread)) = (self.codex_home.clone(), self.thread.clone()) else {
            return;
        };
        let dir = format!("{}/{SESSIONS_DIR}", home.trim_end_matches('/'));
        let mkdir = self.request(
            Asked::Other,
            "fs/createDirectory",
            json!({ "path": dir, "recursive": true }),
        );
        let write = self.request(
            Asked::Other,
            "fs/writeFile",
            json!({
                "path": format!("{dir}/{}", self.session_id),
                "dataBase64": base64::engine::general_purpose::STANDARD.encode(thread),
            }),
        );
        self.replies.extend([mkdir, write]);
    }

    fn notification(&mut self, method: &str, params: &Value) -> Vec<ChatEvent> {
        match method {
            "turn/started" => {
                self.turn = params["turn"]["id"].as_str().map(str::to_owned);
                vec![ChatEvent::Status {
                    status: "requesting".into(),
                    tool: None,
                }]
            }
            "turn/completed" => {
                self.turn = None;
                let turn = &params["turn"];
                let status = turn["status"].as_str().unwrap_or_default();
                let interrupted = status == "interrupted";
                let ok = status == "completed";
                let error = (!ok && !interrupted).then(|| {
                    turn["error"]["message"]
                        .as_str()
                        .unwrap_or("The agent stopped with an error")
                        .to_owned()
                });
                vec![ChatEvent::TurnEnded {
                    ok,
                    interrupted,
                    error,
                }]
            }
            "item/started" => self.item_started(&params["item"]),
            "item/completed" => item_events(&params["item"], true),
            "item/agentMessage/delta" => vec![ChatEvent::TextDelta {
                id: params["itemId"].as_str().unwrap_or_default().to_owned(),
                text: params["delta"].as_str().unwrap_or_default().to_owned(),
                parent: None,
            }],
            "item/reasoning/summaryTextDelta" | "item/reasoning/textDelta" => {
                vec![ChatEvent::Status {
                    status: "thinking".into(),
                    tool: None,
                }]
            }
            "serverRequest/resolved" => {
                let id = rpc_key(&params["requestId"]);
                match self.open.remove(&id) {
                    Some(_) => vec![ChatEvent::PermissionResolved {
                        request_id: id,
                        allowed: false,
                        elsewhere: false,
                    }],
                    None => Vec::new(),
                }
            }
            "thread/tokenUsage/updated" => {
                self.token_usage(&params["tokenUsage"]);
                Vec::new()
            }
            "error" if params["willRetry"] == true => vec![ChatEvent::Notice {
                text: format!(
                    "{} Retrying…",
                    params["error"]["message"]
                        .as_str()
                        .unwrap_or("Codex hit an error.")
                ),
            }],
            "remoteControl/status/changed" => {
                if let Some(status) = params["status"].as_str() {
                    self.remote_status(status);
                }
                Vec::new()
            }
            "model/rerouted" => {
                self.model = params["toModel"]
                    .as_str()
                    .or(params["model"].as_str())
                    .map(str::to_owned)
                    .or(self.model.take());
                self.update_state();
                vec![self.session()]
            }
            _ => Vec::new(),
        }
    }

    fn item_started(&mut self, item: &Value) -> Vec<ChatEvent> {
        let id = item["id"].as_str().unwrap_or_default().to_owned();
        match item["type"].as_str() {
            Some("userMessage") => match item["clientId"].as_str() {
                Some(client) if self.sent.remove(client) => vec![ChatEvent::UserRead {
                    id: client.to_owned(),
                }],
                _ if self.remote.state != "off" => vec![user_message(item)],
                _ => Vec::new(),
            },
            Some("agentMessage") => vec![ChatEvent::Status {
                status: "writing".into(),
                tool: None,
            }],
            Some("reasoning") => vec![ChatEvent::Status {
                status: "thinking".into(),
                tool: None,
            }],
            Some("fileChange") => {
                self.file_changes.insert(id, item.clone());
                item_events(item, false)
            }
            _ => item_events(item, false),
        }
    }

    fn token_usage(&mut self, usage: &Value) {
        let total = &usage["total"];
        let count = |u: &Value, key: &str| u[key].as_u64().unwrap_or(0);
        if let Some(model) = self.model.clone() {
            let cached = count(total, "cachedInputTokens");
            self.usage = Some(vec![ModelUsage {
                model,
                input: count(total, "inputTokens").saturating_sub(cached),
                output: count(total, "outputTokens"),
                cache_write: count(total, "cacheWriteInputTokens"),
                cache_write_1h: 0,
                cache_read: cached,
            }]);
        }
        if let Some(window) = usage["modelContextWindow"].as_u64().filter(|w| *w > 0) {
            let used = count(&usage["last"], "inputTokens");
            self.state.context_size = Some(window);
            self.state.context_used = Some((used as f64 / window as f64 * 1000.0).round() / 10.0);
        }
        self.changed = true;
    }

    #[allow(clippy::too_many_lines)]
    fn server_request(&mut self, msg: &Value) -> Vec<ChatEvent> {
        let rpc_id = msg["id"].clone();
        let request_id = rpc_key(&rpc_id);
        let params = &msg["params"];
        let (tool, input, kind, questions) = match msg["method"].as_str() {
            Some("item/commandExecution/requestApproval") => (
                "Bash".to_owned(),
                json!({
                    "command": command_text(params),
                    "description": params["reason"],
                }),
                RequestKind::Approval,
                Vec::new(),
            ),
            Some("item/fileChange/requestApproval") => {
                let item = params["itemId"]
                    .as_str()
                    .and_then(|id| self.file_changes.get(id))
                    .cloned()
                    .unwrap_or_default();
                (
                    "Edit".to_owned(),
                    json!({
                        "file_path": item["changes"][0]["path"],
                        "diff": item["changes"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|c| c["diff"].as_str())
                            .collect::<Vec<_>>()
                            .join("\n"),
                        "description": params["reason"],
                    }),
                    RequestKind::Approval,
                    Vec::new(),
                )
            }
            Some("item/permissions/requestApproval") => (
                "Permissions".to_owned(),
                json!({ "reason": params["reason"], "permissions": params["permissions"] }),
                RequestKind::Permissions(params["permissions"].clone()),
                Vec::new(),
            ),
            Some("mcpServer/elicitation/request")
                if params["_meta"]["codex_approval_kind"] == "mcp_tool_call" =>
            {
                let meta = &params["_meta"];
                (
                    format!(
                        "{}.{}",
                        params["serverName"].as_str().unwrap_or_default(),
                        meta["tool_name"].as_str().unwrap_or_default()
                    ),
                    meta["tool_params"].clone(),
                    RequestKind::Elicitation,
                    Vec::new(),
                )
            }
            Some("item/tool/requestUserInput") => {
                let asked = params["questions"].as_array().cloned().unwrap_or_default();
                let ids = asked
                    .iter()
                    .map(|q| {
                        (
                            q["question"].as_str().unwrap_or_default().to_owned(),
                            q["id"].as_str().unwrap_or_default().to_owned(),
                        )
                    })
                    .collect();
                let questions = asked
                    .iter()
                    .map(|q| Question {
                        question: q["question"].as_str().unwrap_or_default().to_owned(),
                        header: q["header"].as_str().map(str::to_owned),
                        options: q["options"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .map(|o| QuestionOption {
                                label: o["label"].as_str().unwrap_or_default().to_owned(),
                                description: o["description"].as_str().map(str::to_owned),
                            })
                            .collect(),
                        multi_select: false,
                    })
                    .collect();
                (
                    "AskUserQuestion".to_owned(),
                    params.clone(),
                    RequestKind::Questions(ids),
                    questions,
                )
            }
            _ => {
                self.replies.push(
                    json!({
                        "id": rpc_id,
                        "error": { "code": -32601, "message": "worki doesn't handle this request" },
                    })
                    .to_string(),
                );
                return Vec::new();
            }
        };
        self.open
            .insert(request_id.clone(), OpenRequest { rpc_id, kind });
        vec![ChatEvent::Permission {
            request_id,
            tool,
            input,
            questions,
        }]
    }
}

impl ChatProtocol for CodexProtocol {
    fn start(&mut self) -> Vec<String> {
        let initialize = self.request(
            Asked::Initialize,
            "initialize",
            json!({
                "clientInfo": { "name": "worki", "title": "worki", "version": env!("CARGO_PKG_VERSION") },
                // Remote Control is among Codex's experimental methods.
                "capabilities": { "experimentalApi": true },
            }),
        );
        let initialized = json!({ "method": "initialized" }).to_string();
        let thread = match self.thread.clone() {
            Some(thread) => {
                self.resuming = true;
                let mut params = json!({ "threadId": thread, "sandbox": self.sandbox() });
                if let Some(instructions) = &self.options.developer_instructions {
                    params["developerInstructions"] = json!(instructions);
                }
                self.request(Asked::Thread, "thread/resume", params)
            }
            None => self.thread_start(),
        };
        let models = self.request(Asked::Models, "model/list", json!({}));
        let skills = self.request(Asked::Skills, "skills/list", json!({}));
        let account = self.request(Asked::Account, "account/read", json!({}));
        let mut lines = vec![initialize, initialized, thread, models, skills, account];
        if self.options.remote_control {
            lines.push(self.remote_control(true));
        }
        lines
    }

    fn message(&mut self, id: &str, text: &str, attachments: &[Attachment]) -> Vec<String> {
        let mut input: Vec<Value> = attachments
            .iter()
            .map(|a| match a {
                Attachment::Image {
                    media_type, data, ..
                } => json!({ "type": "image", "url": data_url(media_type, data) }),
                Attachment::Text { name, text } => json!({
                    "type": "text",
                    "text": super::attached_file(name, text),
                    "text_elements": [],
                }),
            })
            .collect();
        for name in text.split_whitespace().filter_map(|w| w.strip_prefix('$')) {
            if let Some(path) = self.skills.get(name) {
                input.push(json!({ "type": "skill", "name": name, "path": path }));
            }
        }
        if !text.trim().is_empty() {
            input.push(json!({ "type": "text", "text": text, "text_elements": [] }));
        }
        self.sent.insert(id.to_owned());
        if self.thread.is_none() {
            self.waiting.push((id.to_owned(), input));
            return Vec::new();
        }
        match self.turn.clone() {
            Some(turn) => {
                let params = json!({
                    "threadId": self.thread,
                    "clientUserMessageId": id,
                    "input": input,
                    "expectedTurnId": turn,
                });
                vec![self.request(Asked::Other, "turn/steer", params)]
            }
            None => vec![self.turn_start(id, input)],
        }
    }

    fn answer(&mut self, request_id: &str, answer: &PermissionAnswer) -> Option<Vec<String>> {
        let open = self.open.remove(request_id)?;
        let result = match (&open.kind, answer) {
            (RequestKind::Approval, PermissionAnswer::Deny { .. }) => {
                json!({ "decision": "decline" })
            }
            (RequestKind::Approval, _) => json!({ "decision": "accept" }),
            (RequestKind::Elicitation, PermissionAnswer::Deny { .. }) => {
                json!({ "action": "decline" })
            }
            (RequestKind::Elicitation, _) => json!({ "action": "accept", "content": {} }),
            (RequestKind::Permissions(_), PermissionAnswer::Deny { .. }) => {
                json!({ "permissions": {}, "scope": "turn" })
            }
            (RequestKind::Permissions(asked), _) => {
                json!({ "permissions": asked, "scope": "turn" })
            }
            (RequestKind::Questions(ids), PermissionAnswer::Answers { answers }) => {
                let answers: serde_json::Map<String, Value> = answers
                    .iter()
                    .map(|(question, answer)| {
                        let id = ids.get(question).cloned().unwrap_or(question.clone());
                        (id, json!({ "answers": [answer] }))
                    })
                    .collect();
                json!({ "answers": answers })
            }
            (RequestKind::Questions(_), _) => json!({ "answers": {} }),
        };
        Some(vec![
            json!({ "id": open.rpc_id, "result": result }).to_string()
        ])
    }

    fn interrupt(&mut self) -> Vec<String> {
        match (self.thread.clone(), self.turn.clone()) {
            (Some(thread), Some(turn)) => vec![self.request(
                Asked::Other,
                "turn/interrupt",
                json!({ "threadId": thread, "turnId": turn }),
            )],
            _ => Vec::new(),
        }
    }

    /// Codex takes these with the next turn, so they're applied here and confirmed at once.
    fn set(&mut self, setting: &ChatSetting) -> Option<Vec<String>> {
        match setting {
            ChatSetting::Model(model) => self.model = Some(model.clone()),
            ChatSetting::Effort(effort) => self.effort = Some(effort.clone()),
            ChatSetting::PermissionMode(mode) => {
                if !APPROVAL_POLICIES.contains(&mode.as_str()) {
                    return None;
                }
                self.approval_policy = Some(mode.clone());
            }
            ChatSetting::RemoteControl(on) => return Some(vec![self.remote_control(*on)]),
            ChatSetting::RemotePairing => {
                return Some(vec![self.request(
                    Asked::Pairing,
                    "remoteControl/pairing/start",
                    json!({ "manualCode": true }),
                )]);
            }
        }
        self.update_state();
        let session = self.session();
        self.events.push(session);
        Some(Vec::new())
    }

    fn parse(&mut self, line: &str) -> Vec<ChatEvent> {
        let Ok(msg) = serde_json::from_str::<Value>(line) else {
            return Vec::new();
        };
        // A paired device can work in other threads of this app-server.
        let thread = msg["params"]["threadId"].as_str();
        if thread.is_some() && self.thread.is_some() && thread != self.thread.as_deref() {
            return Vec::new();
        }
        match (msg["method"].as_str(), msg.get("id")) {
            (Some(_), Some(_)) => self.server_request(&msg),
            (Some(method), None) => self.notification(method, &msg["params"]),
            (None, Some(id)) => match id.as_u64() {
                Some(id) => self.response(id, &msg),
                None => Vec::new(),
            },
            (None, None) => Vec::new(),
        }
    }

    fn take_replies(&mut self) -> Vec<String> {
        std::mem::take(&mut self.replies)
    }

    fn take_events(&mut self) -> Vec<ChatEvent> {
        std::mem::take(&mut self.events)
    }

    /// The "transcript" is the id of the Codex thread worki recorded for this session; the
    /// conversation itself comes with resuming the thread.
    fn history(&mut self, transcript: &str) -> Vec<ChatEvent> {
        let thread = transcript.trim();
        if !thread.is_empty() {
            self.thread = Some(thread.to_owned());
        }
        Vec::new()
    }

    fn take_state(&mut self) -> Option<StateUpdate> {
        if !std::mem::take(&mut self.changed) {
            return None;
        }
        Some(StateUpdate {
            conversation: None,
            agent: Some(self.state.clone()),
            usage: self.usage.take(),
        })
    }
}

/// JSON-RPC ids may be numbers or strings; worki keys requests by their text.
fn rpc_key(id: &Value) -> String {
    match id {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// The command as the agent wrote it, without the shell Codex wraps it in.
fn command_text(item: &Value) -> String {
    let actions = item["commandActions"].as_array();
    match actions.map(Vec::as_slice) {
        Some([only]) => only["command"].as_str().map(str::to_owned),
        _ => None,
    }
    .or_else(|| item["command"].as_str().map(str::to_owned))
    .unwrap_or_default()
}

/// What an item adds to the conversation; `done` once Codex completed it.
fn item_events(item: &Value, done: bool) -> Vec<ChatEvent> {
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
fn texts(blocks: &Value) -> String {
    blocks
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|b| b["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The conversation of a resumed thread, from the turns Codex returns with it.
fn past_turns(turns: &Value) -> Vec<ChatEvent> {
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

fn user_message(item: &Value) -> ChatEvent {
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

#[cfg(test)]
mod tests {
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
            .parse(r#"{"method": "turn/started", "params": {"threadId": "other", "turn": {"id": "t9"}}}"#)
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
        assert!(
            matches!(&events[0], ChatEvent::Notice { text } if text.contains("no rollout found"))
        );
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
}

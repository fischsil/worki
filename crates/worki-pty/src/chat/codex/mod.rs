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

mod inbound;
mod items;
mod protocol;
#[cfg(test)]
mod tests;

use items::*;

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
}

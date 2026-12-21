//! The Agent Client Protocol as Antigravity CLI (`agy acp`), Grok (`grok agent stdio`) and
//! OpenCode (`opencode acp`) speak it: JSON-RPC 2.0, one message per line both ways. worki opens
//! or loads a session, sends each message as a prompt and answers the agent's permission requests.

use std::collections::{HashMap, VecDeque};

use serde_json::{json, Value};

use super::{
    non_empty, Attachment, ChatCommand, ChatEvent, ChatProtocol, ChatSetting, ModelChoice,
    PermissionAnswer, StateUpdate,
};
use crate::{AgentState, ModelUsage};

mod inbound;
mod protocol;
#[cfg(test)]
mod tests;
mod tools;

use tools::*;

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
    OpenCode,
}

impl AcpAgent {
    /// What the chat calls the agent.
    pub fn name(self) -> &'static str {
        match self {
            Self::Antigravity => "Antigravity",
            Self::Grok => "Grok",
            Self::OpenCode => "OpenCode",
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
            (Self::OpenCode, true) => {
                "Add your model provider's API key as a secret, such as ANTHROPIC_API_KEY or OPENAI_API_KEY."
            }
            (Self::OpenCode, false) => "Run `opencode auth login` once in a terminal.",
        }
    }

    /// Whether it takes instructions for its system prompt with a new session; agy and OpenCode
    /// read them from files.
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
    /// The ids of the agent's model and mode config options, when it offers `configOptions`.
    model_config: Option<String>,
    mode_config: Option<String>,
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
            model_config: None,
            mode_config: None,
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
}

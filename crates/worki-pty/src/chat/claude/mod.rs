//! Claude Code's stream-json protocol (`claude -p --input-format stream-json --output-format
//! stream-json --verbose --include-partial-messages --permission-prompt-tool stdio`): one JSON
//! object per line both ways, with permission requests and interrupts as control messages.

use std::collections::{HashMap, HashSet};

use serde_json::{json, Value};

use super::{
    data_url, non_empty, Attachment, BackgroundTask, ChatCommand, ChatEvent, ChatProtocol,
    ChatSetting, ModelChoice, PermissionAnswer, Question, SentAttachment, StateUpdate,
};

/// Claude Code's permission modes worki offers. Skipping all prompts isn't among them: Claude
/// Code only allows it for sessions started with it.
const PERMISSION_MODES: [&str; 4] = ["default", "acceptEdits", "plan", "auto"];
use crate::{AgentState, ModelUsage, RemoteControl};

mod inbound;
mod items;
mod protocol;
#[cfg(test)]
mod tests;

use items::*;

#[derive(Default)]
pub struct ClaudeProtocol {
    session_id: String,
    next_request: u64,
    /// worki's control requests waiting for an answer, by request id, with what they ask.
    asked: HashMap<String, Value>,
    effort: Option<String>,
    /// Display names of the models Claude Code offers, by model id.
    model_names: HashMap<String, String>,
    /// The message and content block being streamed, per subagent (`None` for the main agent).
    streaming: HashMap<Option<String>, (String, u64)>,
    /// Open permission requests and the tool input they were asked with.
    open: HashMap<String, Value>,
    /// Messages worki sent that Claude Code hasn't echoed back yet.
    sent: HashSet<String>,
    replies: Vec<String>,
    state: AgentState,
    /// Tokens the main agent's last request sent, which is what fills its context window.
    context_tokens: Option<u64>,
    changed: bool,
    usage: Option<Vec<ModelUsage>>,
    remote_control_at_start: bool,
    remote: Remote,
}

#[derive(Default)]
struct Remote {
    on: bool,
    state: Option<String>,
    url: Option<String>,
}

impl ClaudeProtocol {
    pub fn new(session_id: impl Into<String>) -> Self {
        Self {
            session_id: session_id.into(),
            ..Default::default()
        }
    }

    pub fn with_remote_control(mut self, on: bool) -> Self {
        self.remote_control_at_start = on;
        self
    }

    fn remote_control(&mut self, on: bool) -> String {
        self.remote.on = on;
        self.control(json!({ "subtype": "remote_control", "enabled": on }))
    }

    fn report_remote(&mut self) {
        let state = if self.remote.on {
            self.remote.state.as_deref().unwrap_or("connecting")
        } else {
            "off"
        };
        self.state.remote_control = Some(RemoteControl {
            state: state.to_owned(),
            url: self.remote.url.clone().filter(|_| self.remote.on),
            ..Default::default()
        });
        self.changed = true;
    }

    fn control(&mut self, request: Value) -> String {
        self.next_request += 1;
        let id = format!("worki_{}", self.next_request);
        self.asked.insert(id.clone(), request.clone());
        json!({ "type": "control_request", "request_id": id, "request": request }).to_string()
    }

    fn session(&self) -> ChatEvent {
        ChatEvent::Session {
            model: self.state.model.clone(),
            permission_mode: self.state.permission_mode.clone(),
            effort: self.effort.clone(),
        }
    }
}

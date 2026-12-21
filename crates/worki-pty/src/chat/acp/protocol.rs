use super::*;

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
                    "text": crate::chat::attached_file(name, text),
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
        let (kind, config, method, key, value) = match setting {
            ChatSetting::Model(model) => (
                Asked::Model,
                self.model_config.clone(),
                "session/set_model",
                "modelId",
                model,
            ),
            ChatSetting::PermissionMode(mode) if self.modes.contains(mode) => (
                Asked::Mode,
                self.mode_config.clone(),
                "session/set_mode",
                "modeId",
                mode,
            ),
            _ => return None,
        };
        let (method, params) = match config {
            Some(config) => (
                "session/set_config_option",
                json!({ "sessionId": session, "configId": config, "value": value }),
            ),
            None => {
                let mut params = json!({ "sessionId": session });
                params[key] = json!(value);
                (method, params)
            }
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

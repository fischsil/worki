use super::*;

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
                    "text": crate::chat::attached_file(name, text),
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

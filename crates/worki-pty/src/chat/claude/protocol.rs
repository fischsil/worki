use super::*;

impl ChatProtocol for ClaudeProtocol {
    fn start(&mut self) -> Vec<String> {
        let mut lines = vec![self
            .control(json!({ "subtype": "initialize", "hooks": null, "promptSuggestions": true }))];
        if self.remote_control_at_start {
            lines.push(self.remote_control(true));
        }
        lines
    }

    fn message(&mut self, id: &str, text: &str, attachments: &[Attachment]) -> Vec<String> {
        let mut content: Vec<Value> = attachments
            .iter()
            .map(|a| match a {
                Attachment::Image {
                    media_type, data, ..
                } => json!({
                    "type": "image",
                    "source": { "type": "base64", "media_type": media_type, "data": data },
                }),
                Attachment::Text { name, text } => json!({
                    "type": "text",
                    "text": crate::chat::attached_file(name, text),
                }),
            })
            .collect();
        self.sent.insert(id.to_owned());
        // The API refuses empty text blocks; a message may be only attachments.
        if !text.trim().is_empty() {
            content.push(json!({ "type": "text", "text": text }));
        }
        vec![json!({
            "type": "user",
            "message": { "role": "user", "content": content },
            "parent_tool_use_id": null,
            "session_id": self.session_id,
            "uuid": id,
        })
        .to_string()]
    }

    fn answer(&mut self, request_id: &str, answer: &PermissionAnswer) -> Option<Vec<String>> {
        let input = self.open.remove(request_id)?;
        let response = match answer {
            PermissionAnswer::Allow => json!({ "behavior": "allow", "updatedInput": input }),
            PermissionAnswer::Deny { message } => json!({
                "behavior": "deny",
                "message": message.as_deref().unwrap_or("The user declined this."),
            }),
            PermissionAnswer::Answers { answers } => {
                let mut input = input;
                if let Some(object) = input.as_object_mut() {
                    object.insert("answers".into(), json!(answers));
                }
                json!({ "behavior": "allow", "updatedInput": input })
            }
        };
        Some(vec![json!({
            "type": "control_response",
            "response": { "subtype": "success", "request_id": request_id, "response": response },
        })
        .to_string()])
    }

    fn interrupt(&mut self) -> Vec<String> {
        vec![self.control(json!({ "subtype": "interrupt" }))]
    }

    fn background(&mut self) -> Option<Vec<String>> {
        Some(vec![self.control(json!({ "subtype": "background_tasks" }))])
    }

    fn stop_task(&mut self, task_id: &str) -> Option<Vec<String>> {
        Some(vec![self.control(
            json!({ "subtype": "stop_task", "task_id": task_id }),
        )])
    }

    fn set(&mut self, setting: &ChatSetting) -> Option<Vec<String>> {
        let request = match setting {
            ChatSetting::Model(model) => json!({ "subtype": "set_model", "model": model }),
            ChatSetting::PermissionMode(mode) => {
                json!({ "subtype": "set_permission_mode", "mode": mode })
            }
            // Claude Code has no request for effort; it takes it as a setting.
            ChatSetting::Effort(level) => {
                json!({ "subtype": "apply_flag_settings", "settings": { "effortLevel": level } })
            }
            ChatSetting::RemoteControl(on) => {
                let line = self.remote_control(*on);
                if *on {
                    self.report_remote();
                }
                return Some(vec![line]);
            }
            ChatSetting::RemotePairing => return None,
        };
        Some(vec![self.control(request)])
    }

    fn parse(&mut self, line: &str) -> Vec<ChatEvent> {
        let Ok(msg) = serde_json::from_str::<Value>(line) else {
            return Vec::new();
        };
        let parent = msg["parent_tool_use_id"].as_str().map(str::to_owned);
        match msg["type"].as_str() {
            Some("system") if msg["subtype"] == "init" => {
                self.state.model = msg["model"].as_str().map(str::to_owned);
                self.state.permission_mode = msg["permissionMode"].as_str().map(str::to_owned);
                self.state.version = msg["claude_code_version"].as_str().map(str::to_owned);
                self.state.output_style = msg["output_style"].as_str().map(str::to_owned);
                self.state.effort = self.effort.clone();
                self.changed = true;
                vec![self.session()]
            }
            Some("system") if msg["subtype"] == "status" => match msg["status"].as_str() {
                Some(status) if !status.is_empty() => vec![ChatEvent::Status {
                    status: status.to_owned(),
                    tool: None,
                }],
                _ => Vec::new(),
            },
            Some("system") if msg["subtype"] == "bridge_state" => {
                self.remote.state = msg["state"].as_str().map(str::to_owned);
                if self.remote.on {
                    self.report_remote();
                }
                Vec::new()
            }
            Some("system") if msg["subtype"] == "background_tasks_changed" => {
                let field = |t: &Value, key: &str| t[key].as_str().unwrap_or_default().to_owned();
                let tasks = msg["tasks"].as_array().into_iter().flatten();
                vec![ChatEvent::BackgroundTasks {
                    tasks: tasks
                        .map(|t| BackgroundTask {
                            id: field(t, "task_id"),
                            kind: field(t, "task_type"),
                            description: field(t, "description"),
                        })
                        .collect(),
                }]
            }
            Some("prompt_suggestion") => match msg["suggestion"].as_str() {
                Some(text) if !text.trim().is_empty() => vec![ChatEvent::Suggestion {
                    text: text.to_owned(),
                }],
                _ => Vec::new(),
            },
            Some("stream_event") => self.stream_event(&msg, parent),
            Some("assistant") => self.assistant(&msg, parent),
            Some("user") if msg["isReplay"] == true => match msg["uuid"].as_str() {
                Some(id) if self.sent.remove(id) => vec![ChatEvent::UserRead { id: id.to_owned() }],
                // Sent from elsewhere, such as the Claude app through Remote Control.
                _ => past_user_message(&msg["message"]["content"]),
            },
            Some("user") => self.user(&msg, parent),
            Some("result") => self.result(&msg),
            Some("control_request") => self.control_request(&msg),
            Some("control_response") => self.control_response(&msg),
            Some("control_cancel_request") => {
                let request_id = msg["request_id"].as_str().unwrap_or_default().to_owned();
                match self.open.remove(&request_id) {
                    Some(_) => vec![ChatEvent::PermissionResolved {
                        request_id,
                        allowed: false,
                        elsewhere: self.remote.on,
                    }],
                    None => Vec::new(),
                }
            }
            _ => Vec::new(),
        }
    }

    fn take_replies(&mut self) -> Vec<String> {
        std::mem::take(&mut self.replies)
    }

    /// Reads Claude Code's transcript (`projects/<dir>/<session>.jsonl`): the conversation is in
    /// its `user` and `assistant` lines; subagents' work (`isSidechain`) and what Claude Code adds
    /// on its own (`isMeta`) are left out.
    fn history(&mut self, transcript: &str) -> Vec<ChatEvent> {
        let mut events = Vec::new();
        let mut blocks: HashMap<String, u64> = HashMap::new();
        for line in transcript.lines() {
            let Ok(msg) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            if msg["isSidechain"] == true || msg["isMeta"] == true {
                continue;
            }
            let content = &msg["message"]["content"];
            match msg["type"].as_str() {
                Some("assistant") => {
                    let id = msg["message"]["id"].as_str().unwrap_or_default().to_owned();
                    for block in content.as_array().into_iter().flatten() {
                        let n = blocks.entry(id.clone()).or_default();
                        *n += 1;
                        match block["type"].as_str() {
                            Some("text") => events.push(ChatEvent::Text {
                                id: format!("{id}:history{n}"),
                                text: block["text"].as_str().unwrap_or_default().to_owned(),
                                parent: None,
                            }),
                            Some("tool_use") => events.push(ChatEvent::ToolCall {
                                id: block["id"].as_str().unwrap_or_default().to_owned(),
                                name: block["name"].as_str().unwrap_or_default().to_owned(),
                                input: block["input"].clone(),
                                parent: None,
                            }),
                            _ => {}
                        }
                    }
                }
                Some("user") => events.extend(past_user_message(content)),
                _ => {}
            }
        }
        if !events.is_empty() {
            events.push(ChatEvent::Notice {
                text: "Continued from an earlier session".into(),
            });
        }
        events
    }

    fn take_state(&mut self) -> Option<StateUpdate> {
        if !std::mem::take(&mut self.changed) {
            return None;
        }
        let mut agent = self.state.clone();
        agent.model = agent
            .model
            .map(|id| self.model_names.get(&id).cloned().unwrap_or(id));
        Some(StateUpdate {
            conversation: None,
            agent: Some(agent),
            usage: self.usage.take(),
        })
    }
}

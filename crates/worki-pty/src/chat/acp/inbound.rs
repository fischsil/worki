use super::*;

impl AcpProtocol {
    pub(super) fn response(&mut self, id: u64, msg: &Value) -> Vec<ChatEvent> {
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

    pub(super) fn session_ready(&mut self, result: &Value) -> Vec<ChatEvent> {
        if let Some(id) = result["sessionId"].as_str() {
            self.session = Some(id.to_owned());
            self.changed = true;
        }
        let models = match result["configOptions"].as_array() {
            Some(options) => self.config_options(options),
            None => self.legacy_options(result),
        };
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

    fn legacy_options(&mut self, result: &Value) -> Vec<ModelChoice> {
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
            .filter_map(|m| model_choice(m["modelId"].as_str()?, m))
            .collect();
        self.name_models(&models);
        models
    }

    fn config_options(&mut self, options: &[Value]) -> Vec<ModelChoice> {
        let mut models = Vec::new();
        for option in options {
            let (Some(id), current) = (option["id"].as_str(), option["currentValue"].as_str())
            else {
                continue;
            };
            let values = option["options"].as_array().into_iter().flatten();
            match option["category"].as_str() {
                Some("model") => {
                    self.model_config = Some(id.to_owned());
                    self.model = current.map(str::to_owned);
                    models = values
                        .filter_map(|m| model_choice(m["value"].as_str()?, m))
                        .collect();
                }
                Some("mode") => {
                    self.mode_config = Some(id.to_owned());
                    self.mode = current.map(str::to_owned);
                    self.modes = values
                        .filter_map(|m| m["value"].as_str().map(str::to_owned))
                        .collect();
                }
                _ => {}
            }
        }
        self.name_models(&models);
        models
    }

    fn config_option_update(&mut self, update: &Value) -> Vec<ChatEvent> {
        let options = update["configOptions"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let models = self.config_options(&options);
        self.update_state();
        vec![
            ChatEvent::Options {
                models,
                permission_modes: self.modes.clone(),
            },
            self.session_event(),
        ]
    }

    fn name_models(&mut self, models: &[ModelChoice]) {
        for m in models {
            self.model_names.insert(m.value.clone(), m.label.clone());
        }
    }

    pub(super) fn prompt_usage(&mut self, usage: &Value) {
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

    pub(super) fn update(&mut self, update: &Value) -> Vec<ChatEvent> {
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
            Some("config_option_update") => self.config_option_update(update),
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

    pub(super) fn parse_message(&mut self, msg: &Value) -> Vec<ChatEvent> {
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

    pub(super) fn permission_request(&mut self, msg: &Value) -> Vec<ChatEvent> {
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

fn model_choice(value: &str, m: &Value) -> Option<ModelChoice> {
    Some(ModelChoice {
        label: non_empty(&m["name"]).unwrap_or(value.to_owned()),
        model: Some(value.to_owned()),
        value: value.to_owned(),
        description: non_empty(&m["description"]),
        effort_levels: Vec::new(),
    })
}

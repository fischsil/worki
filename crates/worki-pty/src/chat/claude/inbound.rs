use super::*;

impl ClaudeProtocol {
    /// Claude Code's answer to one of worki's control requests.
    #[allow(clippy::too_many_lines)]
    pub(super) fn control_response(&mut self, msg: &Value) -> Vec<ChatEvent> {
        let response = &msg["response"];
        let Some(request) = response["request_id"]
            .as_str()
            .and_then(|id| self.asked.remove(id))
        else {
            return Vec::new();
        };
        if response["subtype"] != "success" {
            let error = response["error"].as_str().unwrap_or("the agent refused");
            let what = match request["subtype"].as_str() {
                Some("initialize" | "interrupt") | None => return Vec::new(),
                Some("background_tasks") => "move the command to the background".to_owned(),
                Some("stop_task") => "stop the background job".to_owned(),
                Some("remote_control") if request["enabled"] == true => {
                    self.remote = Remote::default();
                    self.report_remote();
                    "turn on Remote Control".to_owned()
                }
                Some("remote_control") => "turn off Remote Control".to_owned(),
                Some(setting) => format!("change the setting ({setting})"),
            };
            return vec![ChatEvent::Notice {
                text: format!("Couldn't {what}: {error}"),
            }];
        }
        let answer = &response["response"];
        match request["subtype"].as_str() {
            Some("initialize") => {
                let models = answer["models"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|m| ModelChoice {
                        value: m["value"].as_str().unwrap_or_default().to_owned(),
                        model: m["resolvedModel"].as_str().map(str::to_owned),
                        label: m["displayName"].as_str().unwrap_or_default().to_owned(),
                        description: m["description"].as_str().map(str::to_owned),
                        effort_levels: m["supportedEffortLevels"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|l| l.as_str().map(str::to_owned))
                            .collect(),
                    })
                    .filter(|m: &ModelChoice| !m.value.is_empty())
                    .collect::<Vec<_>>();
                for m in models.iter().filter(|m| m.value != "default") {
                    if let Some(id) = &m.model {
                        self.model_names
                            .entry(id.clone())
                            .or_insert(m.label.clone());
                    }
                }
                // Until the first turn says otherwise, the agent runs its default model.
                if self.state.model.is_none() {
                    self.state.model = models
                        .iter()
                        .find(|m| m.value == "default")
                        .and_then(|m| m.model.clone());
                }
                if let Some(mode) = answer["current_permission_mode"].as_str() {
                    self.state.permission_mode = Some(mode.into());
                }
                self.state.account =
                    crate::chat::account(&answer["account"], "subscriptionType", "organization");
                self.report_remote();
                let commands = answer["commands"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|c| {
                        Some(ChatCommand {
                            trigger: format!("/{}", c["name"].as_str()?),
                            description: non_empty(&c["description"]),
                            argument_hint: non_empty(&c["argumentHint"]),
                        })
                    })
                    .collect();
                vec![
                    ChatEvent::Options {
                        models,
                        permission_modes: PERMISSION_MODES.map(String::from).to_vec(),
                    },
                    ChatEvent::Commands { commands },
                    self.session(),
                ]
            }
            Some("set_model") => {
                self.state.model = answer["model"]
                    .as_str()
                    .or(request["model"].as_str())
                    .map(str::to_owned);
                self.changed = true;
                vec![self.session()]
            }
            Some("set_permission_mode") => {
                self.state.permission_mode = request["mode"].as_str().map(str::to_owned);
                self.changed = true;
                vec![self.session()]
            }
            Some("apply_flag_settings") => {
                self.effort = request["settings"]["effortLevel"]
                    .as_str()
                    .map(str::to_owned);
                self.state.effort = self.effort.clone();
                self.changed = true;
                vec![self.session()]
            }
            Some("remote_control") if request["enabled"] == true => {
                self.remote.url = answer["session_url"].as_str().map(str::to_owned);
                self.report_remote();
                Vec::new()
            }
            Some("remote_control") => {
                self.remote = Remote::default();
                self.report_remote();
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    pub(super) fn assistant(&mut self, msg: &Value, parent: Option<String>) -> Vec<ChatEvent> {
        let message = &msg["message"];
        let id = message["id"].as_str().unwrap_or_default();
        let streamed = self
            .streaming
            .get(&parent)
            .filter(|(current, _)| current == id)
            .map(|(_, index)| *index);
        let blocks = message["content"].as_array().cloned().unwrap_or_default();
        blocks
            .iter()
            .enumerate()
            .filter_map(|(i, block)| match block["type"].as_str()? {
                "text" => Some(ChatEvent::Text {
                    id: format!("{id}:{}", streamed.unwrap_or(i as u64)),
                    text: block["text"].as_str().unwrap_or_default().to_owned(),
                    parent: parent.clone(),
                }),
                "tool_use" => Some(ChatEvent::ToolCall {
                    id: block["id"].as_str().unwrap_or_default().to_owned(),
                    name: block["name"].as_str().unwrap_or_default().to_owned(),
                    input: block["input"].clone(),
                    parent: parent.clone(),
                }),
                _ => None,
            })
            .collect()
    }

    pub(super) fn user(&mut self, msg: &Value, parent: Option<String>) -> Vec<ChatEvent> {
        let content = &msg["message"]["content"];
        if let Some(text) = content.as_str() {
            return notice(text, &parent);
        }
        let blocks = content.as_array().cloned().unwrap_or_default();
        blocks
            .iter()
            .flat_map(|block| match block["type"].as_str() {
                Some("tool_result") => vec![tool_result(block, parent.clone())],
                Some("text") => notice(block["text"].as_str().unwrap_or_default(), &parent),
                _ => Vec::new(),
            })
            .collect()
    }

    pub(super) fn stream_event(&mut self, msg: &Value, parent: Option<String>) -> Vec<ChatEvent> {
        let event = &msg["event"];
        match event["type"].as_str() {
            Some("message_start") => {
                let id = event["message"]["id"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                self.streaming.insert(parent, (id, 0));
            }
            Some("content_block_start") => {
                if let Some(current) = self.streaming.get_mut(&parent) {
                    current.1 = event["index"].as_u64().unwrap_or(0);
                }
                if parent.is_none() {
                    let block = &event["content_block"];
                    let (status, tool) = match block["type"].as_str() {
                        Some("thinking" | "redacted_thinking") => ("thinking", None),
                        Some("text") => ("writing", None),
                        Some("tool_use") => ("tool", block["name"].as_str().map(str::to_owned)),
                        _ => return Vec::new(),
                    };
                    return vec![ChatEvent::Status {
                        status: status.into(),
                        tool,
                    }];
                }
            }
            Some("content_block_delta") if event["delta"]["type"] == "text_delta" => {
                let Some((id, _)) = self.streaming.get(&parent) else {
                    return Vec::new();
                };
                return vec![ChatEvent::TextDelta {
                    id: format!("{id}:{}", event["index"].as_u64().unwrap_or(0)),
                    text: event["delta"]["text"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned(),
                    parent,
                }];
            }
            Some("message_delta") if parent.is_none() => {
                let usage = &event["usage"];
                let tokens = [
                    "input_tokens",
                    "cache_creation_input_tokens",
                    "cache_read_input_tokens",
                ]
                .iter()
                .filter_map(|k| usage[*k].as_u64())
                .sum::<u64>();
                if tokens > 0 {
                    self.context_tokens = Some(tokens);
                }
            }
            _ => {}
        }
        Vec::new()
    }

    pub(super) fn result(&mut self, msg: &Value) -> Vec<ChatEvent> {
        let ok = msg["subtype"] == "success" && !msg["is_error"].as_bool().unwrap_or(false);
        let interrupted = msg["terminal_reason"]
            .as_str()
            .is_some_and(|r| r.starts_with("aborted"));
        let model_usage = msg["modelUsage"].as_object().cloned().unwrap_or_default();
        let count = |u: &Value, key: &str| u[key].as_u64().unwrap_or(0);
        let usage: Vec<ModelUsage> = model_usage
            .iter()
            .map(|(model, u)| ModelUsage {
                model: model.clone(),
                input: count(u, "inputTokens"),
                output: count(u, "outputTokens"),
                cache_write: count(u, "cacheCreationInputTokens"),
                cache_write_1h: count(u, "cacheCreationEphemeral1hInputTokens"),
                cache_read: count(u, "cacheReadInputTokens"),
            })
            .collect();
        let window = self
            .state
            .model
            .as_ref()
            .and_then(|m| model_usage.get(m))
            .and_then(|u| u["contextWindow"].as_u64());
        if let Some(window) = window.filter(|w| *w > 0) {
            self.state.context_size = Some(window);
            self.state.context_used = self
                .context_tokens
                .map(|t| (t as f64 / window as f64 * 1000.0).round() / 10.0);
        }
        self.state.cost_usd = msg["total_cost_usd"].as_f64().or(self.state.cost_usd);
        if !usage.is_empty() {
            self.usage = Some(usage);
        }
        self.changed = true;
        let error = (!ok && !interrupted).then(|| {
            msg["errors"]
                .as_array()
                .and_then(|e| e.first())
                .and_then(Value::as_str)
                .or(msg["result"].as_str())
                .unwrap_or("The agent stopped with an error")
                .to_owned()
        });
        vec![ChatEvent::TurnEnded {
            ok,
            interrupted,
            error,
        }]
    }

    pub(super) fn control_request(&mut self, msg: &Value) -> Vec<ChatEvent> {
        let request_id = msg["request_id"].as_str().unwrap_or_default().to_owned();
        let request = &msg["request"];
        if request["subtype"] != "can_use_tool" {
            self.replies.push(
                json!({
                    "type": "control_response",
                    "response": {
                        "subtype": "error",
                        "request_id": request_id,
                        "error": "worki doesn't handle this request",
                    },
                })
                .to_string(),
            );
            return Vec::new();
        }
        let tool = request["tool_name"].as_str().unwrap_or_default().to_owned();
        let input = request["input"].clone();
        let questions = if tool == "AskUserQuestion" {
            serde_json::from_value::<Vec<Question>>(input["questions"].clone()).unwrap_or_default()
        } else {
            Vec::new()
        };
        self.open.insert(request_id.clone(), input.clone());
        vec![ChatEvent::Permission {
            request_id,
            tool,
            input,
            questions,
        }]
    }
}

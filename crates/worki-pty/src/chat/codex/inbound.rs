use super::*;

impl CodexProtocol {
    #[allow(clippy::too_many_lines)]
    pub(super) fn response(&mut self, id: u64, msg: &Value) -> Vec<ChatEvent> {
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
                    .then(|| crate::chat::account(account, "planType", "workspaceName"))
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

    pub(super) fn notification(&mut self, method: &str, params: &Value) -> Vec<ChatEvent> {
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

    pub(super) fn item_started(&mut self, item: &Value) -> Vec<ChatEvent> {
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

    pub(super) fn token_usage(&mut self, usage: &Value) {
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
    pub(super) fn server_request(&mut self, msg: &Value) -> Vec<ChatEvent> {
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

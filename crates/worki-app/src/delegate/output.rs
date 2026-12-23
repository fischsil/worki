//! What a delegated agent prints: its steps while it works, and its final answer.

use serde_json::Value;
use worki_core::launch::ChatAgent;

const STEP_CHARS: usize = 160;

pub(super) struct Output {
    agent: Option<ChatAgent>,
    /// What isn't one of the agent's JSON lines: the whole answer of an agent that prints none.
    plain: String,
    answer: Option<String>,
    error: Option<String>,
    failed: bool,
}

impl Output {
    pub fn new(agent: Option<ChatAgent>) -> Self {
        Self {
            agent,
            plain: String::new(),
            answer: None,
            error: None,
            failed: false,
        }
    }

    /// Takes the next line, and returns what the agent does now if the line says so.
    pub fn read(&mut self, line: &str) -> Option<String> {
        let event = serde_json::from_str::<Value>(line)
            .ok()
            .filter(|event| event["type"].is_string());
        let step = match (self.agent, event) {
            (Some(ChatAgent::Claude), Some(event)) => self.claude(&event),
            (Some(ChatAgent::Codex), Some(event)) => self.codex(&event),
            _ => {
                self.plain.push_str(line);
                None
            }
        }?;
        let line = step.lines().map(str::trim).find(|l| !l.is_empty())?;
        Some(line.chars().take(STEP_CHARS).collect())
    }

    pub fn answer(&self) -> &str {
        self.answer.as_deref().unwrap_or(&self.plain)
    }

    pub fn error(&self) -> &str {
        self.error.as_deref().unwrap_or_default()
    }

    pub fn failed(&self) -> bool {
        self.failed
    }

    fn claude(&mut self, event: &Value) -> Option<String> {
        match event["type"].as_str()? {
            "assistant" => {
                let block = event["message"]["content"].as_array()?.last()?;
                match block["type"].as_str()? {
                    "tool_use" => Some(tool_step(block["name"].as_str()?, &block["input"])),
                    "text" => text(&block["text"]),
                    _ => None,
                }
            }
            "result" => {
                self.failed = event["is_error"] == true;
                let result = text(&event["result"]);
                if self.failed {
                    self.error = result.or_else(|| text(&event["errors"][0]));
                } else {
                    self.answer = result.or(self.answer.take());
                }
                None
            }
            _ => None,
        }
    }

    fn codex(&mut self, event: &Value) -> Option<String> {
        let item = &event["item"];
        match (event["type"].as_str()?, item["type"].as_str()) {
            ("item.completed", Some("agent_message")) => {
                self.answer = text(&item["text"]);
                self.answer.clone()
            }
            ("item.started", Some("command_execution")) => {
                let command = item["command"].as_str()?;
                let command = command.split_once(" -lc ").map_or(command, |(_, c)| c);
                Some(format!("Bash {}", command.trim_matches(['\'', '"'])))
            }
            ("item.started", Some("mcp_tool_call")) => Some(format!(
                "{}.{}",
                item["server"].as_str()?,
                item["tool"].as_str()?
            )),
            ("item.started" | "item.completed", Some("file_change")) => {
                Some(tool_step("Edit", &item["changes"][0]))
            }
            ("item.started" | "item.completed", Some("web_search")) => {
                Some(tool_step("WebSearch", item))
            }
            // Codex also reports errors it recovers from, such as a lost connection.
            ("error", _) => {
                self.error = text(&event["message"]);
                None
            }
            ("turn.failed", _) => {
                self.failed = true;
                self.error = text(&event["error"]["message"]).or(self.error.take());
                None
            }
            _ => None,
        }
    }
}

fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

fn tool_step(name: &str, input: &Value) -> String {
    let detail = [
        "description",
        "command",
        "file_path",
        "path",
        "pattern",
        "query",
        "url",
    ]
    .iter()
    .find_map(|key| input[*key].as_str());
    match detail {
        Some(detail) => format!("{name} {detail}"),
        None => name.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(agent: ChatAgent, lines: &[&str]) -> (Output, Vec<String>) {
        let mut output = Output::new(Some(agent));
        let steps = lines
            .iter()
            .filter_map(|l| output.read(&format!("{l}\n")))
            .collect();
        (output, steps)
    }

    #[test]
    fn reads_claudes_steps_and_answer() {
        let (output, steps) = read(
            ChatAgent::Claude,
            &[
                "a login shell's greeting",
                r#"{"type":"system","subtype":"init"}"#,
                r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t","name":"Bash","input":{"command":"ls","description":"List files"}}]}}"#,
                r#"{"type":"assistant","message":{"content":[{"type":"thinking","thinking":""}]}}"#,
                r#"{"type":"assistant","message":{"content":[{"type":"text","text":"\nDone.\nTwo files."}]}}"#,
                r#"{"type":"result","subtype":"success","is_error":false,"result":"Done.\nTwo files."}"#,
            ],
        );
        assert_eq!(steps, ["Bash List files", "Done."]);
        assert_eq!(output.answer(), "Done.\nTwo files.");
        assert!(!output.failed());

        let (output, _) = read(
            ChatAgent::Claude,
            &[r#"{"type":"result","subtype":"success","is_error":true,"result":"No such model"}"#],
        );
        assert!(output.failed());
        assert_eq!(output.error(), "No such model");
        assert_eq!(output.answer(), "");
    }

    #[test]
    fn reads_codexs_steps_and_last_message() {
        let (output, steps) = read(
            ChatAgent::Codex,
            &[
                r#"{"type":"turn.started"}"#,
                r#"{"type":"item.completed","item":{"id":"item_0","type":"agent_message","text":"I’ll run `ls`."}}"#,
                r#"{"type":"item.started","item":{"id":"item_1","type":"command_execution","command":"/bin/bash -lc 'ls -a'","status":"in_progress"}}"#,
                r#"{"type":"error","message":"Reconnecting... 1/5"}"#,
                r#"{"type":"item.completed","item":{"id":"item_1","type":"command_execution","command":"/bin/bash -lc 'ls -a'","exit_code":0}}"#,
                r#"{"type":"item.completed","item":{"id":"item_2","type":"agent_message","text":"Done."}}"#,
                r#"{"type":"turn.completed","usage":{}}"#,
            ],
        );
        assert_eq!(steps, ["I’ll run `ls`.", "Bash ls -a", "Done."]);
        assert_eq!(output.answer(), "Done.");
        assert!(!output.failed());

        let (output, _) = read(
            ChatAgent::Codex,
            &[
                r#"{"type":"error","message":"The model is not supported."}"#,
                r#"{"type":"turn.failed","error":{"message":"The model is not supported."}}"#,
            ],
        );
        assert!(output.failed());
        assert_eq!(output.error(), "The model is not supported.");
    }

    #[test]
    fn other_agents_print_their_answer() {
        let (output, steps) = read(ChatAgent::Antigravity, &["{\"type\":\"a\"}", "Done."]);
        assert!(steps.is_empty());
        assert_eq!(output.answer(), "{\"type\":\"a\"}\nDone.\n");
    }
}

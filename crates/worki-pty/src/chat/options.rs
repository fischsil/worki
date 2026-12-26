use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde::Serialize;

use super::{ChatEvent, ChatProtocol, ModelChoice};

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AgentOptions {
    pub models: Vec<ModelChoice>,
    pub permission_modes: Vec<String>,
}

/// Starts the agent only to ask what it offers, and stops it. Also returns the agent's own id for
/// the conversation it opened, if any.
pub fn read_options(
    command: &mut Command,
    protocol: &mut dyn ChatProtocol,
    timeout: Duration,
) -> Result<(AgentOptions, Option<String>)> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let options = ask(&mut child, protocol, timeout);
    child.kill().ok();
    child.wait().ok();
    options
}

fn ask(
    child: &mut Child,
    protocol: &mut dyn ChatProtocol,
    timeout: Duration,
) -> Result<(AgentOptions, Option<String>)> {
    let mut stdin = child.stdin.take().context("stdin")?;
    let stdout = child.stdout.take().context("stdout")?;
    let (send, lines) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if send.send(line).is_err() {
                break;
            }
        }
    });
    let deadline = Instant::now() + timeout;
    let mut conversation = None;
    let mut replies = protocol.start();
    loop {
        for line in replies {
            writeln!(stdin, "{line}")?;
        }
        stdin.flush()?;
        let line = lines
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .context("the agent didn't say which models it has")?;
        let events = protocol.parse(&line);
        conversation = protocol
            .take_state()
            .and_then(|s| s.conversation)
            .or(conversation);
        for event in events {
            if let ChatEvent::Options {
                models,
                permission_modes,
            } = event
            {
                let options = AgentOptions {
                    models,
                    permission_modes,
                };
                return Ok((options, conversation));
            }
        }
        replies = protocol.take_replies();
    }
}

#[cfg(test)]
mod tests {
    use worki_isolation::os::sh_c;

    use super::*;
    use crate::chat::{AcpAgent, AcpProtocol};

    const AGENT: &str = r#"read -r _
echo '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1}}'
read -r _
echo '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"s-1","models":{"availableModels":[{"modelId":"a/b","name":"B"}]}}}'
read -r _"#;

    #[test]
    fn asks_an_agent_for_its_models() {
        let mut protocol = AcpProtocol::new(AcpAgent::OpenCode, "/w");
        let (options, conversation) =
            read_options(&mut sh_c(AGENT), &mut protocol, Duration::from_secs(20)).unwrap();
        assert_eq!(options.models[0].value, "a/b");
        assert_eq!(options.models[0].label, "B");
        assert_eq!(conversation.as_deref(), Some("s-1"));
    }

    #[test]
    fn fails_when_the_agent_stops_first() {
        let mut protocol = AcpProtocol::new(AcpAgent::OpenCode, "/w");
        let mut command = sh_c("read -r _");
        assert!(read_options(&mut command, &mut protocol, Duration::from_secs(20)).is_err());
    }
}

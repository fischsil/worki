//! worki's MCP server for one agent session, reached through the link worki keeps open into the
//! session's environment (`worki_core::launch::mcp_link_command`): every line the link prints
//! is a JSON-RPC message from the agent's MCP client, every line written to it goes back.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};

use crate::lock;

pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

pub struct ToolOutcome {
    pub text: String,
    pub is_error: bool,
}

impl ToolOutcome {
    pub fn ok(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            is_error: false,
        }
    }

    pub fn error(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            is_error: true,
        }
    }
}

/// Set when the caller no longer wants a call's result: it cancelled it, or its session ended.
#[derive(Clone, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// A running tool call, as far as the tool needs to know its caller.
pub struct Call {
    pub cancel: Cancel,
    /// The id the caller's conversation has for this call, from the agents that pass it on.
    pub tool_call_id: Option<String>,
    progress_token: Value,
    progress_sent: AtomicU64,
    send: Reply,
}

impl Call {
    fn new(params: &Value, cancel: Cancel, send: Reply) -> Self {
        let meta = &params["_meta"];
        Self {
            cancel,
            tool_call_id: meta["claudecode/toolUseId"]
                .as_str()
                .or(meta["callId"].as_str())
                .map(str::to_owned),
            progress_token: meta["progressToken"].clone(),
            progress_sent: AtomicU64::new(0),
            send,
        }
    }

    /// Tells the caller's MCP client what the call is doing, if it asked to know.
    pub fn progress(&self, message: &str) {
        if self.progress_token.is_null() {
            return;
        }
        (self.send)(
            json!({ "jsonrpc": "2.0", "method": "notifications/progress", "params": {
                "progressToken": self.progress_token,
                "progress": self.progress_sent.fetch_add(1, Ordering::SeqCst) + 1,
                "message": message,
            }}),
        );
    }
}

/// The tools of one session. Calls may block for as long as they run.
pub trait Tools: Send + Sync {
    fn list(&self) -> Vec<ToolSpec>;
    fn call(&self, name: &str, args: Value, call: &Call) -> ToolOutcome;
}

type Reply = Arc<dyn Fn(Value) + Send + Sync>;

/// Answers one MCP client. Each tool call runs on its own thread.
pub struct Server {
    tools: Arc<dyn Tools>,
    calls: Arc<Mutex<HashMap<String, Cancel>>>,
}

impl Server {
    pub fn new(tools: Arc<dyn Tools>) -> Self {
        Self {
            tools,
            calls: Default::default(),
        }
    }

    pub fn handle(&self, line: &str, send: Reply) {
        let Ok(msg) = serde_json::from_str::<Value>(line) else {
            return;
        };
        let id = msg.get("id").cloned();
        let params = &msg["params"];
        let result = match msg["method"].as_str() {
            Some("initialize") => json!({
                "protocolVersion": params["protocolVersion"].as_str().unwrap_or("2025-06-18"),
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "worki", "version": env!("CARGO_PKG_VERSION") },
            }),
            Some("ping") => json!({}),
            Some("tools/list") => json!({ "tools": self.tools.list().iter().map(|t| json!({
                "name": t.name,
                "description": t.description,
                "inputSchema": t.input_schema,
            })).collect::<Vec<_>>() }),
            Some("tools/call") => {
                if let Some(id) = id {
                    self.call(id, params, send);
                }
                return;
            }
            Some("notifications/cancelled") => {
                if let Some(cancel) = lock(&self.calls).get(&params["requestId"].to_string()) {
                    cancel.cancel();
                }
                return;
            }
            Some(method) if id.is_some() => {
                send(json!({ "jsonrpc": "2.0", "id": id, "error": {
                    "code": -32601, "message": format!("worki has no method {method}"),
                }}));
                return;
            }
            _ => return,
        };
        if let Some(id) = id {
            send(json!({ "jsonrpc": "2.0", "id": id, "result": result }));
        }
    }

    fn call(&self, id: Value, params: &Value, send: Reply) {
        let key = id.to_string();
        let cancel = Cancel::default();
        lock(&self.calls).insert(key.clone(), cancel.clone());
        let (tools, calls) = (self.tools.clone(), self.calls.clone());
        let name = params["name"].as_str().unwrap_or_default().to_owned();
        let args = params["arguments"].clone();
        let call = Call::new(params, cancel, send.clone());
        std::thread::spawn(move || {
            let outcome = tools.call(&name, args, &call);
            lock(&calls).remove(&key);
            send(json!({ "jsonrpc": "2.0", "id": id, "result": {
                "content": [{ "type": "text", "text": outcome.text }],
                "isError": outcome.is_error,
            }}));
        });
    }

    pub fn cancel_all(&self) {
        for cancel in lock(&self.calls).values() {
            cancel.cancel();
        }
    }
}

/// A running link with the server answering on it. Dropping it ends the link and cancels the
/// calls still running.
pub struct McpLink {
    child: Mutex<Child>,
    stdin: Arc<Mutex<Option<ChildStdin>>>,
    server: Arc<Server>,
}

impl McpLink {
    /// Starts the link and returns once it has made the pipes, so the agent finds them.
    pub fn start(mut command: Command, tools: Arc<dyn Tools>, wait: Duration) -> Result<Self> {
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = command.spawn().context("starting worki's MCP link")?;
        let stdin = Arc::new(Mutex::new(child.stdin.take()));
        let mut stdout = BufReader::new(child.stdout.take().expect("piped stdout"));

        let (ready, is_ready) = mpsc::channel();
        let server = Arc::new(Server::new(tools));
        let (reader_server, writer) = (server.clone(), stdin.clone());
        std::thread::spawn(move || {
            let mut first = String::new();
            let started = stdout.read_line(&mut first).is_ok() && first.trim() == "ready";
            ready.send(started).ok();
            if !started {
                return;
            }
            let send: Reply = Arc::new(move |msg: Value| {
                if let Some(stdin) = lock(&writer).as_mut() {
                    writeln!(stdin, "{msg}").and_then(|_| stdin.flush()).ok();
                }
            });
            for line in stdout.lines() {
                let Ok(line) = line else { break };
                reader_server.handle(&line, send.clone());
            }
            reader_server.cancel_all();
        });

        let link = Self {
            child: Mutex::new(child),
            stdin,
            server,
        };
        match is_ready.recv_timeout(wait) {
            Ok(true) => Ok(link),
            Ok(false) => bail!("worki's MCP link stopped before it was ready"),
            Err(_) => Err(anyhow!("worki's MCP link wasn't ready in time")),
        }
    }
}

impl Drop for McpLink {
    fn drop(&mut self) {
        self.server.cancel_all();
        lock(&self.stdin).take();
        let mut child = lock(&self.child);
        for _ in 0..30 {
            if !matches!(child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        child.kill().ok();
        child.wait().ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Echo;

    impl Tools for Echo {
        fn list(&self) -> Vec<ToolSpec> {
            vec![ToolSpec {
                name: "echo".into(),
                description: "Says it back".into(),
                input_schema: json!({ "type": "object" }),
            }]
        }

        fn call(&self, name: &str, args: Value, call: &Call) -> ToolOutcome {
            if args["report"] == true {
                call.progress("one");
                call.progress("two");
                return ToolOutcome::ok(call.tool_call_id.clone().unwrap_or_default());
            }
            if args["wait"] == true {
                while !call.cancel.is_cancelled() {
                    std::thread::sleep(Duration::from_millis(10));
                }
                return ToolOutcome::error("cancelled");
            }
            ToolOutcome::ok(format!("{name}: {}", args["text"]))
        }
    }

    fn collect() -> (Reply, mpsc::Receiver<Value>) {
        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        (
            Arc::new(move |v| {
                lock(&tx).send(v).ok();
            }),
            rx,
        )
    }

    fn recv(rx: &mpsc::Receiver<Value>) -> Value {
        rx.recv_timeout(Duration::from_secs(5)).unwrap()
    }

    #[test]
    fn answers_initialize_list_and_calls_any_time() {
        let server = Server::new(Arc::new(Echo));
        let (send, rx) = collect();
        for _ in 0..2 {
            server.handle(
                r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#,
                send.clone(),
            );
            let init = recv(&rx);
            assert_eq!(init["id"], 1);
            assert_eq!(init["result"]["protocolVersion"], "2025-03-26");
            assert_eq!(init["result"]["serverInfo"]["name"], "worki");
        }
        server.handle(
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            send.clone(),
        );
        server.handle(
            r#"{"jsonrpc":"2.0","id":"l","method":"tools/list"}"#,
            send.clone(),
        );
        assert_eq!(
            recv(&rx)["result"]["tools"][0]["inputSchema"]["type"],
            "object"
        );
        server.handle(
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"echo","arguments":{"text":"hi"}}}"#,
            send.clone(),
        );
        let call = recv(&rx);
        assert_eq!(call["result"]["content"][0]["text"], "echo: \"hi\"");
        assert_eq!(call["result"]["isError"], false);
        server.handle(
            r#"{"jsonrpc":"2.0","id":3,"method":"resources/list"}"#,
            send,
        );
        assert_eq!(recv(&rx)["error"]["code"], -32601);
    }

    #[test]
    fn reports_progress_before_the_result_to_callers_that_ask() {
        let server = Server::new(Arc::new(Echo));
        let (send, rx) = collect();
        server.handle(
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"echo","arguments":{"report":true},"_meta":{"claudecode/toolUseId":"toolu_1","progressToken":2}}}"#,
            send.clone(),
        );
        for (progress, message) in [(1, "one"), (2, "two")] {
            let sent = recv(&rx);
            assert_eq!(sent["method"], "notifications/progress");
            assert_eq!(
                sent["params"],
                json!({ "progressToken": 2, "progress": progress, "message": message })
            );
        }
        assert_eq!(recv(&rx)["result"]["content"][0]["text"], "toolu_1");

        server.handle(
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"echo","arguments":{"report":true},"_meta":{"callId":"exec-1"}}}"#,
            send,
        );
        assert_eq!(recv(&rx)["result"]["content"][0]["text"], "exec-1");
    }

    #[test]
    fn a_cancelled_call_stops() {
        let server = Server::new(Arc::new(Echo));
        let (send, rx) = collect();
        server.handle(
            r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"echo","arguments":{"wait":true}}}"#,
            send.clone(),
        );
        server.handle(
            r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":7}}"#,
            send,
        );
        let call = recv(&rx);
        assert_eq!(call["id"], 7);
        assert_eq!(call["result"]["isError"], true);
    }

    #[test]
    fn the_link_serves_lines_and_ending_it_cancels_calls() {
        let script = "echo ready; while IFS= read -r l; do echo \"$l\"; done";
        let sh = worki_isolation::os::sh_c;
        let link = McpLink::start(sh(script), Arc::new(Echo), Duration::from_secs(5)).unwrap();
        drop(link);

        let broken = sh("exit 1");
        assert!(McpLink::start(broken, Arc::new(Echo), Duration::from_secs(5)).is_err());
    }
}

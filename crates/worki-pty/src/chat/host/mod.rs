//! Running chat sessions in the [`SessionHost`]: the agent process, its history and activity.

use std::collections::{HashSet, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};

use super::journal::{same_start, Call, Journal};
use super::{
    Attachment, ChatEvent, ChatProtocol, ChatSetting, OpenRequest, PermissionAnswer, StateUpdate,
    TurnOutcome,
};
use crate::activity::{Doing, Tracker};
use crate::{
    lock, now_ms, refresh, Activity, AgentState, Io, OnChange, Output, Session, SessionHost,
    SessionInfo, SessionKind, SessionMap, SessionState, REPLAY_BYTES,
};

mod pump;
#[cfg(test)]
mod tests;

use pump::*;

/// Lines of a chat agent's stderr kept to explain why it stopped.
const STDERR_LINES: usize = 20;
/// How long a chat agent gets to finish after its input closes before it's killed.
const STOP_GRACE: Duration = Duration::from_secs(3);

/// Called with an agent's own conversation id, to record it.
pub type OnConversation = Box<dyn Fn(&str) + Send + Sync>;

/// A chat session: the agent process and the [`ChatProtocol`] that talks to it.
pub struct ChatSpec {
    pub id: String,
    pub worktree_path: PathBuf,
    pub profile_id: Option<String>,
    pub title: String,
    pub program: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub clear_env: bool,
    pub run_as: Option<String>,
    pub cwd: Option<PathBuf>,
    pub protocol: Box<dyn ChatProtocol>,
    /// What the agent saved of the conversation it continues, read by [`ChatProtocol::history`].
    pub transcript: Option<String>,
    /// Set when the agent keeps running after the program worki starts ends: that program only
    /// relays the agent's input, and its output from the start after a `worki-chat-size <bytes>`
    /// line. worki records here what it asks of the agent.
    pub journal: Option<PathBuf>,
    /// Attaches to an agent that kept running instead of starting one: the protocol replays the
    /// journal against the agent's output to catch up.
    pub reattach: bool,
    /// Called with the agent's own conversation id once it reports one (see
    /// [`StateUpdate::conversation`]), so it can be recorded for continuing the chat.
    pub on_conversation: Option<OnConversation>,
}

pub(crate) struct Chat {
    stdin: Mutex<Option<ChildStdin>>,
    child: Mutex<Child>,
    protocol: Mutex<Box<dyn ChatProtocol>>,
    turn: Mutex<Turn>,
    stderr: Mutex<VecDeque<String>>,
    /// Images sent in the conversation, as data URLs; events name them by index.
    images: Mutex<Vec<String>>,
    on_conversation: Option<OnConversation>,
    conversation: Mutex<Option<String>>,
    journal: Option<Mutex<Journal>>,
    /// Bytes of the agent's output parsed so far. Changes only under the protocol lock.
    read: AtomicU64,
    caught_up: AtomicBool,
}

/// Where a chat's conversation stands, for its activity.
#[derive(Default)]
struct Turn {
    working: bool,
    ended: u32,
    /// Open permission requests and what they ask, oldest first.
    pending: Vec<(OpenRequest, String)>,
    /// Subagents and other jobs the agent still runs after its turn ended.
    background: usize,
    /// A message was sent in this session, so what follows isn't a resumed chat's history.
    live: bool,
    /// The last text the agent finished in this turn.
    text: String,
    outcome: Option<TurnOutcome>,
}

impl Turn {
    fn apply(&mut self, event: &ChatEvent) {
        match event {
            ChatEvent::User { id, .. } => {
                self.working = true;
                self.live |= id.is_some();
            }
            ChatEvent::UserRead { .. } => self.working = true,
            ChatEvent::Text {
                text, parent: None, ..
            } if self.live => self.text.clone_from(text),
            ChatEvent::Permission {
                request_id,
                tool,
                input,
                questions,
            } => {
                let ask = questions
                    .first()
                    .map(|q| q.question.clone())
                    .unwrap_or_else(|| format!("Allow {tool}?"));
                let subject = input["command"].as_str().or(input["file_path"].as_str());
                let request = OpenRequest {
                    id: request_id.clone(),
                    tool: tool.clone(),
                    subject: subject.map(str::to_owned),
                    questions: !questions.is_empty(),
                };
                self.pending.push((request, ask));
            }
            ChatEvent::PermissionResolved { request_id, .. } => {
                self.pending
                    .retain(|(request, _)| request.id != *request_id);
            }
            ChatEvent::BackgroundTasks { tasks } => self.background = tasks.len(),
            ChatEvent::TurnEnded {
                ok,
                interrupted,
                error,
            } => {
                self.working = false;
                self.ended += 1;
                if self.live {
                    self.outcome = Some(TurnOutcome {
                        ok: *ok,
                        interrupted: *interrupted,
                        error: error.clone(),
                        text: std::mem::take(&mut self.text),
                    });
                }
                self.pending.clear();
            }
            ChatEvent::Exited { .. } => {
                self.working = false;
                self.background = 0;
                self.pending.clear();
            }
            _ => {}
        }
    }

    fn activity(&self) -> Doing {
        let first = self.pending.first();
        let activity = match first {
            Some(_) => Activity::Waiting,
            None if self.working || self.background > 0 => Activity::Working,
            None => Activity::Idle,
        };
        Doing {
            activity,
            attention: first.map(|(_, ask)| ask.clone()),
            turns_ended: self.ended,
            outcome: self.outcome.clone(),
            request: first.map(|(request, _)| request.clone()),
        }
    }
}

impl Chat {
    fn send(&self, lines: &[String]) -> Result<()> {
        let mut stdin = lock(&self.stdin);
        let stdin = stdin
            .as_mut()
            .ok_or_else(|| anyhow!("the agent has stopped"))?;
        for line in lines {
            stdin.write_all(line.as_bytes())?;
            stdin.write_all(b"\n")?;
        }
        stdin.flush()?;
        Ok(())
    }

    pub(crate) fn activity(&self) -> Doing {
        lock(&self.turn).activity()
    }

    /// Closes the agent's input so it can finish on its own, and kills it if it hasn't after a
    /// moment. Killing right away would only stop the program worki started, which inside a
    /// container is `docker exec` or `sbx exec`, not the agent.
    pub(crate) fn stop(self: &Arc<Self>) {
        lock(&self.stdin).take();
        if self.journal.is_some() {
            lock(&self.child).kill().ok();
            return;
        }
        let chat = self.clone();
        std::thread::spawn(move || {
            let deadline = Instant::now() + STOP_GRACE;
            while Instant::now() < deadline {
                if !matches!(lock(&chat.child).try_wait(), Ok(None)) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            lock(&chat.child).kill().ok();
        });
    }
}

impl SessionHost {
    /// Starts an agent that worki talks to over its JSON protocol instead of a terminal. Its
    /// output, attached like a terminal's, is one [`ChatEvent`] as JSON per line.
    #[allow(clippy::too_many_lines)]
    pub fn spawn_chat(&self, spec: ChatSpec) -> Result<SessionInfo> {
        let mut protocol = spec.protocol;
        let (journal, catch_up, history, start) = match (spec.journal, spec.reattach) {
            (Some(path), true) => {
                let (journal, recorded) = Journal::open(&path)?;
                let history = history(protocol.as_mut(), recorded.transcript.as_deref());
                let start = protocol.start();
                if !same_start(&recorded.start, &start) {
                    bail!("the chat's agent was started differently; worki can't catch up with it");
                }
                let catch_up = Replay {
                    calls: recorded.calls,
                    replied: recorded.replied,
                };
                (Some(journal), catch_up, history, None)
            }
            (None, true) => bail!("worki has no record of this chat to attach to"),
            (path, false) => {
                let history = history(protocol.as_mut(), spec.transcript.as_deref());
                let start = protocol.start();
                let journal = path
                    .map(|path| Journal::create(&path, spec.transcript.as_deref(), &start))
                    .transpose()?;
                (journal, Replay::default(), history, Some(start))
            }
        };
        let keeps_running = journal.is_some();

        let mut cmd = worki_isolation::os::command(&spec.program, &spec.args);
        cmd.current_dir(spec.cwd.as_ref().unwrap_or(&spec.worktree_path))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if spec.clear_env {
            cmd.env_clear();
        }
        cmd.envs(spec.env.iter().map(|(k, v)| (k, v)));
        let mut child = cmd
            .spawn()
            .with_context(|| format!("spawn {}", spec.program))?;
        let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
            child.kill().ok();
            return Err(anyhow!("couldn't read the agent's output"));
        };
        let stdin = child.stdin.take();

        let now = now_ms();
        let info = SessionInfo {
            id: spec.id,
            kind: SessionKind::Chat,
            worktree_path: spec.worktree_path,
            profile_id: spec.profile_id,
            title: spec.title,
            run_as: spec.run_as,
            resumable: keeps_running,
            panel: false,
            state: SessionState::Running,
            activity: Activity::Idle,
            attention: None,
            request: None,
            turns_ended: 0,
            outcome: None,
            usage: Vec::new(),
            agent: AgentState::default(),
            account: None,
            size: None,
            created_at: now,
            state_since: now,
        };
        let mut images = Vec::new();
        let mut history = history;
        keep_images(&mut images, &mut history);
        let mut replay = VecDeque::new();
        push_lines(&mut replay, &event_lines(&history), REPLAY_BYTES);
        let chat = Arc::new(Chat {
            stdin: Mutex::new(stdin),
            child: Mutex::new(child),
            protocol: Mutex::new(protocol),
            turn: Mutex::default(),
            stderr: Mutex::default(),
            images: Mutex::new(images),
            on_conversation: spec.on_conversation,
            conversation: Mutex::default(),
            journal: journal.map(Mutex::new),
            read: AtomicU64::new(0),
            caught_up: AtomicBool::new(!keeps_running),
        });
        if let Some(start) = start {
            if let Err(e) = chat.send(&start) {
                lock(&chat.child).kill().ok();
                return Err(e.context("starting the agent"));
            }
        }
        let session = Arc::new(Session {
            info: Mutex::new(info.clone()),
            tracker: Mutex::new(Tracker::default()),
            output: Mutex::new(Output {
                replay,
                sinks: Vec::new(),
            }),
            io: Io::Chat(chat.clone()),
        });
        lock(&self.sessions).insert(info.id.clone(), session.clone());

        let short = &info.id[..8.min(info.id.len())];
        let (reader_session, on_change) = (session.clone(), self.on_change.clone());
        std::thread::Builder::new()
            .name(format!("chat-read-{short}"))
            .spawn(move || pump_chat(stdout, &reader_session, &on_change, catch_up))?;

        let stderr_chat = chat.clone();
        std::thread::Builder::new()
            .name(format!("chat-err-{short}"))
            .spawn(move || {
                for line in BufReader::new(stderr).lines().map_while(|l| l.ok()) {
                    let mut lines = lock(&stderr_chat.stderr);
                    lines.push_back(line);
                    if lines.len() > STDERR_LINES {
                        lines.pop_front();
                    }
                }
            })?;

        let (on_change, sessions) = (self.on_change.clone(), self.sessions.clone());
        std::thread::Builder::new()
            .name(format!("chat-wait-{short}"))
            .spawn(move || wait_chat(&session, &sessions, &on_change))?;

        (self.on_change)(&info);
        Ok(info)
    }

    /// Sends the user's message, with anything attached, to a chat session.
    pub fn send_message(&self, id: &str, text: &str, attachments: &[Attachment]) -> Result<()> {
        self.call(
            id,
            Call::Message {
                id: uuid::Uuid::new_v4().to_string(),
                text: text.into(),
                attachments: attachments.to_vec(),
            },
        )
    }

    /// Stops jobs the chat agent runs in the background; a `BackgroundTasks` event then lists the
    /// jobs left.
    pub fn stop_tasks(&self, id: &str, task_ids: &[String]) -> Result<()> {
        self.call(
            id,
            Call::StopTasks {
                task_ids: task_ids.to_vec(),
            },
        )
    }

    /// Moves the chat agent's foreground commands to the background; they keep running and
    /// the agent reads its queued messages.
    pub fn background(&self, id: &str) -> Result<()> {
        self.call(id, Call::Background)
    }

    /// Answers a chat agent's permission request or questions.
    pub fn answer_permission(
        &self,
        id: &str,
        request_id: &str,
        answer: &PermissionAnswer,
    ) -> Result<()> {
        self.call(
            id,
            Call::Answer {
                request_id: request_id.into(),
                answer: answer.clone(),
            },
        )
    }

    /// Switches a chat agent's model, permission mode or effort; the agent confirms it with a
    /// `Session` event.
    pub fn change_setting(&self, id: &str, setting: &ChatSetting) -> Result<()> {
        self.call(
            id,
            Call::Set {
                setting: setting.clone(),
            },
        )
    }

    /// An image sent in chat session `id`, as a data URL.
    pub fn chat_image(&self, id: &str, image: usize) -> Result<String> {
        let session = self.get(id)?;
        let chat = session.io.chat().context("not a chat session")?;
        let url = lock(&chat.images).get(image).cloned();
        url.context("the image is gone")
    }

    /// Shows what the running tool call `tool_call` of chat session `id` does now.
    pub fn tool_progress(&self, id: &str, tool_call: &str, text: &str) -> Result<()> {
        let session = self.get(id)?;
        session.io.chat().context("not a chat session")?;
        let event = ChatEvent::ToolProgress {
            id: tool_call.into(),
            text: text.into(),
        };
        emit(&session, &self.on_change, vec![event]);
        Ok(())
    }

    /// Stops what a chat agent is doing; it waits for the next message afterwards.
    pub fn interrupt(&self, id: &str) -> Result<()> {
        self.call(id, Call::Interrupt)
    }

    fn call(&self, id: &str, call: Call) -> Result<()> {
        let session = self.get(id)?;
        let chat = session.io.chat().context("not a chat session")?;
        if !chat.caught_up.load(Ordering::SeqCst) {
            bail!("worki is still catching up with the agent; try again in a moment");
        }
        let lines = perform(&session, &self.on_change, &call, true)?;
        chat.send(&lines)
    }
}

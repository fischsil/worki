//! Running chat sessions in the [`SessionHost`]: the agent process, its history and activity.

use std::collections::{HashSet, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, bail, Context, Result};

use super::journal::{same_start, Call, Journal};
use super::{Attachment, ChatEvent, ChatProtocol, ChatSetting, PermissionAnswer, StateUpdate};
use crate::activity::Tracker;
use crate::{
    lock, refresh, Activity, AgentState, Io, OnChange, Output, Session, SessionHost, SessionInfo,
    SessionKind, SessionMap, SessionState, REPLAY_BYTES,
};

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
    pending: Vec<(String, String)>,
    /// Subagents and other jobs the agent still runs after its turn ended.
    background: usize,
}

impl Turn {
    fn apply(&mut self, event: &ChatEvent) {
        match event {
            ChatEvent::User { .. } | ChatEvent::UserRead { .. } => self.working = true,
            ChatEvent::Permission {
                request_id,
                tool,
                questions,
                ..
            } => {
                let ask = questions
                    .first()
                    .map(|q| q.question.clone())
                    .unwrap_or_else(|| format!("Allow {tool}?"));
                self.pending.push((request_id.clone(), ask));
            }
            ChatEvent::PermissionResolved { request_id, .. } => {
                self.pending.retain(|(id, _)| id != request_id);
            }
            ChatEvent::BackgroundTasks { tasks } => self.background = tasks.len(),
            ChatEvent::TurnEnded { .. } => {
                self.working = false;
                self.ended += 1;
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

    fn activity(&self) -> (Activity, Option<String>, u32) {
        match self.pending.first() {
            Some((_, ask)) => (Activity::Waiting, Some(ask.clone()), self.ended),
            None if self.working || self.background > 0 => (Activity::Working, None, self.ended),
            None => (Activity::Idle, None, self.ended),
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

    /// What the agent is doing, what it asks while it waits, and how many turns it finished.
    pub(crate) fn activity(&self) -> (Activity, Option<String>, u32) {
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
            turns_ended: 0,
            usage: Vec::new(),
            agent: AgentState::default(),
            account: None,
            size: None,
            created_at: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0),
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

/// Asks the chat's protocol for the lines `call` sends to the agent and shows what it changes in
/// the conversation. A `live` call is journaled; a replayed one already was.
fn perform(
    session: &Session,
    on_change: &OnChange,
    call: &Call,
    live: bool,
) -> Result<Vec<String>> {
    let chat = session.io.chat().context("not a chat session")?;
    let (lines, shown, state) = {
        let mut protocol = lock(&chat.protocol);
        let (lines, shown) = match call {
            Call::Message {
                id,
                text,
                attachments,
            } => (
                protocol.message(id, text, attachments),
                Some(ChatEvent::User {
                    id: Some(id.clone()),
                    text: text.clone(),
                    attachments: attachments.iter().map(Attachment::sent).collect(),
                }),
            ),
            // Shown before it's sent, so the agent's reply can't come before it in the history.
            Call::Answer { request_id, answer } => (
                protocol
                    .answer(request_id, answer)
                    .ok_or_else(|| anyhow!("the agent isn't waiting for {request_id} anymore"))?,
                Some(ChatEvent::PermissionResolved {
                    request_id: request_id.clone(),
                    allowed: !matches!(answer, PermissionAnswer::Deny { .. }),
                    elsewhere: false,
                }),
            ),
            Call::Interrupt => (protocol.interrupt(), None),
            Call::Background => (
                protocol
                    .background()
                    .ok_or_else(|| anyhow!("this agent can't move commands to the background"))?,
                None,
            ),
            Call::StopTasks { task_ids } => {
                let mut lines = Vec::new();
                for task_id in task_ids {
                    lines.extend(
                        protocol
                            .stop_task(task_id)
                            .ok_or_else(|| anyhow!("this agent can't stop background jobs"))?,
                    );
                }
                (lines, None)
            }
            Call::Set { setting } => (
                protocol
                    .set(setting)
                    .ok_or_else(|| anyhow!("this agent can't change that setting"))?,
                None,
            ),
        };
        if let (true, Some(journal)) = (live, &chat.journal) {
            lock(journal).call(chat.read.load(Ordering::SeqCst), call)?;
        }
        match shown {
            Some(event) => (lines, vec![event], None),
            None => (lines, protocol.take_events(), protocol.take_state()),
        }
    };
    if let Some(update) = state {
        apply_state(session, on_change, update);
    }
    emit(session, on_change, shown);
    Ok(lines)
}

/// What [`pump_chat`] replays from a journal to catch up with an agent that kept running.
#[derive(Default)]
struct Replay {
    calls: Vec<(u64, Call)>,
    replied: HashSet<u64>,
}

fn history(protocol: &mut dyn ChatProtocol, transcript: Option<&str>) -> Vec<ChatEvent> {
    transcript.map(|t| protocol.history(t)).unwrap_or_default()
}

/// Reads a chat agent's output line by line into events, answering what the protocol replies
/// to and reporting the agent's state. For an agent that kept running, it first replays the
/// recorded calls where they were made, up to the output there was when worki attached.
fn pump_chat(stdout: impl Read, session: &Session, on_change: &OnChange, replay: Replay) {
    let chat = session.io.chat().expect("chat session");
    let mut reader = BufReader::new(stdout);
    let mut line = Vec::new();
    let mut size = 0;
    // A login shell on the host may print something before the relay's first line.
    if chat.journal.is_some() {
        loop {
            line.clear();
            if reader.read_until(b'\n', &mut line).unwrap_or(0) == 0 {
                return;
            }
            if let Some(n) = String::from_utf8_lossy(&line)
                .trim()
                .strip_prefix("worki-chat-size ")
            {
                size = n.parse().unwrap_or(0);
                break;
            }
        }
    }
    // Changes during the catch-up would look like new turns and questions to whoever listens.
    let quiet: OnChange = Arc::new(|_: &SessionInfo| {});
    let mut calls = replay.calls.into_iter().peekable();
    let mut read = 0;
    let mut catch_up = |read: u64| {
        while let Some((_, call)) = calls.next_if(|(at, _)| *at <= read || read >= size) {
            perform(session, &quiet, &call, false).ok();
        }
        if read >= size && !chat.caught_up.swap(true, Ordering::SeqCst) {
            let info = lock(&session.info).clone();
            on_change(&info);
        }
    };
    catch_up(read);
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => break,
            Ok(n) => read += n as u64,
        }
        let text = String::from_utf8_lossy(&line);
        let on_change = if chat.caught_up.load(Ordering::SeqCst) {
            on_change
        } else {
            &quiet
        };
        let (events, replies, state) = {
            let mut protocol = lock(&chat.protocol);
            let events = protocol.parse(text.trim_end_matches(['\n', '\r']));
            chat.read.store(read, Ordering::SeqCst);
            (events, protocol.take_replies(), protocol.take_state())
        };
        if !replies.is_empty() && !replay.replied.contains(&read) && chat.send(&replies).is_ok() {
            if let Some(journal) = &chat.journal {
                lock(journal).replied(read).ok();
            }
        }
        if let Some(update) = state {
            apply_state(session, on_change, update);
        }
        emit(session, on_change, events);
        catch_up(read);
    }
}

fn apply_state(session: &Session, on_change: &OnChange, update: StateUpdate) {
    if let (Some(chat), Some(id)) = (session.io.chat(), &update.conversation) {
        let mut known = lock(&chat.conversation);
        if known.as_ref() != Some(id) {
            *known = Some(id.clone());
            if let Some(record) = &chat.on_conversation {
                record(id);
            }
        }
    }
    let info = {
        let mut info = lock(&session.info);
        if let Some(agent) = update.agent {
            info.agent = agent;
        }
        if let Some(usage) = update.usage {
            info.usage = usage;
        }
        info.clone()
    };
    on_change(&info);
}

fn wait_chat(session: &Arc<Session>, sessions: &SessionMap, on_change: &OnChange) {
    let chat = session.io.chat().expect("chat session");
    let code = loop {
        if let Ok(Some(status)) = lock(&chat.child).try_wait() {
            break status.code().map_or(1, |c| c as u32);
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    lock(&chat.stdin).take();
    // Give the stderr reader a moment to collect the last lines.
    std::thread::sleep(Duration::from_millis(100));
    let error = (code != 0).then(|| {
        let lines = lock(&chat.stderr);
        lines.iter().cloned().collect::<Vec<_>>().join("\n")
    });
    emit(session, on_change, vec![ChatEvent::Exited { code, error }]);
    let info = {
        let mut info = lock(&session.info);
        info.state = SessionState::Exited { code };
        info.activity = Activity::Idle;
        info.attention = None;
        info.clone()
    };
    if lock(sessions).contains_key(&info.id) {
        on_change(&info);
    }
}

/// Adds chat events to the session's history, sends them to attached sinks and updates its
/// activity.
fn emit(session: &Session, on_change: &OnChange, mut events: Vec<ChatEvent>) {
    if events.is_empty() {
        return;
    }
    let chat = session.io.chat().expect("chat session");
    keep_images(&mut lock(&chat.images), &mut events);
    {
        let mut turn = lock(&chat.turn);
        for event in &events {
            turn.apply(event);
        }
    }
    let bytes = event_lines(&events);
    {
        let mut out = lock(&session.output);
        push_lines(&mut out.replay, &bytes, REPLAY_BYTES);
        out.sinks.retain_mut(|(_, sink)| sink(&bytes));
    }
    refresh(session, on_change);
}

/// Moves the images of user messages and tool results into `images`, so the history only names
/// them.
fn keep_images(images: &mut Vec<String>, events: &mut [ChatEvent]) {
    for event in events {
        let attachments = match event {
            ChatEvent::User { attachments, .. } => attachments,
            ChatEvent::ToolResult { images: shown, .. } => shown,
            _ => continue,
        };
        for attachment in attachments {
            if let Some(url) = attachment.data_url.take() {
                attachment.image = Some(images.len());
                images.push(url);
            }
        }
    }
}

/// One JSON line per event, stamped with when it was recorded (`at`, Unix milliseconds), so
/// timers stay right when the history is replayed later.
fn event_lines(events: &[ChatEvent]) -> Vec<u8> {
    let at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    let mut bytes = Vec::new();
    for event in events {
        let Ok(mut json) = serde_json::to_value(event) else {
            continue;
        };
        json["at"] = at.into();
        bytes.extend_from_slice(json.to_string().as_bytes());
        bytes.push(b'\n');
    }
    bytes
}

/// Appends to the replay buffer, always cutting at a line end however long the line, since chat
/// history is whole JSON lines (a terminal's replay only looks a little way for one).
fn push_lines(replay: &mut VecDeque<u8>, data: &[u8], limit: usize) {
    replay.extend(data);
    if replay.len() <= limit {
        return;
    }
    let excess = replay.len() - limit;
    let cut = replay
        .iter()
        .skip(excess)
        .position(|&b| b == b'\n')
        .map_or(replay.len(), |nl| excess + nl + 1);
    replay.drain(..cut);
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;
    use crate::chat::{BackgroundTask, SentAttachment};
    use crate::Sink;

    #[test]
    fn a_chat_works_while_its_background_tasks_run() {
        let task = BackgroundTask {
            id: "t".into(),
            kind: "local_agent".into(),
            description: "Review".into(),
        };
        let mut turn = Turn::default();
        turn.apply(&ChatEvent::BackgroundTasks { tasks: vec![task] });
        turn.apply(&ChatEvent::TurnEnded {
            ok: true,
            interrupted: false,
            error: None,
        });
        assert_eq!(turn.activity().0, Activity::Working);
        turn.apply(&ChatEvent::BackgroundTasks { tasks: vec![] });
        assert_eq!(turn.activity().0, Activity::Idle);
    }

    #[test]
    fn keeps_images_out_of_the_history() {
        let mut images = vec!["data:image/png;base64,old".to_owned()];
        let mut events = vec![ChatEvent::User {
            id: None,
            text: "look".into(),
            attachments: vec![
                SentAttachment::named("notes.md"),
                SentAttachment::image("shot.png", "data:image/png;base64,new".into()),
            ],
        }];
        keep_images(&mut images, &mut events);
        assert_eq!(images[1], "data:image/png;base64,new");
        let line = String::from_utf8(event_lines(&events)).unwrap();
        assert!(line.contains(r#"{"image":1,"name":"shot.png"}"#), "{line}");
        assert!(!line.contains("base64"), "{line}");
    }

    fn channel_sink() -> (Sink, mpsc::Receiver<Vec<u8>>) {
        let (tx, rx) = mpsc::channel();
        (Box::new(move |b: &[u8]| tx.send(b.to_vec()).is_ok()), rx)
    }

    fn collect_until(rx: &mpsc::Receiver<Vec<u8>>, needle: &str) -> String {
        let mut out = String::new();
        while !out.contains(needle) {
            let chunk = rx
                .recv_timeout(Duration::from_secs(5))
                .expect("timed out waiting for output");
            out.push_str(&String::from_utf8_lossy(&chunk));
        }
        out
    }

    /// Talks to `cat`: every line sent comes back and is read as the agent's answer.
    struct Echo;

    impl ChatProtocol for Echo {
        fn start(&mut self) -> Vec<String> {
            vec!["ready".into()]
        }
        fn message(&mut self, _: &str, text: &str, _: &[Attachment]) -> Vec<String> {
            vec![format!("say {text}"), "ask".into()]
        }
        fn answer(&mut self, request_id: &str, _: &PermissionAnswer) -> Option<Vec<String>> {
            (request_id == "r1").then(|| vec!["done".into()])
        }
        fn interrupt(&mut self) -> Vec<String> {
            Vec::new()
        }
        fn set(&mut self, _: &ChatSetting) -> Option<Vec<String>> {
            None
        }
        fn history(&mut self, transcript: &str) -> Vec<ChatEvent> {
            vec![ChatEvent::Notice {
                text: transcript.into(),
            }]
        }
        fn parse(&mut self, line: &str) -> Vec<ChatEvent> {
            match line {
                "ask" => vec![ChatEvent::Permission {
                    request_id: "r1".into(),
                    tool: "Write".into(),
                    input: serde_json::Value::Null,
                    questions: Vec::new(),
                }],
                "done" => vec![ChatEvent::TurnEnded {
                    ok: true,
                    interrupted: false,
                    error: None,
                }],
                _ => match line.strip_prefix("say ") {
                    Some(text) => vec![ChatEvent::Text {
                        id: "t".into(),
                        text: text.into(),
                        parent: None,
                    }],
                    None => Vec::new(),
                },
            }
        }
    }

    fn spec(program: &str, args: &[&str]) -> ChatSpec {
        ChatSpec {
            id: uuid::Uuid::new_v4().to_string(),
            worktree_path: std::env::temp_dir(),
            profile_id: None,
            title: "chat".into(),
            program: program.into(),
            args: args.iter().map(|a| a.to_string()).collect(),
            env: Vec::new(),
            clear_env: false,
            run_as: None,
            cwd: None,
            protocol: Box::new(Echo),
            transcript: Some("before".into()),
            journal: None,
            reattach: false,
            on_conversation: None,
        }
    }

    #[test]
    fn runs_a_chat_over_the_agents_json_protocol() {
        let (tx, rx) = mpsc::channel();
        let host = SessionHost::new(Arc::new(move |info: &SessionInfo| {
            tx.send((info.activity, info.attention.clone(), info.state.clone()))
                .ok();
        }));
        let info = host
            .spawn_chat(spec(&worki_isolation::os::sh(), &["-c", "exec cat"]))
            .unwrap();
        assert_eq!(info.kind, SessionKind::Chat);
        assert!(host.write(&info.id, b"x").is_err());

        let wait_for = |want: Activity| loop {
            let (activity, attention, _) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
            if activity == want {
                break attention;
            }
        };
        host.send_message(&info.id, "hi", &[]).unwrap();
        assert_eq!(wait_for(Activity::Waiting).as_deref(), Some("Allow Write?"));
        host.answer_permission(&info.id, "r1", &PermissionAnswer::Allow)
            .unwrap();
        assert!(host
            .answer_permission(&info.id, "r9", &PermissionAnswer::Allow)
            .is_err());
        wait_for(Activity::Idle);

        let (sink, lines) = channel_sink();
        host.attach(&info.id, sink).unwrap();
        let history = collect_until(&lines, "turnEnded");
        let types: Vec<String> = history
            .lines()
            .map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap()["type"].to_string())
            .collect();
        assert_eq!(
            types,
            [
                "\"notice\"",
                "\"user\"",
                "\"text\"",
                "\"permission\"",
                "\"permissionResolved\"",
                "\"turnEnded\""
            ]
        );

        // `cat` ends once its input closes, without being killed.
        host.kill(&info.id).unwrap();
        loop {
            let (_, _, state) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
            if let SessionState::Exited { code } = state {
                assert_eq!(code, 0);
                break;
            }
        }
        assert!(collect_until(&lines, "exited").contains("\"code\""));
    }

    #[test]
    fn catches_up_with_an_agent_that_kept_running() {
        let dir = tempfile::tempdir().unwrap();
        let journal = dir.path().join("chat.jsonl");
        let output = "ready\nsay hi\nask\n";
        Journal::create(&journal, Some("before"), &["ready".into()])
            .unwrap()
            .call(
                "ready\n".len() as u64,
                &Call::Message {
                    id: "m1".into(),
                    text: "hi".into(),
                    attachments: Vec::new(),
                },
            )
            .unwrap();
        let (tx, rx) = mpsc::channel();
        let host = SessionHost::new(Arc::new(move |info: &SessionInfo| {
            tx.send((info.activity, info.attention.clone())).ok();
        }));
        let script = format!(
            "printf 'worki-chat-size {}\\n{}'; exec cat",
            output.len(),
            output.replace('\n', "\\n")
        );
        let reattach = || ChatSpec {
            transcript: None,
            journal: Some(journal.clone()),
            reattach: true,
            ..spec(&worki_isolation::os::sh(), &["-c", &script])
        };
        let started_otherwise = dir.path().join("other.jsonl");
        Journal::create(&started_otherwise, None, &["hello".into()]).unwrap();
        assert!(host
            .spawn_chat(ChatSpec {
                journal: Some(started_otherwise),
                ..reattach()
            })
            .is_err());

        let info = host.spawn_chat(reattach()).unwrap();
        assert!(info.resumable);

        let wait_for = |want: Activity| loop {
            let (activity, attention) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
            if activity == want {
                break attention;
            }
        };
        assert_eq!(wait_for(Activity::Waiting).as_deref(), Some("Allow Write?"));
        let deadline = Instant::now() + Duration::from_secs(5);
        while host
            .answer_permission(&info.id, "r1", &PermissionAnswer::Allow)
            .is_err()
        {
            assert!(Instant::now() < deadline, "never caught up");
            std::thread::sleep(Duration::from_millis(10));
        }
        wait_for(Activity::Idle);

        let (sink, lines) = channel_sink();
        host.attach(&info.id, sink).unwrap();
        let types: Vec<String> = collect_until(&lines, "turnEnded")
            .lines()
            .map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap()["type"].to_string())
            .collect();
        assert_eq!(
            types,
            [
                "\"notice\"",
                "\"user\"",
                "\"text\"",
                "\"permission\"",
                "\"permissionResolved\"",
                "\"turnEnded\""
            ]
        );
        host.kill(&info.id).unwrap();

        let (_, recorded) = Journal::open(&journal).unwrap();
        assert_eq!(recorded.transcript.as_deref(), Some("before"));
        assert_eq!(recorded.calls.len(), 2);
        assert_eq!(recorded.calls[1].0, output.len() as u64);
    }

    #[test]
    fn kills_an_agent_that_ignores_its_closed_input() {
        let (tx, rx) = mpsc::channel();
        let host = SessionHost::new(Arc::new(move |info: &SessionInfo| {
            tx.send(info.state.clone()).ok();
        }));
        let info = host
            .spawn_chat(spec(&worki_isolation::os::sh(), &["-c", "exec sleep 60"]))
            .unwrap();
        let started = Instant::now();
        host.kill(&info.id).unwrap();
        loop {
            if let SessionState::Exited { code } = rx.recv_timeout(Duration::from_secs(10)).unwrap()
            {
                assert_ne!(code, 0);
                break;
            }
        }
        assert!(started.elapsed() >= STOP_GRACE);
    }

    #[test]
    fn reports_an_agent_that_fails_to_start() {
        let host = SessionHost::new(Arc::new(|_: &SessionInfo| {}));
        assert!(host.spawn_chat(spec("/nonexistent/agent", &[])).is_err());
        assert!(host.list().is_empty());
    }

    #[test]
    fn keeps_chat_history_in_whole_lines() {
        let mut replay = VecDeque::new();
        push_lines(&mut replay, b"aaaaaaaaaa\nbb\n", 6);
        assert_eq!(replay.iter().copied().collect::<Vec<_>>(), b"bb\n");
        push_lines(&mut replay, b"cccccccccc\n", 6);
        assert!(replay.is_empty());
    }
}

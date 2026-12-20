mod activity;
use activity::Doing;
pub mod chat;
pub mod mcp;

use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub use activity::{Account, Activity, AgentState, ModelUsage, RemoteControl};
use activity::{Scanner, Signal, Tracker};
use anyhow::{anyhow, Context, Result};
use chat::Chat;
pub use chat::{ChatSpec, OnConversation};
use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtySize};
use serde::Serialize;
use worki_isolation::os::args_for;

mod run;
#[cfg(test)]
mod tests;

pub use run::*;

const REPLAY_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct SpawnSpec {
    pub id: String,
    pub worktree_path: PathBuf,
    pub profile_id: Option<String>,
    pub title: String,
    pub program: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    /// Start from an empty environment instead of inheriting the app's.
    pub clear_env: bool,
    /// Who the process runs as, for display; `None` means the current user.
    pub run_as: Option<String>,
    /// Working directory of the local process when it differs from the worktree (e.g. the
    /// worktree is on another machine).
    pub cwd: Option<PathBuf>,
    /// The session keeps running elsewhere when this process ends and can be attached again.
    pub resumable: bool,
    /// Shown in the worktree's terminal panel rather than as a session tab.
    pub panel: bool,
    pub cols: u16,
    pub rows: u16,
}

/// How worki talks to the session's process.
#[derive(Debug, Clone, Copy, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum SessionKind {
    /// A terminal: output is the bytes the process writes.
    #[default]
    Terminal,
    /// An agent's JSON protocol: output is one [`ChatEvent`] as JSON per line.
    Chat,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SessionState {
    Running,
    Exited { code: u32 },
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
pub struct TermSize {
    pub cols: u16,
    pub rows: u16,
}

impl TermSize {
    pub fn new(cols: u16, rows: u16) -> Self {
        Self {
            cols: cols.max(1),
            rows: rows.max(1),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionInfo {
    pub id: String,
    pub kind: SessionKind,
    pub worktree_path: PathBuf,
    pub profile_id: Option<String>,
    pub title: String,
    pub run_as: Option<String>,
    pub resumable: bool,
    pub panel: bool,
    pub state: SessionState,
    /// What the process is doing, while it runs.
    pub activity: Activity,
    /// Text of the last desktop-notification escape, while the agent waits.
    pub attention: Option<String>,
    /// The permission request a chat agent waits on first.
    pub request: Option<chat::OpenRequest>,
    /// Turns a chat agent finished; always 0 for a terminal.
    pub turns_ended: u32,
    /// How the chat agent's last turn ended.
    #[serde(skip)]
    pub outcome: Option<chat::TurnOutcome>,
    /// Tokens the agent's current conversation used, per model; empty until it reports any.
    pub usage: Vec<ModelUsage>,
    /// Model, effort, context and the like, as the agent last reported them.
    pub agent: AgentState,
    /// Who the session's environment is signed in as, checked when it started.
    pub account: Option<Account>,
    /// The PTY's size, as the last resize set it; `None` for a chat.
    pub size: Option<TermSize>,
    pub created_at: u64,
    /// When `activity` or `state` last changed, in Unix milliseconds.
    pub state_since: u64,
}

impl SessionInfo {
    fn exit(&mut self, code: u32) {
        self.state = SessionState::Exited { code };
        self.activity = Activity::Idle;
        self.attention = None;
        self.request = None;
        self.state_since = now_ms();
    }
}

/// The time in Unix milliseconds.
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// Receives output bytes; returning `false` detaches it.
pub type Sink = Box<dyn FnMut(&[u8]) -> bool + Send>;
pub type OnChange = Arc<dyn Fn(&SessionInfo) + Send + Sync>;

struct Output {
    replay: VecDeque<u8>,
    sinks: Vec<(u64, Sink)>,
}

struct Session {
    info: Mutex<SessionInfo>,
    tracker: Mutex<Tracker>,
    output: Mutex<Output>,
    io: Io,
}

enum Io {
    Pty {
        writer: Mutex<Box<dyn Write + Send>>,
        master: Mutex<Box<dyn MasterPty + Send>>,
        killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    },
    Chat(Arc<Chat>),
}

type SessionMap = Mutex<HashMap<String, Arc<Session>>>;

pub struct SessionHost {
    sessions: Arc<SessionMap>,
    next_sink: AtomicU64,
    on_change: OnChange,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl SessionHost {
    pub fn new(on_change: OnChange) -> Self {
        let sessions = Arc::<SessionMap>::default();
        spawn_ticker(Arc::downgrade(&sessions), on_change.clone());
        Self {
            sessions,
            next_sink: AtomicU64::new(0),
            on_change,
        }
    }

    pub fn list(&self) -> Vec<SessionInfo> {
        let mut out: Vec<_> = lock(&self.sessions)
            .values()
            .map(|s| lock(&s.info).clone())
            .collect();
        out.sort_by_key(|s| s.created_at);
        out
    }

    pub fn spawn(&self, spec: SpawnSpec) -> Result<SessionInfo> {
        let pair = native_pty_system()
            .openpty(pty_size(TermSize::new(spec.cols, spec.rows)))
            .context("open pty")?;

        let mut cmd = CommandBuilder::new(&spec.program);
        cmd.args(args_for(&spec.program, &spec.args));
        cmd.cwd(spec.cwd.as_ref().unwrap_or(&spec.worktree_path));
        if spec.clear_env {
            cmd.env_clear();
        }
        for (k, v) in &spec.env {
            cmd.env(k, v);
        }
        let mut child = pair
            .slave
            .spawn_command(cmd)
            .with_context(|| format!("spawn {}", spec.program))?;
        drop(pair.slave);

        let reader = pair.master.try_clone_reader()?;
        let writer = pair.master.take_writer()?;
        let now = now_ms();
        let info = SessionInfo {
            id: spec.id,
            kind: SessionKind::Terminal,
            worktree_path: spec.worktree_path,
            profile_id: spec.profile_id,
            title: spec.title,
            run_as: spec.run_as,
            resumable: spec.resumable,
            panel: spec.panel,
            state: SessionState::Running,
            activity: Activity::Idle,
            attention: None,
            request: None,
            turns_ended: 0,
            outcome: None,
            usage: Vec::new(),
            agent: AgentState::default(),
            account: None,
            size: Some(TermSize::new(spec.cols, spec.rows)),
            created_at: now,
            state_since: now,
        };
        let session = Arc::new(Session {
            info: Mutex::new(info.clone()),
            tracker: Mutex::new(Tracker::default()),
            output: Mutex::new(Output {
                replay: VecDeque::new(),
                sinks: Vec::new(),
            }),
            io: Io::Pty {
                writer: Mutex::new(writer),
                master: Mutex::new(pair.master),
                killer: Mutex::new(child.clone_killer()),
            },
        });
        lock(&self.sessions).insert(info.id.clone(), session.clone());

        let reader_session = session.clone();
        let reader_change = self.on_change.clone();
        std::thread::Builder::new()
            .name(format!("pty-read-{}", &info.id[..8]))
            .spawn(move || pump_output(reader, &reader_session, &reader_change))?;

        let on_change = self.on_change.clone();
        let sessions = self.sessions.clone();
        std::thread::Builder::new()
            .name(format!("pty-wait-{}", &info.id[..8]))
            .spawn(move || {
                let code = child.wait().map(|s| s.exit_code()).unwrap_or(1);
                let info = {
                    let mut info = lock(&session.info);
                    info.exit(code);
                    info.clone()
                };
                if lock(&sessions).contains_key(&info.id) {
                    on_change(&info);
                }
            })?;

        (self.on_change)(&info);
        Ok(info)
    }

    /// Sends the replay buffer to `sink`, then streams live output to it. Both happen under one
    /// lock so no bytes are lost or duplicated between the snapshot and the live stream.
    pub fn attach(&self, id: &str, mut sink: Sink) -> Result<u64> {
        let session = self.get(id)?;
        let sink_id = self.next_sink.fetch_add(1, Ordering::Relaxed) + 1;
        let mut out = lock(&session.output);
        let (a, b) = out.replay.as_slices();
        let mut snapshot = Vec::with_capacity(a.len() + b.len());
        snapshot.extend_from_slice(a);
        snapshot.extend_from_slice(b);
        if snapshot.is_empty() || sink(&snapshot) {
            out.sinks.push((sink_id, sink));
        }
        Ok(sink_id)
    }

    pub fn detach(&self, id: &str, sink_id: u64) {
        if let Ok(session) = self.get(id) {
            lock(&session.output)
                .sinks
                .retain(|(sid, _)| *sid != sink_id);
        }
    }

    pub fn write(&self, id: &str, data: &[u8]) -> Result<()> {
        let session = self.get(id)?;
        {
            let Io::Pty { writer, .. } = &session.io else {
                return Err(anyhow!("session {id} is a chat, not a terminal"));
            };
            let mut writer = lock(writer);
            writer.write_all(data)?;
            writer.flush()?;
        }
        lock(&session.tracker).on_input(Instant::now(), data);
        refresh(&session, &self.on_change);
        Ok(())
    }

    /// Stops showing the session as waiting, without sending it anything.
    pub fn dismiss_attention(&self, id: &str) -> Result<()> {
        let session = self.get(id)?;
        lock(&session.tracker).dismiss();
        refresh(&session, &self.on_change);
        Ok(())
    }

    pub fn set_account(&self, id: &str, account: Option<Account>) -> Result<()> {
        let session = self.get(id)?;
        let info = {
            let mut info = lock(&session.info);
            info.account = account;
            info.clone()
        };
        (self.on_change)(&info);
        Ok(())
    }

    pub fn resize(&self, id: &str, cols: u16, rows: u16) -> Result<()> {
        let session = self.get(id)?;
        if let Io::Pty { master, .. } = &session.io {
            let size = TermSize::new(cols, rows);
            lock(master).resize(pty_size(size))?;
            let info = {
                let mut info = lock(&session.info);
                if info.size == Some(size) {
                    return Ok(());
                }
                info.size = Some(size);
                info.clone()
            };
            (self.on_change)(&info);
        }
        Ok(())
    }

    pub fn kill(&self, id: &str) -> Result<()> {
        let session = self.get(id)?;
        if lock(&session.info).state == SessionState::Running {
            session.io.kill();
        }
        Ok(())
    }

    /// Kills the process if needed and forgets the session.
    pub fn close(&self, id: &str) -> Result<()> {
        self.kill(id)?;
        lock(&self.sessions).remove(id);
        Ok(())
    }

    pub fn kill_all(&self) {
        for session in lock(&self.sessions).values() {
            session.io.kill();
        }
    }

    fn get(&self, id: &str) -> Result<Arc<Session>> {
        lock(&self.sessions)
            .get(id)
            .cloned()
            .ok_or_else(|| anyhow!("no session {id}"))
    }
}

impl Io {
    fn chat(&self) -> Option<&Chat> {
        match self {
            Io::Chat(chat) => Some(chat.as_ref()),
            Io::Pty { .. } => None,
        }
    }

    fn kill(&self) {
        match self {
            Io::Pty { killer, .. } => {
                lock(killer).kill().ok();
            }
            Io::Chat(chat) => chat.stop(),
        }
    }
}

fn pty_size(size: TermSize) -> PtySize {
    PtySize {
        rows: size.rows,
        cols: size.cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}

/// Feeds the PTY's output to the replay buffer, the attached sinks and the activity tracker until
/// the process closes it.
fn pump_output(mut reader: Box<dyn Read + Send>, session: &Session, on_change: &OnChange) {
    let mut buf = vec![0u8; 64 * 1024];
    let mut scanner = Scanner::default();
    let mut signals = Vec::new();
    loop {
        let n = match reader.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        let chunk = &buf[..n];
        {
            let mut out = lock(&session.output);
            push_replay(&mut out.replay, chunk, REPLAY_BYTES);
            out.sinks.retain_mut(|(_, sink)| sink(chunk));
        }
        signals.clear();
        scanner.feed(chunk, &mut signals);
        lock(&session.tracker).on_output(Instant::now(), &signals);
        let reported = signals.iter().any(|s| {
            matches!(
                s,
                Signal::Usage(_) | Signal::State(_) | Signal::PermissionMode(_)
            )
        });
        if reported {
            let info = {
                let mut info = lock(&session.info);
                for signal in &signals {
                    match signal {
                        Signal::Usage(u) => info.usage = u.clone(),
                        Signal::State(s) => {
                            let mode = info.agent.permission_mode.take();
                            info.agent = AgentState {
                                permission_mode: mode,
                                ..(**s).clone()
                            };
                        }
                        Signal::PermissionMode(m) => info.agent.permission_mode = Some(m.clone()),
                        _ => {}
                    }
                }
                info.clone()
            };
            on_change(&info);
        }
        refresh(session, on_change);
    }
}

/// Recomputes a running session's activity and reports it when it changed.
fn refresh(session: &Session, on_change: &OnChange) {
    let doing = match session.io.chat() {
        Some(chat) => chat.activity(),
        None => {
            let tracker = lock(&session.tracker);
            Doing {
                activity: tracker.activity(Instant::now()),
                attention: tracker.message(),
                turns_ended: 0,
                outcome: None,
                request: None,
            }
        }
    };
    let info = {
        let mut info = lock(&session.info);
        if info.state != SessionState::Running
            || (info.activity == doing.activity
                && info.attention == doing.attention
                && info.turns_ended == doing.turns_ended
                && info.request == doing.request)
        {
            return;
        }
        if info.activity != doing.activity {
            info.activity = doing.activity;
            info.state_since = now_ms();
        }
        info.attention = doing.attention;
        info.turns_ended = doing.turns_ended;
        info.outcome = doing.outcome;
        info.request = doing.request;
        info.clone()
    };
    on_change(&info);
}

/// Output-based activity decays over time (working → idle) without new output, so it is
/// re-evaluated periodically. Stops when the host is dropped.
fn spawn_ticker(sessions: Weak<SessionMap>, on_change: OnChange) {
    std::thread::Builder::new()
        .name("pty-activity".into())
        .spawn(move || loop {
            std::thread::sleep(Duration::from_millis(500));
            let Some(sessions) = sessions.upgrade() else {
                break;
            };
            let all: Vec<Arc<Session>> = lock(&sessions).values().cloned().collect();
            drop(sessions);
            for session in all {
                refresh(&session, &on_change);
            }
        })
        .ok();
}

/// Appends to the ring buffer; when trimming, cuts at the next newline so replay doesn't start
/// in the middle of an escape sequence or multi-byte character.
fn push_replay(replay: &mut VecDeque<u8>, data: &[u8], limit: usize) {
    replay.extend(data);
    if replay.len() <= limit {
        return;
    }
    let mut excess = replay.len() - limit;
    if let Some(nl) = replay
        .iter()
        .skip(excess)
        .take(4096)
        .position(|&b| b == b'\n')
    {
        excess += nl + 1;
    }
    replay.drain(..excess);
}

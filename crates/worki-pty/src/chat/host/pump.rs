use super::*;

/// Asks the chat's protocol for the lines `call` sends to the agent and shows what it changes in
/// the conversation. A `live` call is journaled; a replayed one already was.
pub(super) fn perform(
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
pub(super) struct Replay {
    pub(super) calls: Vec<(u64, Call)>,
    pub(super) replied: HashSet<u64>,
}

pub(super) fn history(protocol: &mut dyn ChatProtocol, transcript: Option<&str>) -> Vec<ChatEvent> {
    transcript.map(|t| protocol.history(t)).unwrap_or_default()
}

/// Reads a chat agent's output line by line into events, answering what the protocol replies
/// to and reporting the agent's state. For an agent that kept running, it first replays the
/// recorded calls where they were made, up to the output there was when worki attached.
pub(super) fn pump_chat(
    stdout: impl Read,
    session: &Session,
    on_change: &OnChange,
    replay: Replay,
) {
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

pub(super) fn apply_state(session: &Session, on_change: &OnChange, update: StateUpdate) {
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

pub(super) fn wait_chat(session: &Arc<Session>, sessions: &SessionMap, on_change: &OnChange) {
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
        info.exit(code);
        info.clone()
    };
    if lock(sessions).contains_key(&info.id) {
        on_change(&info);
    }
}

/// Adds chat events to the session's history, sends them to attached sinks and updates its
/// activity.
pub(super) fn emit(session: &Session, on_change: &OnChange, mut events: Vec<ChatEvent>) {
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
pub(super) fn keep_images(images: &mut Vec<String>, events: &mut [ChatEvent]) {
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
pub(super) fn event_lines(events: &[ChatEvent]) -> Vec<u8> {
    let at = now_ms();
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
pub(super) fn push_lines(replay: &mut VecDeque<u8>, data: &[u8], limit: usize) {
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

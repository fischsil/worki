use super::*;

/// Shell code exporting `env` (for `. file`).
pub(super) fn env_file(env: &[(String, String)]) -> String {
    env.iter()
        .filter(|(k, _)| valid_env_name(k))
        .map(|(k, v)| format!("export {k}={}\n", shell_quote(v)))
        .collect()
}

/// Relays a kept-alive chat's agent (run by [`chat_wrapper`]) for one connection, with `$1` the
/// session id: prints how much output there is so far, then all of it and what follows, and
/// feeds stdin to the agent. Ends when the agent exits (with its code), its tmux session ends or
/// stdin closes.
pub(super) fn chat_attach_script() -> String {
    format!(
        "d=\"$HOME/{CHAT_DIRS}/$1\"; n=\"{TMUX_PREFIX}$1\"
[ -p \"$d/in\" ] || {{ echo 'The chat has ended on the host.' >&2; exit 1; }}
exec 4<&0
printf 'worki-chat-size %s\\n' \"$(wc -c < \"$d/out\" | tr -d ' ')\"
cat <&4 > \"$d/in\" & w=$!
tail -c +1 -f \"$d/out\" & t=$!
while kill -0 $w 2>/dev/null && [ ! -e \"$d/exit\" ] && tmux -L {TMUX_SOCKET} has-session -t \"$n\" 2>/dev/null; do sleep 1; done
[ -e \"$d/exit\" ] && sleep 1
kill $t $w 2>/dev/null
[ -e \"$d/exit\" ] || {{ echo 'worki stopped relaying the chat.' >&2; exit 1; }}
tail -n 20 \"$d/err\" >&2
c=$(cat \"$d/exit\"); [ \"$c\" = 255 ] && c=1
exit \"$c\""
    )
}

/// Runs a chat's agent (`inner`) in its own folder on the host: its input from a FIFO it also
/// holds open for writing, so it never reads an end when worki disconnects; its output and the
/// exit code in files.
pub(super) fn chat_wrapper(session_id: &str, inner: &str) -> String {
    format!(
        "d=\"$HOME/{CHAT_DIRS}/\"{id}; exec 3<>\"$d/in\"; sh -c {inner} <&3 >>\"$d/out\" 2>>\"$d/err\"; \
         echo $? > \"$d/exit.tmp\"; mv \"$d/exit.tmp\" \"$d/exit\"",
        id = shell_quote(session_id),
        inner = shell_quote(&format!("{PATH_PRELUDE}{inner}")),
    )
}

/// Shell code that starts `command` in a detached tmux session for `session`, tagged so
/// [`parse_tmux_sessions`] finds it again.
pub(super) fn tmux_start(
    session: &SessionMeta,
    cwd: &str,
    command: &str,
    kind: Option<&str>,
) -> String {
    let name = shell_quote(&tmux_name(&session.id));
    let cwd = shell_quote(cwd);
    let tags = [
        ("worktree", cwd.clone()),
        ("title", shell_quote(&session.title)),
        (
            "profile",
            shell_quote(session.profile_id.as_deref().unwrap_or("")),
        ),
        ("kind", shell_quote(kind.unwrap_or(""))),
    ]
    .map(|(tag, value)| {
        format!("tmux -L {TMUX_SOCKET} set-option -t {name} @worki_{tag} {value} >/dev/null")
    })
    .join(" && ");
    format!(
        "mkdir -p \"$HOME/.worki\" && printf %s {conf} > \"$HOME/.worki/tmux.conf\" && \
         tmux -L {TMUX_SOCKET} -f \"$HOME/.worki/tmux.conf\" new-session -d -s {name} -c {cwd} {command} && {tags}",
        conf = shell_quote(TMUX_CONF),
        command = shell_quote(&format!("sh -c {}", shell_quote(command))),
    )
}

pub fn tmux_name(session_id: &str) -> String {
    format!("{TMUX_PREFIX}{session_id}")
}

/// A worki tmux session found on a host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteSession {
    pub id: String,
    pub worktree: PathBuf,
    pub title: String,
    pub profile_id: Option<String>,
    pub chat: bool,
}

pub fn parse_tmux_sessions(text: &str) -> Vec<RemoteSession> {
    text.lines()
        .filter_map(|line| {
            let mut f = line.split('\t');
            let id = f.next()?.strip_prefix(TMUX_PREFIX)?.to_owned();
            let worktree = PathBuf::from(f.next().filter(|s| !s.is_empty())?);
            let title = f
                .next()
                .filter(|s| !s.is_empty())
                .unwrap_or("Session")
                .to_owned();
            let profile_id = f.next().filter(|s| !s.is_empty()).map(str::to_owned);
            let chat = f.next() == Some("chat");
            Some(RemoteSession {
                id,
                worktree,
                title,
                profile_id,
                chat,
            })
        })
        .collect()
}

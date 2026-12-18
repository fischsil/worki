use crate::*;

/// How a [`run_captured`] program ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Exit {
    Code(u32),
    TimedOut,
    /// By [`PtyInput::Kill`].
    Killed,
}

/// Runs a program in a throwaway PTY (for tools that insist on a terminal), feeding all output to
/// `on_output`, and ends it after `timeout`.
pub fn run_captured(
    program: &str,
    args: &[String],
    cwd: &Path,
    cols: u16,
    timeout: Duration,
    on_output: impl FnMut(&[u8]),
) -> Result<Exit> {
    let spec = Captured {
        program,
        args,
        env: &[],
        cwd,
        cols,
        timeout,
    };
    run_interactive(spec, None, on_output)
}

/// What [`run_interactive`] runs.
pub struct Captured<'a> {
    pub program: &'a str,
    pub args: &'a [String],
    pub env: &'a [(String, String)],
    pub cwd: &'a Path,
    pub cols: u16,
    pub timeout: Duration,
}

/// Typed into a [`run_interactive`] program, or ends it.
pub enum PtyInput {
    Text(String),
    Kill,
}

/// [`run_captured`], also typing what `input` sends; [`PtyInput::Kill`] ends the program like the
/// timeout does. Without `input` the terminal's input stays open but unused, as some programs
/// quit at its end.
pub fn run_interactive(
    spec: Captured,
    input: Option<mpsc::Receiver<PtyInput>>,
    mut on_output: impl FnMut(&[u8]),
) -> Result<Exit> {
    let pair = native_pty_system().openpty(PtySize {
        rows: 50,
        cols: spec.cols,
        pixel_width: 0,
        pixel_height: 0,
    })?;
    let mut cmd = CommandBuilder::new(spec.program);
    cmd.args(args_for(spec.program, spec.args));
    cmd.cwd(spec.cwd);
    cmd.env("TERM", "xterm-256color");
    for (key, value) in spec.env {
        cmd.env(key, value);
    }
    let mut child = pair
        .slave
        .spawn_command(cmd)
        .with_context(|| format!("spawn {}", spec.program))?;
    drop(pair.slave);
    let mut reader = pair.master.try_clone_reader()?;
    let killed = Arc::new(AtomicBool::new(false));
    if let Some(input) = input {
        let mut writer = pair.master.take_writer()?;
        let mut killer = child.clone_killer();
        let kill_flag = killed.clone();
        std::thread::spawn(move || {
            while let Ok(message) = input.recv() {
                match message {
                    PtyInput::Text(text) => {
                        if writer
                            .write_all(text.as_bytes())
                            .and_then(|_| writer.flush())
                            .is_err()
                        {
                            break;
                        }
                    }
                    PtyInput::Kill => {
                        kill_flag.store(true, Ordering::SeqCst);
                        killer.kill().ok();
                        break;
                    }
                }
            }
        });
    }

    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    std::thread::spawn(move || {
        let mut buf = [0u8; 16 * 1024];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 || tx.send(buf[..n].to_vec()).is_err() {
                break;
            }
        }
    });

    let mut master = Some(pair.master);
    let deadline = Instant::now() + spec.timeout;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left.min(Duration::from_millis(100))) {
            Ok(chunk) => on_output(&chunk),
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) if left.is_zero() => {
                child.kill().ok();
                child.wait().ok();
                return Ok(Exit::TimedOut);
            }
            // ConPTY keeps the output open after the program ends, until the terminal closes.
            Err(RecvTimeoutError::Timeout) => {
                if child.try_wait()?.is_some() {
                    drop(master.take());
                }
            }
        }
    }
    let code = child.wait()?.exit_code();
    Ok(if killed.load(Ordering::SeqCst) {
        Exit::Killed
    } else {
        Exit::Code(code)
    })
}

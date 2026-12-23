//! Running a delegated agent's process until it answers.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use worki_core::launch::ChatAgent;
use worki_pty::mcp::{Cancel, ToolOutcome};

use super::output::Output;
use crate::err;

/// The steps between two reports are skipped: a chat keeps every report in its history.
const REPORT_EVERY: Duration = Duration::from_secs(2);

/// agy and Grok print these and wait for a browser sign-in they can't get without a terminal.
const SIGN_IN_PROMPTS: &[&str] = &[
    "Authentication required",
    "Please visit the URL to log in",
    crate::accounts::GROK_SIGN_IN_PROMPT,
];

/// Runs a delegated agent until it answers, the caller cancels or it runs out of time. Closing
/// its stdin tells it to stop (see [`delegate_request`]); it is killed if it doesn't. With
/// `signed_out`, an agent that asks for a sign-in is stopped with that error. `report` gets what
/// the agent does while it works.
pub(super) fn run(
    mut command: Command,
    agent: Option<ChatAgent>,
    limit: Duration,
    cancel: &Cancel,
    signed_out: Option<&str>,
    report: impl Fn(&str),
) -> Result<ToolOutcome, String> {
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().map_err(err)?;
    let mut stdin = child.stdin.take();
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    let (step, steps) = mpsc::channel();
    let output = std::thread::spawn(move || {
        let mut output = Output::new(agent);
        let mut stdout = BufReader::new(stdout);
        let mut line = Vec::new();
        while stdout.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
            if let Some(now) = output.read(&String::from_utf8_lossy(&line)) {
                step.send(now).ok();
            }
            line.clear();
        }
        output
    });
    let asked_to_sign_in = Arc::new(AtomicBool::new(false));
    let saw_sign_in = asked_to_sign_in.clone();
    let watch_sign_in = signed_out.is_some();
    let errors = std::thread::spawn(move || {
        let mut tail = VecDeque::new();
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            if watch_sign_in && SIGN_IN_PROMPTS.iter().any(|p| line.contains(p)) {
                saw_sign_in.store(true, Ordering::Relaxed);
            }
            if tail.len() == 20 {
                tail.pop_front();
            }
            tail.push_back(line);
        }
        Vec::from(tail).join("\n")
    });

    let deadline = Instant::now() + limit;
    let mut stopping: Option<(Instant, &str)> = None;
    let mut reported: Option<Instant> = None;
    let status = loop {
        if let Some(status) = child.try_wait().map_err(err)? {
            break status;
        }
        if stopping.is_none() {
            let why = if cancel.is_cancelled() {
                Some("It was cancelled.")
            } else if Instant::now() > deadline {
                Some("It ran out of time and was stopped.")
            } else if asked_to_sign_in.load(Ordering::Relaxed) {
                signed_out
            } else {
                None
            };
            if let Some(why) = why {
                stdin.take();
                stopping = Some((Instant::now(), why));
            }
        }
        if let Some((since, _)) = stopping {
            if since.elapsed() > Duration::from_secs(10) {
                child.kill().ok();
            }
        }
        if reported.is_none_or(|at| at.elapsed() >= REPORT_EVERY) {
            if let Some(step) = steps.try_iter().last() {
                report(&step);
                reported = Some(Instant::now());
            }
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    drop(stdin);
    let output = output.join().unwrap_or_else(|_| Output::new(agent));
    let errors = errors.join().unwrap_or_default();
    if let Some((_, why)) = stopping {
        return Ok(ToolOutcome::error(why));
    }
    if status.success() && !output.failed() {
        let answer = output.answer().trim();
        return Ok(ToolOutcome::ok(if answer.is_empty() {
            "The agent finished without an answer."
        } else {
            answer
        }));
    }
    let code = status
        .code()
        .map_or("a signal".to_owned(), |c| format!("exit code {c}"));
    let why = [output.error(), &errors, output.answer()]
        .into_iter()
        .find(|text| !text.trim().is_empty())
        .unwrap_or_default();
    Ok(ToolOutcome::error(format!(
        "The agent failed with {code}.\n{why}"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh(script: &str, limit: Duration, cancel: &Cancel) -> ToolOutcome {
        run(
            worki_isolation::os::sh_c(script),
            None,
            limit,
            cancel,
            Some("signed out"),
            |_| {},
        )
        .unwrap()
    }

    const LONG: Duration = Duration::from_secs(30);

    #[test]
    fn a_run_answers_with_stdout_and_fails_with_stderr() {
        let answer = sh("echo done", LONG, &Cancel::default());
        assert!(!answer.is_error);
        assert_eq!(answer.text, "done");
        let big = sh(
            "head -c 200000 /dev/zero | tr '\\0' x",
            LONG,
            &Cancel::default(),
        );
        assert_eq!(big.text.len(), 200_000);
        let failed = sh("echo out; echo broke >&2; exit 3", LONG, &Cancel::default());
        assert!(failed.is_error);
        assert!(failed.text.contains("exit code 3") && failed.text.contains("broke"));
    }

    #[test]
    fn cancelling_running_out_of_time_or_waiting_for_a_sign_in_stops_a_run() {
        let started = Instant::now();
        let cancel = Cancel::default();
        let cancelling = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            cancelling.cancel();
        });
        let cancelled = sh("cat >/dev/null; exit 1", LONG, &cancel);
        assert_eq!(cancelled.text, "It was cancelled.");
        let timed_out = sh(
            "cat >/dev/null; exit 1",
            Duration::from_millis(300),
            &Cancel::default(),
        );
        assert_eq!(timed_out.text, "It ran out of time and was stopped.");
        let signed_out = sh(
            "echo 'Authentication required. Please visit the URL to log in:' >&2; cat >/dev/null",
            LONG,
            &Cancel::default(),
        );
        assert_eq!(signed_out.text, "signed out");
        assert!(started.elapsed() < Duration::from_secs(5));
    }
    #[test]
    fn a_run_reports_its_steps_and_answers_with_the_result() {
        let script = r#"echo '{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Bash","input":{"command":"ls"}}]}}'
sleep 0.5
echo '{"type":"result","is_error":false,"result":"Done."}'"#;
        let steps = std::cell::RefCell::new(Vec::new());
        let answer = run(
            worki_isolation::os::sh_c(script),
            Some(ChatAgent::Claude),
            LONG,
            &Cancel::default(),
            None,
            |step| steps.borrow_mut().push(step.to_owned()),
        )
        .unwrap();
        assert!(!answer.is_error);
        assert_eq!(answer.text, "Done.");
        assert_eq!(steps.into_inner(), ["Bash ls"]);
    }
}

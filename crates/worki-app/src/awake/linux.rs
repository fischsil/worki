use std::process::Command;

pub fn command() -> Command {
    let mut command = Command::new("systemd-inhibit");
    command.args([
        "--what=idle:sleep",
        "--who=worki",
        "--why=An agent session is open",
        "tail",
        &format!("--pid={}", std::process::id()),
        "-f",
        "/dev/null",
    ]);
    command
}

use std::process::Command;

pub use super::unix::Hold;

pub fn hold() -> std::io::Result<Hold> {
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
    Hold::spawn(command)
}

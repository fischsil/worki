use std::process::Command;

pub use super::unix::Hold;

pub fn hold() -> std::io::Result<Hold> {
    let mut command = Command::new("/usr/bin/caffeinate");
    command.args(["-i", "-w", &std::process::id().to_string()]);
    Hold::spawn(command)
}

use std::process::{Child, Command};

/// A process that keeps the computer awake until it is dropped.
pub struct Hold(Child);

impl Hold {
    pub fn spawn(mut command: Command) -> std::io::Result<Self> {
        command.spawn().map(Self)
    }

    pub fn holding(&mut self) -> bool {
        matches!(self.0.try_wait(), Ok(None))
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        self.0.kill().ok();
        self.0.wait().ok();
    }
}

use std::process::Child;

/// A process that keeps the computer awake until it is dropped.
pub struct Hold(Child);

impl Hold {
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

pub fn hold() -> std::io::Result<Hold> {
    super::platform::command().spawn().map(Hold)
}

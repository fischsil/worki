//! Not held yet: `SetThreadExecutionState` comes with the Windows port's Phase 1.

pub struct Hold;

impl Hold {
    pub fn holding(&mut self) -> bool {
        true
    }
}

pub fn hold() -> std::io::Result<Hold> {
    Ok(Hold)
}

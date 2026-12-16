//! `SetThreadExecutionState` holds only while the thread that called it lives, so a `Hold` owns
//! a thread that sets it and lives until the `Hold` is dropped.

use std::sync::mpsc::{channel, Sender};
use std::thread::JoinHandle;

use windows_sys::Win32::System::Power::{
    SetThreadExecutionState, ES_CONTINUOUS, ES_SYSTEM_REQUIRED,
};

pub struct Hold {
    _stop: Sender<()>,
    thread: JoinHandle<()>,
}

impl Hold {
    pub fn holding(&mut self) -> bool {
        !self.thread.is_finished()
    }
}

pub fn hold() -> std::io::Result<Hold> {
    let (stop, stopped) = channel::<()>();
    let thread = std::thread::Builder::new()
        .name("keep-awake".into())
        .spawn(move || {
            // SAFETY: plain flags, for this thread only.
            unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
            stopped.recv().ok();
        })?;
    Ok(Hold {
        _stop: stop,
        thread,
    })
}

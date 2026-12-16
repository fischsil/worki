use crate::rpc::Stream;
use serde::Serialize;

use worki_app::CmdResult;

const UNSUPPORTED: &str = "Dictation is only available on macOS.";

#[derive(Clone, Serialize)]
pub enum DictationEvent {}

#[worki_macros::command]
pub async fn dictation_access() -> CmdResult<bool> {
    Err(UNSUPPORTED.into())
}

#[worki_macros::command]
pub fn start_dictation(_on_event: Stream<DictationEvent>) -> CmdResult<()> {
    Err(UNSUPPORTED.into())
}

#[worki_macros::command]
pub fn stop_dictation() {}

#[worki_macros::command]
pub fn cancel_dictation() {}

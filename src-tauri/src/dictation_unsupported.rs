use serde::Serialize;
use tauri::ipc::Channel;

use crate::CmdResult;

const UNSUPPORTED: &str = "Dictation is only available on macOS.";

#[derive(Clone, Serialize)]
pub enum DictationEvent {}

#[tauri::command]
pub async fn dictation_access() -> CmdResult<bool> {
    Err(UNSUPPORTED.into())
}

#[tauri::command]
pub fn start_dictation(_on_event: Channel<DictationEvent>) -> CmdResult<()> {
    Err(UNSUPPORTED.into())
}

#[tauri::command]
pub fn stop_dictation() {}

#[tauri::command]
pub fn cancel_dictation() {}

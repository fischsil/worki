use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::{
    DialogExt, FileDialogBuilder, FilePath, MessageDialogButtons, MessageDialogKind,
};
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_opener::OpenerExt;
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::rpc::Stream;
use worki_app::{err, spawn_traced, CmdResult};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DialogOptions {
    title: Option<String>,
    kind: Option<String>,
    ok_label: Option<String>,
}

fn message_dialog(
    app: &AppHandle,
    message: String,
    options: DialogOptions,
) -> tauri_plugin_dialog::MessageDialogBuilder<tauri::Wry> {
    let kind = match options.kind.as_deref() {
        Some("warning") => MessageDialogKind::Warning,
        Some("error") => MessageDialogKind::Error,
        _ => MessageDialogKind::Info,
    };
    let mut dialog = app.dialog().message(message).kind(kind);
    if let Some(title) = options.title {
        dialog = dialog.title(title);
    }
    dialog
}

#[worki_macros::command]
pub async fn ask_dialog(
    app: AppHandle,
    message: String,
    options: DialogOptions,
) -> CmdResult<bool> {
    let ok = options.ok_label.clone().unwrap_or_else(|| "OK".into());
    let dialog = message_dialog(&app, message, options)
        .buttons(MessageDialogButtons::OkCancelCustom(ok, "Cancel".into()));
    spawn_traced(move || dialog.blocking_show())
        .await
        .map_err(err)
}

#[worki_macros::command]
pub async fn show_message(
    app: AppHandle,
    message: String,
    options: DialogOptions,
) -> CmdResult<()> {
    let dialog = message_dialog(&app, message, options);
    spawn_traced(move || dialog.blocking_show())
        .await
        .map_err(err)?;
    Ok(())
}

#[derive(Deserialize)]
pub struct Filter {
    name: String,
    extensions: Vec<String>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct FileOptions {
    title: Option<String>,
    default_path: Option<PathBuf>,
    filters: Vec<Filter>,
    directory: bool,
    multiple: bool,
}

fn file_dialog(app: &AppHandle, options: &FileOptions) -> FileDialogBuilder<tauri::Wry> {
    let mut dialog = app.dialog().file();
    if let Some(title) = &options.title {
        dialog = dialog.set_title(title);
    }
    if let Some(path) = &options.default_path {
        match (path.parent(), path.file_name()) {
            (Some(dir), Some(name)) if !path.is_dir() => {
                if !dir.as_os_str().is_empty() {
                    dialog = dialog.set_directory(dir);
                }
                dialog = dialog.set_file_name(name.to_string_lossy());
            }
            _ => dialog = dialog.set_directory(path),
        }
    }
    for filter in &options.filters {
        let extensions: Vec<&str> = filter.extensions.iter().map(String::as_str).collect();
        dialog = dialog.add_filter(&filter.name, &extensions);
    }
    dialog
}

/// The chosen paths: one for a folder or a single file, none when the user cancelled.
#[worki_macros::command]
pub async fn open_dialog(app: AppHandle, options: FileOptions) -> CmdResult<Vec<String>> {
    let dialog = file_dialog(&app, &options);
    spawn_traced(move || {
        let picked = if options.directory {
            dialog.blocking_pick_folder().into_iter().collect()
        } else if options.multiple {
            dialog.blocking_pick_files().unwrap_or_default()
        } else {
            dialog.blocking_pick_file().into_iter().collect()
        };
        picked.iter().map(FilePath::to_string).collect()
    })
    .await
    .map_err(err)
}

#[worki_macros::command]
pub async fn save_dialog(app: AppHandle, options: FileOptions) -> CmdResult<Option<String>> {
    let dialog = file_dialog(&app, &options);
    spawn_traced(move || dialog.blocking_save_file().map(|p| p.to_string()))
        .await
        .map_err(err)
}

#[worki_macros::command]
pub fn open_url(app: AppHandle, url: String) -> CmdResult<()> {
    app.opener().open_url(url, None::<&str>).map_err(err)
}

#[worki_macros::command]
pub fn reveal_path(app: AppHandle, path: PathBuf) -> CmdResult<()> {
    app.opener().reveal_item_in_dir(path).map_err(err)
}

#[worki_macros::command]
pub fn show_notification(app: AppHandle, title: String, body: String) -> CmdResult<()> {
    app.notification()
        .builder()
        .title(title)
        .body(body)
        .show()
        .map_err(err)
}

#[worki_macros::command]
pub fn set_badge_count(app: AppHandle, count: Option<i64>) -> CmdResult<()> {
    match app.get_webview_window("main") {
        Some(window) => window.set_badge_count(count).map_err(err),
        None => Ok(()),
    }
}

#[worki_macros::command]
pub fn set_window_theme(app: AppHandle, theme: Option<String>) -> CmdResult<()> {
    let theme = match theme.as_deref() {
        Some("dark") => Some(tauri::Theme::Dark),
        Some("light") => Some(tauri::Theme::Light),
        _ => None,
    };
    match app.get_webview_window("main") {
        Some(window) => window.set_theme(theme).map_err(err),
        None => Ok(()),
    }
}

#[derive(Default)]
pub struct PendingUpdate(Mutex<Option<Update>>);

#[derive(Serialize)]
pub struct AvailableUpdate {
    version: String,
}

#[worki_macros::command]
pub async fn check_update(
    app: AppHandle,
    pending: State<'_, PendingUpdate>,
) -> CmdResult<Option<AvailableUpdate>> {
    let update = app.updater().map_err(err)?.check().await.map_err(err)?;
    let available = update.as_ref().map(|u| AvailableUpdate {
        version: u.version.clone(),
    });
    *pending.0.lock().unwrap() = update;
    Ok(available)
}

/// Downloads and installs the update `check_update` found (its signature checked against the key
/// built into worki), then restarts worki. `on_progress` gets the share done, when known.
#[worki_macros::command]
pub async fn install_update(
    app: AppHandle,
    pending: State<'_, PendingUpdate>,
    on_progress: Stream<Option<f64>>,
) -> CmdResult<()> {
    let update = pending
        .0
        .lock()
        .unwrap()
        .take()
        .ok_or("No update to install")?;
    let mut done = 0;
    update
        .download_and_install(
            |chunk, total| {
                done += chunk;
                on_progress.send(total.map(|total| done as f64 / total as f64));
            },
            || {},
        )
        .await
        .map_err(err)?;
    app.restart()
}

/// Tauri handles file drops itself, so the page sees none; this passes them on as `drag-drop`.
pub fn drag_drop(app: &AppHandle, event: &tauri::DragDropEvent) {
    use tauri::DragDropEvent::*;
    let (kind, paths, position) = match event {
        Enter { paths, position } => ("enter", paths.as_slice(), Some(position)),
        Over { position } => ("over", &[][..], Some(position)),
        Drop { paths, position } => ("drop", paths.as_slice(), Some(position)),
        Leave => ("leave", &[][..], None),
        _ => return,
    };
    let position = position.map(|p| serde_json::json!({ "x": p.x, "y": p.y }));
    app.state::<worki_app::App>().emit(
        "drag-drop",
        serde_json::json!({ "type": kind, "paths": paths, "position": position }),
    );
}

/// Runs a windowless app that only tells the user why worki can't start.
pub fn refuse_start(mut context: tauri::Context, reason: String) {
    context.config_mut().app.windows.clear();
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(move |app| {
            let handle = app.handle().clone();
            app.dialog()
                .message(reason)
                .title("worki is already running")
                .kind(MessageDialogKind::Error)
                .show(move |_| handle.exit(1));
            Ok(())
        })
        .run(context)
        .ok();
}

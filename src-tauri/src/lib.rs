mod browser;
#[cfg_attr(target_os = "macos", path = "dictation.rs")]
#[cfg_attr(target_os = "linux", path = "dictation_unsupported.rs")]
#[cfg_attr(windows, path = "dictation_unsupported.rs")]
mod dictation;
mod native;
mod openers;
mod rpc;
mod tray;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[cfg(target_os = "macos")]
use tauri::menu::{AboutMetadata, PredefinedMenuItem};
use tauri::menu::{Menu, MenuItem};
use tauri::{AppHandle, Manager, RunEvent, WindowEvent};
use tauri_plugin_opener::OpenerExt;
use worki_app::ws;

/// Opens the window at most of the screen's usable area, up to a size where more room stops
/// helping.
fn fit_to_screen(window: &tauri::WebviewWindow) {
    let Ok(Some(monitor)) = window.current_monitor() else {
        return;
    };
    let area = monitor
        .work_area()
        .size
        .to_logical::<f64>(monitor.scale_factor());
    let size = tauri::LogicalSize::new(
        (area.width * 0.9).min(1800.0),
        (area.height * 0.9).min(1120.0),
    );
    window.set_size(size).ok();
    window.center().ok();
}

const OPEN_SETTINGS: &str = "open-settings";
const SHOW_LOGS: &str = "show-logs";

/// Tauri's default menu, with worki's icon in the About panel, Settings below it and the log
/// folder under Help.
fn app_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let menu = Menu::default(app)?;
    #[cfg(target_os = "macos")]
    if let Some(app_submenu) = menu.items()?.first().and_then(|item| item.as_submenu()) {
        let info = app.package_info();
        let config = app.config();
        let about = PredefinedMenuItem::about(
            app,
            None,
            Some(AboutMetadata {
                name: Some(info.name.clone()),
                version: Some(info.version.to_string()),
                copyright: config.bundle.copyright.clone(),
                authors: config.bundle.publisher.clone().map(|p| vec![p]),
                icon: Some(tauri::include_image!("icons/128x128@2x.png")),
                ..Default::default()
            }),
        )?;
        app_submenu.remove_at(0)?;
        app_submenu.insert(&about, 0)?;
        let settings =
            MenuItem::with_id(app, OPEN_SETTINGS, "Settings…", true, Some("CmdOrCtrl+,"))?;
        app_submenu.insert(&settings, 2)?;
        app_submenu.insert(&PredefinedMenuItem::separator(app)?, 3)?;
    }
    let help = menu
        .items()?
        .iter()
        .filter_map(|item| item.as_submenu().cloned())
        .find(|submenu| submenu.text().is_ok_and(|text| text == "Help"));
    if let Some(help) = help {
        help.append(&MenuItem::with_id(
            app,
            SHOW_LOGS,
            "Show Log Folder",
            true,
            None::<&str>,
        )?)?;
    }
    Ok(menu)
}

pub(crate) const APP_NAME: &str = if cfg!(debug_assertions) {
    "worki dev"
} else {
    "worki"
};

#[allow(clippy::too_many_lines)]
pub fn run() {
    let context = tauri::generate_context!();
    let _guard = match worki_app::logging::init(&worki_app::logging::log_dir()) {
        Ok(guard) => Some(guard),
        Err(e) => {
            eprintln!("logging: {e:#}");
            None
        }
    };
    tracing::info!(
        "worki {} on {} {}",
        context.package_info().version,
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    tauri::async_runtime::set(worki_app::runtime::handle().clone());
    let _lock = match worki_app::lock_data_dir() {
        Ok(lock) => lock,
        Err(e) => {
            tracing::error!("{e:#}");
            return native::refuse_start(context, format!("{e:#}"));
        }
    };
    let core = worki_app::start().expect("starting worki");
    let mut origins = vec!["tauri://localhost".into(), "http://tauri.localhost".into()];
    if cfg!(debug_assertions) {
        origins.extend(
            context
                .config()
                .build
                .dev_url
                .as_ref()
                .map(|url| url.origin().ascii_serialization()),
        );
    }
    let ws = ws::Server::bind(
        "127.0.0.1:0",
        ws::Origins::Only(origins),
        ws::new_token(),
        COMMANDS
            .iter()
            .chain(worki_app::COMMANDS)
            .copied()
            .collect(),
    )
    .expect("binding the websocket server");
    let app = tauri::Builder::default()
        .manage(core.clone())
        .manage(core.state::<worki_app::AppState>().projects.clone())
        .manage(native::PendingUpdate::default())
        .manage(browser::BrowserAccess::default())
        .plugin(
            tauri::plugin::Builder::<tauri::Wry>::new("worki-ws")
                .js_init_script(ws.init_script().expect("reading the websocket port"))
                .build(),
        )
        .menu(app_menu)
        .on_menu_event(|app, event| {
            if event.id() == OPEN_SETTINGS {
                app.state::<worki_app::App>().emit(OPEN_SETTINGS, ());
            } else if event.id() == SHOW_LOGS {
                let dir = worki_app::logging::log_dir();
                std::fs::create_dir_all(&dir).ok();
                app.opener()
                    .open_path(dir.to_string_lossy(), None::<&str>)
                    .ok();
            }
        })
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(move |app| {
            let handle = app.handle().clone();
            let events = core.events().clone();
            let dispatch: ws::Dispatch = Arc::new(move |conn, cmd, args| {
                if COMMANDS.contains(&cmd) {
                    dispatch(handle.clone(), conn, cmd, args)
                } else {
                    worki_app::dispatch(core.clone(), conn, cmd, args)
                }
            });
            tauri::async_runtime::spawn(ws.serve(dispatch, events));
            browser::restore(app.handle());
            if let Err(e) = tray::build(app.handle()) {
                tracing::warn!("tray icon: {e}");
            }

            if let Some(window) = app.get_webview_window("main") {
                window.set_title(APP_NAME).ok();
                fit_to_screen(&window);
            }

            #[cfg(target_os = "macos")]
            if let Some(window) = app.get_webview_window("main") {
                use window_vibrancy::{
                    apply_vibrancy, NSVisualEffectMaterial, NSVisualEffectState,
                };
                apply_vibrancy(
                    &window,
                    NSVisualEffectMaterial::Sidebar,
                    Some(NSVisualEffectState::FollowsWindowActiveState),
                    None,
                )
                .ok();
            }
            Ok(())
        })
        .build(context)
        .expect("error while building worki");

    app.run(|app, event| match event {
        RunEvent::WindowEvent {
            label,
            event: WindowEvent::CloseRequested { api, .. },
            ..
        } if label == "main" && !STOPPED.load(Ordering::SeqCst) => {
            api.prevent_close();
            match app.get_webview_window(&label) {
                Some(window) if tray::keeps_running(app) && !QUITTING.load(Ordering::SeqCst) => {
                    window.hide().ok();
                }
                _ => quit(app),
            }
        }
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => show_window(app),
        RunEvent::WindowEvent {
            event: WindowEvent::DragDrop(drop),
            ..
        } => native::drag_drop(app, &drop),
        RunEvent::ExitRequested { api, .. } if !STOPPED.load(Ordering::SeqCst) => {
            api.prevent_exit();
            quit(app);
        }
        _ => {}
    });
}

pub(crate) fn show_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        window.show().ok();
        window.unminimize().ok();
        window.set_focus().ok();
    }
}

static QUITTING: AtomicBool = AtomicBool::new(false);
static STOPPED: AtomicBool = AtomicBool::new(false);

/// Shows the window while sessions end and environments stop, so the UI can show that
/// quitting is in progress, then exits.
pub(crate) fn quit(app: &AppHandle) {
    if QUITTING.swap(true, Ordering::SeqCst) {
        return;
    }
    show_window(app);
    app.state::<worki_app::App>().emit("app-quitting", ());
    let app = app.clone();
    std::thread::spawn(move || {
        worki_app::stop_everything(&app.state::<worki_app::App>());
        STOPPED.store(true, Ordering::SeqCst);
        app.exit(0);
    });
}

worki_macros::commands![
    browser::browser_access,
    browser::set_browser_access,
    browser::browser_remote,
    browser::set_browser_remote,
    openers::opener_settings,
    openers::save_opener_settings,
    openers::opener_app_from_path,
    openers::open_in_app,
    openers::app_icon,
    dictation::dictation_access,
    dictation::start_dictation,
    dictation::stop_dictation,
    dictation::cancel_dictation,
    native::ask_dialog,
    native::show_message,
    native::open_dialog,
    native::save_dialog,
    native::open_url,
    native::reveal_path,
    native::show_notification,
    native::set_badge_count,
    native::set_window_theme,
    native::check_update,
    native::install_update,
];

#[cfg(test)]
mod command_names {
    use std::collections::BTreeSet;

    fn called(source: &str) -> BTreeSet<&str> {
        let parts: Vec<&str> = source.split("(\"").collect();
        parts
            .windows(2)
            .filter(|pair| {
                let before = pair[0];
                before.rfind("call").is_some_and(|at| {
                    let rest = &before[at + 4..];
                    rest.is_empty() || (rest.starts_with('<') && rest.ends_with('>'))
                })
            })
            .filter_map(|pair| pair[1].split('"').next())
            .collect()
    }

    #[test]
    fn the_ui_and_the_demo_name_the_same_commands() {
        let commands: BTreeSet<&str> = super::COMMANDS
            .iter()
            .chain(worki_app::COMMANDS)
            .copied()
            .collect();
        let api = called(include_str!("../../ui/src/lib/api.ts"));
        assert_eq!(api, commands);
        let demo = include_str!("../../ui/src/demo/main.tsx");
        for case in demo.split("case \"").skip(1) {
            let name = case.split('"').next().unwrap_or_default();
            assert!(
                name.starts_with("plugin:") || commands.contains(name),
                "{name}"
            );
        }
    }
}

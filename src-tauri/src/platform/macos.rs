use tauri::menu::{AboutMetadata, Menu, MenuItem, PredefinedMenuItem};
use tauri::{AppHandle, RunEvent, WebviewWindow, Wry};
use window_vibrancy::{apply_vibrancy, NSVisualEffectMaterial, NSVisualEffectState};

use crate::OPEN_SETTINGS;

pub fn prepare_env() {}

/// Puts worki's icon in the About panel and Settings below it.
pub fn extend_menu(app: &AppHandle, menu: &Menu<Wry>) -> tauri::Result<()> {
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
    Ok(())
}

pub fn style_window(window: &WebviewWindow) {
    apply_vibrancy(
        window,
        NSVisualEffectMaterial::Sidebar,
        Some(NSVisualEffectState::FollowsWindowActiveState),
        None,
    )
    .ok();
}

/// Whether the user clicked the Dock icon.
pub fn is_reopen(event: &RunEvent) -> bool {
    matches!(event, RunEvent::Reopen { .. })
}

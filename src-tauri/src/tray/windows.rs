/// The notification area always shows the tray icon, so closing the window can keep worki running.
pub const HIDE_ON_CLOSE: bool = true;

/// The app icon in color, as the notification area shows icons.
pub const TEMPLATE_ICON: Option<&[u8]> = None;

pub const COPY_COMMAND: Option<&str> = Some("clip");

pub const TAILSCALE: &[&str] = &["tailscale"];

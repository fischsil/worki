/// Some desktops (GNOME without an AppIndicator extension) show no tray icon, and a hidden window
/// could not come back. So closing the window quits, as before.
pub const HIDE_ON_CLOSE: bool = false;

/// The app icon in color, as tray icons on Linux usually are.
pub const TEMPLATE_ICON: Option<&[u8]> = None;

pub const TAILSCALE: &[&str] = &["tailscale"];

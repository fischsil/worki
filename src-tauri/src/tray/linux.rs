/// Some desktops (GNOME without an AppIndicator extension) show no tray icon, and a hidden window
/// could not come back. So closing the window quits, as before.
pub const HIDE_ON_CLOSE: bool = false;

/// The app icon in color, as tray icons on Linux usually are.
pub const TEMPLATE_ICON: Option<&[u8]> = None;

/// No clipboard tool comes with every desktop, so the menu has no Copy Link: Settings has it.
pub const COPY_COMMAND: Option<&str> = None;

pub const TAILSCALE: &[&str] = &["tailscale"];

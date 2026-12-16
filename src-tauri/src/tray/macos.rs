/// The Dock icon brings the window back, so closing it can keep worki running.
pub const HIDE_ON_CLOSE: bool = true;

/// A black glyph that macOS colors for the menu bar, as Apple asks of menu bar icons.
pub const TEMPLATE_ICON: Option<&[u8]> = Some(include_bytes!("../../icons/tray-template.png"));

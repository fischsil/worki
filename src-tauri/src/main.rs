#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // An AppImage brings its own GTK, which can't load the desktop's GTK modules and says so.
    #[cfg(target_os = "linux")]
    if std::env::var_os("APPIMAGE").is_some() {
        std::env::remove_var("GTK_MODULES");
    }
    worki_desktop::run()
}

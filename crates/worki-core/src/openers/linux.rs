//! Apps on Linux are desktop entries (`.desktop` files) in the XDG data folders, which also hold
//! Flatpak's and Snap's exported apps.

use std::path::{Path, PathBuf};

use super::{slug, OpenerApp};

/// Well-known apps, by display name and desktop file names to look for (first found wins).
const KNOWN: &[(&str, &[&str])] = &[
    (
        "VS Code",
        &[
            "code.desktop",
            "code_code.desktop",
            "com.visualstudio.code.desktop",
        ],
    ),
    ("Cursor", &["cursor.desktop", "cursor_cursor.desktop"]),
    ("Zed", &["dev.zed.Zed.desktop", "zed.desktop"]),
    (
        "IntelliJ IDEA",
        &[
            "jetbrains-idea.desktop",
            "jetbrains-idea-ce.desktop",
            "intellij-idea-ultimate_intellij-idea-ultimate.desktop",
            "intellij-idea-community_intellij-idea-community.desktop",
            "com.jetbrains.IntelliJ-IDEA-Ultimate.desktop",
            "com.jetbrains.IntelliJ-IDEA-Community.desktop",
        ],
    ),
    (
        "WebStorm",
        &["jetbrains-webstorm.desktop", "webstorm_webstorm.desktop"],
    ),
    (
        "PyCharm",
        &[
            "jetbrains-pycharm.desktop",
            "jetbrains-pycharm-ce.desktop",
            "pycharm-professional_pycharm-professional.desktop",
            "pycharm-community_pycharm-community.desktop",
        ],
    ),
    (
        "RustRover",
        &["jetbrains-rustrover.desktop", "rustrover_rustrover.desktop"],
    ),
    (
        "GoLand",
        &["jetbrains-goland.desktop", "goland_goland.desktop"],
    ),
    (
        "Android Studio",
        &[
            "android-studio.desktop",
            "jetbrains-studio.desktop",
            "android-studio_android-studio.desktop",
        ],
    ),
    (
        "Terminal",
        &[
            "org.gnome.Ptyxis.desktop",
            "org.gnome.Terminal.desktop",
            "org.gnome.Console.desktop",
            "org.kde.konsole.desktop",
            "xfce4-terminal.desktop",
        ],
    ),
    ("Ghostty", &["com.mitchellh.ghostty.desktop"]),
    ("kitty", &["kitty.desktop"]),
    ("Alacritty", &["Alacritty.desktop"]),
    ("Warp", &["dev.warp.Warp.desktop"]),
    (
        "Files",
        &[
            "org.gnome.Nautilus.desktop",
            "org.kde.dolphin.desktop",
            "thunar.desktop",
            "nemo.desktop",
        ],
    ),
];

/// The XDG data folders, most specific first, plus where Flatpak and Snap export apps.
pub fn data_dirs() -> Vec<PathBuf> {
    let user = dirs::data_dir().unwrap_or_default();
    let system = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let mut dirs = vec![user.clone(), user.join("flatpak/exports/share")];
    dirs.extend(std::env::split_paths(&system));
    dirs.extend(["/var/lib/flatpak/exports/share", "/var/lib/snapd/desktop"].map(PathBuf::from));
    dirs.dedup();
    dirs
}

/// Installed well-known apps, in the order of [`KNOWN`].
pub fn detect_installed() -> Vec<OpenerApp> {
    let dirs: Vec<PathBuf> = data_dirs().iter().map(|d| d.join("applications")).collect();
    detect_in(&dirs)
}

fn detect_in(dirs: &[PathBuf]) -> Vec<OpenerApp> {
    KNOWN
        .iter()
        .filter_map(|(name, files)| {
            let path = files
                .iter()
                .flat_map(|f| dirs.iter().map(move |d| d.join(f)))
                .find(|p| DesktopEntry::read(p).is_some())?;
            Some(OpenerApp {
                id: slug(name),
                name: (*name).into(),
                path,
            })
        })
        .collect()
}

/// The entry's `Name`, else the file name without `.desktop`.
pub fn app_name(path: &Path) -> String {
    DesktopEntry::read(path)
        .map(|e| e.name)
        .or_else(|| path.file_stem().map(|s| s.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "App".into())
}

pub fn is_terminal(path: &Path) -> bool {
    DesktopEntry::read(path).is_some_and(|e| e.terminal_emulator)
}

/// Whether `path` is a desktop entry for an app worki can start.
pub fn is_app(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "desktop") && DesktopEntry::read(path).is_some()
}

/// The parts of a desktop entry worki uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopEntry {
    pub name: String,
    /// `Exec`, split into arguments, field codes still in.
    pub exec: Vec<String>,
    pub icon: Option<String>,
    pub terminal_emulator: bool,
    pub file_manager: bool,
}

impl DesktopEntry {
    /// The `[Desktop Entry]` group of `path`, if it is an application worki can start.
    pub fn read(path: &Path) -> Option<Self> {
        Self::parse(&std::fs::read_to_string(path).ok()?)
    }

    fn parse(text: &str) -> Option<Self> {
        let mut in_entry = false;
        let (mut name, mut exec, mut icon, mut categories) = (None, None, None, String::new());
        let mut hidden = false;
        for line in text.lines().map(str::trim) {
            if line.starts_with('[') {
                in_entry = line == "[Desktop Entry]";
                continue;
            }
            let Some((key, value)) = line.split_once('=').filter(|_| in_entry) else {
                continue;
            };
            match key.trim() {
                "Name" => name = Some(value.trim().to_owned()),
                "Exec" => exec = Some(split_exec(value.trim())),
                "Icon" => icon = Some(value.trim().to_owned()),
                "Categories" => categories = value.to_owned(),
                "Type" => hidden |= value.trim() != "Application",
                "Hidden" => hidden |= value.trim() == "true",
                _ => {}
            }
        }
        let exec = exec.filter(|e| !e.is_empty() && !hidden)?;
        let category = |c: &str| categories.split(';').any(|x| x == c);
        Some(Self {
            name: name?,
            exec,
            icon: icon.filter(|i| !i.is_empty()),
            terminal_emulator: category("TerminalEmulator"),
            file_manager: category("FileManager"),
        })
    }

    /// `Exec` with `targets` in place of its file and URL field codes (or after it when it has
    /// none) and the other field codes removed.
    pub fn command(&self, path: &Path, targets: &[&Path]) -> Vec<String> {
        let targets: Vec<String> = targets.iter().map(|t| t.display().to_string()).collect();
        let mut used = false;
        let mut args = Vec::new();
        for arg in &self.exec {
            match arg.as_str() {
                "%f" | "%u" => {
                    used = true;
                    args.extend(targets.first().cloned());
                }
                "%F" | "%U" => {
                    used = true;
                    args.extend(targets.iter().cloned());
                }
                "%i" => {
                    if let Some(icon) = &self.icon {
                        args.extend(["--icon".to_owned(), icon.clone()]);
                    }
                }
                "%c" => args.push(self.name.clone()),
                "%k" => args.push(path.display().to_string()),
                _ => args.push(expand_inline(arg, &self.name, path)),
            }
        }
        if !used {
            args.extend(targets);
        }
        args
    }

    /// `Exec` without any field codes: how to start the app with nothing open.
    pub fn program(&self) -> Vec<String> {
        self.exec
            .iter()
            .filter(|a| !(a.len() == 2 && a.starts_with('%')))
            .map(|a| expand_inline(a, &self.name, Path::new("")))
            .collect()
    }
}

/// Field codes inside a longer argument: `%%` becomes `%`, `%c` and `%k` are replaced, others go.
fn expand_inline(arg: &str, name: &str, path: &Path) -> String {
    let mut out = String::new();
    let mut chars = arg.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('%') => out.push('%'),
            Some('c') => out.push_str(name),
            Some('k') => out.push_str(&path.to_string_lossy()),
            _ => {}
        }
    }
    out
}

/// Splits an `Exec` value into arguments: spaces separate them, double quotes group them, and
/// inside quotes a backslash escapes `"`, `` ` ``, `$` and `\`.
fn split_exec(value: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut arg = String::new();
    let (mut quoted, mut started) = (false, false);
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                quoted = !quoted;
                started = true;
            }
            '\\' if quoted => arg.extend(chars.next()),
            ' ' | '\t' if !quoted => {
                if started || !arg.is_empty() {
                    args.push(std::mem::take(&mut arg));
                }
                started = false;
            }
            _ => arg.push(c),
        }
    }
    if started || !arg.is_empty() {
        args.push(arg);
    }
    args
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::openers::app_from_path;

    const CODE: &str = "[Desktop Entry]\nName=Visual Studio Code\nExec=/usr/share/code/code %F\n\
                        Icon=vscode\nType=Application\nCategories=Utility;TextEditor;\n\n\
                        [Desktop Action new-empty-window]\nName=New Empty Window\nExec=code --new-window %F\n";

    #[test]
    fn reads_the_desktop_entry_group_only() {
        let entry = DesktopEntry::parse(CODE).unwrap();
        assert_eq!(entry.name, "Visual Studio Code");
        assert_eq!(entry.exec, ["/usr/share/code/code", "%F"]);
        assert_eq!(entry.icon.as_deref(), Some("vscode"));
        assert!(!entry.terminal_emulator && !entry.file_manager);
        assert!(DesktopEntry::parse("[Desktop Entry]\nName=x\nExec=x\nHidden=true\n").is_none());
        assert!(DesktopEntry::parse("[Desktop Entry]\nName=x\nExec=x\nType=Link\n").is_none());
    }

    #[test]
    fn puts_targets_in_place_of_field_codes() {
        let entry = DesktopEntry::parse(CODE).unwrap();
        let (wt, file) = (Path::new("/w/a b"), Path::new("/w/a b/x.rs"));
        let path = Path::new("/usr/share/applications/code.desktop");
        assert_eq!(
            entry.command(path, &[wt, file]),
            ["/usr/share/code/code", "/w/a b", "/w/a b/x.rs"]
        );
        let flatpak = DesktopEntry::parse(
            "[Desktop Entry]\nName=Zed\nExec=/usr/bin/flatpak run --file-forwarding dev.zed.Zed @@u %U @@\n",
        )
        .unwrap();
        assert_eq!(
            flatpak.command(path, &[wt]),
            [
                "/usr/bin/flatpak",
                "run",
                "--file-forwarding",
                "dev.zed.Zed",
                "@@u",
                "/w/a b",
                "@@"
            ]
        );
        let plain = DesktopEntry::parse("[Desktop Entry]\nName=Ptyxis\nExec=ptyxis --new-window\n")
            .unwrap();
        assert_eq!(
            plain.command(path, &[wt]),
            ["ptyxis", "--new-window", "/w/a b"]
        );
        assert_eq!(plain.program(), ["ptyxis", "--new-window"]);
    }

    #[test]
    fn splits_quoted_exec_values() {
        assert_eq!(
            split_exec(r#""/opt/My App/app" --title "say \"hi\"" 100%% %U"#),
            ["/opt/My App/app", "--title", r#"say "hi""#, "100%%", "%U"]
        );
        assert_eq!(expand_inline("100%%", "x", Path::new("")), "100%");
        assert_eq!(split_exec(r#"app """#), ["app", ""]);
    }

    #[test]
    fn detects_apps_in_given_folders() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("code.desktop"), CODE).unwrap();
        std::fs::write(
            dir.path().join("org.gnome.Ptyxis.desktop"),
            "[Desktop Entry]\nName=Ptyxis\nExec=ptyxis --new-window\nCategories=System;TerminalEmulator;\n",
        )
        .unwrap();
        let apps = detect_in(&[dir.path().to_path_buf()]);
        let names: Vec<_> = apps.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["VS Code", "Terminal"]);
        assert!(is_terminal(&apps[1].path) && !is_terminal(&apps[0].path));
        assert!(is_app(&apps[0].path));
        let picked = app_from_path(&apps[0].path);
        assert_eq!(picked.name, "Visual Studio Code");
    }
}

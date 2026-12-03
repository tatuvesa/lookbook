//! Detecting the desktop, reading the active themes, and applying new ones the way that
//! desktop expects.
//!
//! Every desktop keeps the active icon and cursor theme in a different place, and many
//! apps read the shared places (gsettings, GTK's settings.ini, ~/.icons/default) no
//! matter which desktop they run on. So applying always updates the shared places, then
//! whatever the detected desktop itself uses.
//!
//! When DankMaterialShell (DMS) is running it owns these settings and rewrites them, so
//! the change goes only through DMS, which then updates everything else itself.
//!
//! Everything here can block (it runs commands), so call it from a worker thread.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const IFACE: &str = "org.gnome.desktop.interface";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Desktop {
    Dms,
    Gnome,
    Kde,
    Xfce,
    Cinnamon,
    Mate,
    Cosmic,
    Hyprland,
    Sway,
    Niri,
    Other,
}

impl Desktop {
    pub const ALL: [Desktop; 11] = [
        Desktop::Dms,
        Desktop::Gnome,
        Desktop::Kde,
        Desktop::Xfce,
        Desktop::Cinnamon,
        Desktop::Mate,
        Desktop::Cosmic,
        Desktop::Hyprland,
        Desktop::Sway,
        Desktop::Niri,
        Desktop::Other,
    ];

    /// The name `from_name` accepts.
    pub fn key(self) -> &'static str {
        match self {
            Desktop::Dms => "dms",
            Desktop::Gnome => "gnome",
            Desktop::Kde => "kde",
            Desktop::Xfce => "xfce",
            Desktop::Cinnamon => "cinnamon",
            Desktop::Mate => "mate",
            Desktop::Cosmic => "cosmic",
            Desktop::Hyprland => "hyprland",
            Desktop::Sway => "sway",
            Desktop::Niri => "niri",
            Desktop::Other => "other",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Desktop::Dms => "DankMaterialShell",
            Desktop::Gnome => "GNOME",
            Desktop::Kde => "KDE Plasma",
            Desktop::Xfce => "Xfce",
            Desktop::Cinnamon => "Cinnamon",
            Desktop::Mate => "MATE",
            Desktop::Cosmic => "COSMIC",
            Desktop::Hyprland => "Hyprland",
            Desktop::Sway => "Sway",
            Desktop::Niri => "niri",
            Desktop::Other => "this desktop",
        }
    }

    /// Parses a name as used by `LOOKBOOK_DESKTOP` and `--desktop`.
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name.trim().to_lowercase().as_str() {
            "dms" => Desktop::Dms,
            "gnome" => Desktop::Gnome,
            "kde" | "plasma" => Desktop::Kde,
            "xfce" => Desktop::Xfce,
            "cinnamon" => Desktop::Cinnamon,
            "mate" => Desktop::Mate,
            "cosmic" => Desktop::Cosmic,
            "hyprland" => Desktop::Hyprland,
            "sway" => Desktop::Sway,
            "niri" => Desktop::Niri,
            "other" => Desktop::Other,
            _ => return None,
        })
    }
}

/// The desktop this session runs. `LOOKBOOK_DESKTOP` overrides the detection.
pub fn detect() -> Desktop {
    if let Some(d) = std::env::var("LOOKBOOK_DESKTOP").ok().and_then(|s| Desktop::from_name(&s)) {
        return d;
    }
    if dms_running() {
        return Desktop::Dms;
    }
    detect_from(
        &std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default(),
        |k| std::env::var_os(k).is_some_and(|v| !v.is_empty()),
    )
}

/// Detection from `XDG_CURRENT_DESKTOP` (e.g. "KDE", "ubuntu:GNOME", "X-Cinnamon"), falling
/// back to compositor sockets in the environment.
pub fn detect_from(current_desktop: &str, has_env: impl Fn(&str) -> bool) -> Desktop {
    for token in current_desktop.split(':').map(|t| t.trim().to_lowercase()) {
        return match token.as_str() {
            "kde" => Desktop::Kde,
            "xfce" => Desktop::Xfce,
            "x-cinnamon" | "cinnamon" => Desktop::Cinnamon,
            "mate" => Desktop::Mate,
            "cosmic" => Desktop::Cosmic,
            "gnome" | "gnome-classic" | "gnome-flashback" | "budgie" | "pantheon" | "unity" => {
                Desktop::Gnome
            }
            "hyprland" => Desktop::Hyprland,
            "sway" => Desktop::Sway,
            "niri" => Desktop::Niri,
            _ => continue,
        };
    }
    if has_env("HYPRLAND_INSTANCE_SIGNATURE") {
        Desktop::Hyprland
    } else if has_env("SWAYSOCK") {
        Desktop::Sway
    } else if has_env("NIRI_SOCKET") {
        Desktop::Niri
    } else {
        Desktop::Other
    }
}

// --- Small helpers ---------------------------------------------------------------------

fn run(cmd: &str, args: &[&str]) -> Result<String, String> {
    run_cmd(Command::new(cmd).args(args), cmd)
}

fn run_cmd(command: &mut Command, cmd: &str) -> Result<String, String> {
    let out = command.output().map_err(|e| format!("could not run {cmd}: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if out.status.success() {
        return Ok(stdout);
    }
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    let detail = [stderr, stdout].into_iter().find(|s| !s.is_empty()).unwrap_or_else(|| {
        match out.status.code() {
            Some(code) => format!("exited with status {code}"),
            None => "crashed".into(),
        }
    });
    Err(format!("{cmd} failed: {detail}"))
}

/// Runs one of Plasma's helper tools. They are Qt programs that abort without a display,
/// so outside a graphical session (e.g. over SSH) they run with Qt's offscreen platform.
fn run_kde_tool(tool: &str, args: &[&str]) -> Result<String, String> {
    let mut command = Command::new(tool);
    command.args(args);
    let has_display = ["WAYLAND_DISPLAY", "DISPLAY"]
        .iter()
        .any(|k| std::env::var_os(k).is_some_and(|v| !v.is_empty()));
    if !has_display {
        command.env("QT_QPA_PLATFORM", "offscreen");
    }
    run_cmd(&mut command, tool)
}

/// A command from PATH, or the first of `extra` paths that exists (for helpers that live
/// outside PATH, like Plasma's libexec tools).
fn find_tool(name: &str, extra: &[&str]) -> Option<String> {
    let in_path = std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|d| d.join(name))
            .find(|p| p.is_file())
    });
    in_path
        .or_else(|| extra.iter().map(PathBuf::from).find(|p| p.is_file()))
        .map(|p| p.to_string_lossy().to_string())
}

fn config_dir() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| home().join(".config"))
}

fn home() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"))
}

fn unquote(s: &str) -> String {
    let s = s.trim();
    let s = s
        .strip_prefix('\'')
        .and_then(|s| s.strip_suffix('\''))
        .or_else(|| s.strip_prefix('"').and_then(|s| s.strip_suffix('"')))
        .unwrap_or(s);
    s.to_string()
}

fn gsettings_get(schema: &str, key: &str) -> Option<String> {
    run("gsettings", &["get", schema, key])
        .ok()
        .map(|v| unquote(&v))
        .filter(|v| !v.is_empty())
}

fn gsettings_set(schema: &str, key: &str, value: &str) -> Result<(), String> {
    run("gsettings", &["set", schema, key, value]).map(|_| ())
}

/// Reads `key` from `[section]` of an ini-style file. Handles KDE's `key[$e]=` form.
pub fn ini_get(path: &Path, section: &str, key: &str) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    let header = format!("[{section}]");
    let mut in_section = false;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            in_section = t == header;
        } else if in_section {
            if let Some((k, v)) = t.split_once('=') {
                let k = k.trim();
                let k = k.split_once("[$").map(|(k, _)| k).unwrap_or(k);
                if k == key {
                    return Some(v.trim().to_string()).filter(|v| !v.is_empty());
                }
            }
        }
    }
    None
}

/// Sets `key=value` inside `[section]` of an ini-style file, keeping everything else and
/// creating what is missing.
pub fn set_ini_key(path: &Path, section: &str, key: &str, value: &str) -> Result<(), String> {
    let text = fs::read_to_string(path).unwrap_or_default();
    let header = format!("[{section}]");
    let line_kv = format!("{key}={value}");
    let mut out: Vec<String> = Vec::new();
    let (mut in_section, mut found_section, mut done) = (false, false, false);
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            if in_section && !done {
                // Insert before the blank lines that end the section.
                let at = out.iter().rposition(|l| !l.trim().is_empty()).map_or(0, |i| i + 1);
                out.insert(at, line_kv.clone());
                done = true;
            }
            in_section = t == header;
            found_section |= in_section;
        } else if in_section && !done {
            if let Some((k, _)) = t.split_once('=') {
                let k = k.trim();
                if k.split_once("[$").map(|(k, _)| k).unwrap_or(k) == key {
                    out.push(line_kv.clone());
                    done = true;
                    continue;
                }
            }
        }
        out.push(line.to_string());
    }
    if in_section && !done {
        out.push(line_kv);
    } else if !found_section {
        if out.last().is_some_and(|l| !l.trim().is_empty()) {
            out.push(String::new());
        }
        out.push(header);
        out.push(line_kv);
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    fs::write(path, out.join("\n") + "\n").map_err(|e| format!("{}: {e}", path.display()))
}

fn gtk_ini_paths() -> Vec<PathBuf> {
    let cfg = config_dir();
    vec![cfg.join("gtk-3.0/settings.ini"), cfg.join("gtk-4.0/settings.ini")]
}

fn gtk_ini_get(key: &str) -> Option<String> {
    gtk_ini_paths().iter().find_map(|p| ini_get(p, "Settings", key))
}

/// `~/.icons/default/index.theme`, the cursor X11 apps fall back to. Only returned when
/// it is safe to edit: not a link to (or a copy of) a real theme.
fn default_cursor_index() -> Option<PathBuf> {
    let dir = home().join(".icons/default");
    if fs::symlink_metadata(&dir).is_ok_and(|m| m.file_type().is_symlink()) {
        return None;
    }
    let index = dir.join("index.theme");
    if ini_get(&index, "Icon Theme", "Directories").is_some() || dir.join("cursors").exists() {
        return None;
    }
    Some(index)
}

fn xfconf_get(prop: &str) -> Option<String> {
    run("xfconf-query", &["-c", "xsettings", "-p", prop]).ok().filter(|v| !v.is_empty())
}

fn xfconf_set(prop: &str, kind: &str, value: &str) -> Result<(), String> {
    run("xfconf-query", &["-c", "xsettings", "-p", prop, "-n", "-t", kind, "-s", value]).map(|_| ())
}

fn cosmic_icon_file() -> PathBuf {
    config_dir().join("cosmic/com.system76.CosmicTk/v1/icon_theme")
}

// --- DankMaterialShell ------------------------------------------------------------------

fn dms_settings_path() -> PathBuf {
    config_dir().join("DankMaterialShell/settings.json")
}

fn dms_get(key: &str) -> Option<String> {
    run("dms", &["ipc", "call", "settings", "get", key]).ok()
}

/// DMS is installed, configured and answering IPC calls.
fn dms_running() -> bool {
    dms_settings_path().is_file() && dms_get("iconThemeDark").is_some_and(|v| v.starts_with('"'))
}

fn dms_set(key: &str, value: &str) -> Result<(), String> {
    let out = run("dms", &["ipc", "call", "settings", "set", key, value])?;
    if out.contains("SUCCESS") {
        Ok(())
    } else {
        Err(format!("DMS refused {key}: {out}"))
    }
}

fn dms_cursor_settings() -> Option<serde_json::Value> {
    let text = fs::read_to_string(dms_settings_path()).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    v.get("cursorSettings").cloned()
}

// --- Reading the active themes -----------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Current {
    pub icon_theme: String,
    pub cursor_theme: String,
    pub cursor_size: i32,
}

pub fn current(desktop: Desktop) -> Current {
    // The shared places first; most desktops keep them in sync.
    let mut c = Current {
        icon_theme: gsettings_get(IFACE, "icon-theme")
            .or_else(|| gtk_ini_get("gtk-icon-theme-name"))
            .unwrap_or_default(),
        cursor_theme: gsettings_get(IFACE, "cursor-theme")
            .or_else(|| gtk_ini_get("gtk-cursor-theme-name"))
            .or_else(|| default_cursor_index().and_then(|p| ini_get(&p, "Icon Theme", "Inherits")))
            .unwrap_or_default(),
        cursor_size: gsettings_get(IFACE, "cursor-size")
            .or_else(|| gtk_ini_get("gtk-cursor-theme-size"))
            .and_then(|s| s.parse().ok())
            .unwrap_or(24),
    };
    let set = |field: &mut String, v: Option<String>| {
        if let Some(v) = v {
            *field = v;
        }
    };
    match desktop {
        Desktop::Dms => {
            set(
                &mut c.icon_theme,
                dms_get("iconTheme").map(|v| unquote(&v)).filter(|v| v != "System Default"),
            );
            if let Some(cs) = dms_cursor_settings() {
                set(
                    &mut c.cursor_theme,
                    cs["theme"].as_str().filter(|t| *t != "System Default").map(String::from),
                );
                if let Some(s) = cs["size"].as_i64() {
                    c.cursor_size = s as i32;
                }
            }
        }
        Desktop::Kde => {
            let cfg = config_dir();
            c.icon_theme = ini_get(&cfg.join("kdeglobals"), "Icons", "Theme").unwrap_or("breeze".into());
            c.cursor_theme = ini_get(&cfg.join("kcminputrc"), "Mouse", "cursorTheme")
                .unwrap_or("breeze_cursors".into());
            c.cursor_size = ini_get(&cfg.join("kcminputrc"), "Mouse", "cursorSize")
                .and_then(|s| s.parse().ok())
                .unwrap_or(24);
        }
        Desktop::Xfce => {
            set(&mut c.icon_theme, xfconf_get("/Net/IconThemeName"));
            set(&mut c.cursor_theme, xfconf_get("/Gtk/CursorThemeName"));
            if let Some(s) = xfconf_get("/Gtk/CursorThemeSize").and_then(|s| s.parse().ok()) {
                c.cursor_size = s;
            }
        }
        Desktop::Cinnamon => {
            let schema = "org.cinnamon.desktop.interface";
            set(&mut c.icon_theme, gsettings_get(schema, "icon-theme"));
            set(&mut c.cursor_theme, gsettings_get(schema, "cursor-theme"));
            if let Some(s) = gsettings_get(schema, "cursor-size").and_then(|s| s.parse().ok()) {
                c.cursor_size = s;
            }
        }
        Desktop::Mate => {
            set(&mut c.icon_theme, gsettings_get("org.mate.interface", "icon-theme"));
            let mouse = "org.mate.peripherals-mouse";
            set(&mut c.cursor_theme, gsettings_get(mouse, "cursor-theme"));
            if let Some(s) = gsettings_get(mouse, "cursor-size").and_then(|s| s.parse().ok()) {
                c.cursor_size = s;
            }
        }
        Desktop::Cosmic => {
            set(
                &mut c.icon_theme,
                fs::read_to_string(cosmic_icon_file()).ok().map(|s| unquote(&s)).filter(|s| !s.is_empty()),
            );
        }
        Desktop::Gnome | Desktop::Hyprland | Desktop::Sway | Desktop::Niri | Desktop::Other => {}
    }
    c
}

// --- Applying ----------------------------------------------------------------------------

pub struct Applied {
    /// Finishes "Applied <theme> …", e.g. "for KDE Plasma".
    pub how: String,
    /// Something the user should know, such as a config file that will undo the change.
    pub warning: Option<String>,
}

pub fn apply_icon_theme(desktop: Desktop, id: &str) -> Result<Applied, String> {
    if desktop == Desktop::Dms {
        dms_set("iconThemeDark", id)?;
        // With separate light/dark icon themes turned on, set both so the change shows.
        if dms_get("iconThemePerMode").as_deref() == Some("true") {
            dms_set("iconThemeLight", id)?;
        }
        return Ok(Applied { how: "through DankMaterialShell".into(), warning: None });
    }

    // Shared places, read by GTK and Qt apps on any desktop.
    let gsettings = gsettings_set(IFACE, "icon-theme", id);
    for p in gtk_ini_paths() {
        set_ini_key(&p, "Settings", "gtk-icon-theme-name", id)?;
    }
    let cfg = config_dir();
    for qt in ["qt5ct/qt5ct.conf", "qt6ct/qt6ct.conf"] {
        let p = cfg.join(qt);
        if p.is_file() {
            set_ini_key(&p, "Appearance", "icon_theme", id)?;
        }
    }

    match desktop {
        Desktop::Gnome => gsettings?,
        Desktop::Kde => {
            let changeicons = find_tool(
                "plasma-changeicons",
                &["/usr/lib/plasma-changeicons", "/usr/libexec/plasma-changeicons"],
            );
            match changeicons {
                Some(tool) => {
                    run_kde_tool(&tool, &[id])?;
                }
                None => {
                    set_ini_key(&cfg.join("kdeglobals"), "Icons", "Theme", id)?;
                    // Tell running KDE apps that the icons changed (4 = IconChanged).
                    let _ = run(
                        "dbus-send",
                        &["--session", "--type=signal", "/KGlobalSettings",
                          "org.kde.KGlobalSettings.notifyChange", "int32:4", "int32:0"],
                    );
                }
            }
        }
        Desktop::Xfce => xfconf_set("/Net/IconThemeName", "string", id)?,
        Desktop::Cinnamon => gsettings_set("org.cinnamon.desktop.interface", "icon-theme", id)?,
        Desktop::Mate => gsettings_set("org.mate.interface", "icon-theme", id)?,
        Desktop::Cosmic => {
            let f = cosmic_icon_file();
            if let Some(p) = f.parent() {
                fs::create_dir_all(p).map_err(|e| e.to_string())?;
            }
            fs::write(&f, format!("\"{id}\"\n")).map_err(|e| e.to_string())?;
        }
        // No desktop-specific place: the shared ones above are what apps read.
        Desktop::Hyprland | Desktop::Sway | Desktop::Niri | Desktop::Other | Desktop::Dms => {}
    }
    Ok(Applied { how: format!("for {}", desktop.label()), warning: None })
}

pub fn apply_cursor_theme(desktop: Desktop, id: &str, size: i32) -> Result<Applied, String> {
    let size_s = size.to_string();
    if desktop == Desktop::Dms {
        // DMS can't take objects over IPC, but it watches its settings file and applies
        // changes to it straight away. Rewritten in place so the watch survives.
        let path = dms_settings_path();
        let text = fs::read_to_string(&path).map_err(|e| e.to_string())?;
        let mut v: serde_json::Value =
            serde_json::from_str(&text).map_err(|e| format!("DMS settings: {e}"))?;
        let obj = v.as_object_mut().ok_or("DMS settings file is not an object")?;
        let cs = obj.entry("cursorSettings").or_insert_with(|| serde_json::json!({}));
        if !cs.is_object() {
            *cs = serde_json::json!({});
        }
        cs["theme"] = serde_json::json!(id);
        cs["size"] = serde_json::json!(size);
        let out = serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?;
        fs::write(&path, out + "\n").map_err(|e| e.to_string())?;
        return Ok(Applied { how: "through DankMaterialShell".into(), warning: None });
    }

    // Shared places.
    let gsettings = gsettings_set(IFACE, "cursor-theme", id)
        .and_then(|_| gsettings_set(IFACE, "cursor-size", &size_s));
    for p in gtk_ini_paths() {
        set_ini_key(&p, "Settings", "gtk-cursor-theme-name", id)?;
        set_ini_key(&p, "Settings", "gtk-cursor-theme-size", &size_s)?;
    }
    if let Some(index) = default_cursor_index() {
        set_ini_key(&index, "Icon Theme", "Inherits", id)?;
    }

    let mut how = format!("for {}", desktop.label());
    match desktop {
        Desktop::Gnome => gsettings?,
        Desktop::Kde => {
            let kcminputrc = config_dir().join("kcminputrc");
            set_ini_key(&kcminputrc, "Mouse", "cursorSize", &size_s)?;
            let applied_live = match find_tool("plasma-apply-cursortheme", &[]) {
                Some(tool) => match run_kde_tool(&tool, &[id]) {
                    Ok(_) => true,
                    // Re-applying the active theme (e.g. to change only the size) is
                    // reported as an error, but the size is already saved.
                    Err(e) if e.contains("already") => {
                        how.push_str(". The new size shows after you log out and back in");
                        true
                    }
                    // Plasma refuses themes marked hidden (Adwaita is one), but still
                    // loads them at login when they are set in its config.
                    Err(e) if e.contains("Could not find theme") => false,
                    Err(e) => return Err(e),
                },
                None => false,
            };
            if !applied_live {
                set_ini_key(&kcminputrc, "Mouse", "cursorTheme", id)?;
                how.push_str(". Log out and back in to see it everywhere");
            }
        }
        Desktop::Xfce => {
            xfconf_set("/Gtk/CursorThemeName", "string", id)?;
            xfconf_set("/Gtk/CursorThemeSize", "int", &size_s)?;
        }
        Desktop::Cinnamon => {
            gsettings_set("org.cinnamon.desktop.interface", "cursor-theme", id)?;
            gsettings_set("org.cinnamon.desktop.interface", "cursor-size", &size_s)?;
        }
        Desktop::Mate => {
            gsettings_set("org.mate.peripherals-mouse", "cursor-theme", id)?;
            gsettings_set("org.mate.peripherals-mouse", "cursor-size", &size_s)?;
        }
        Desktop::Hyprland => {
            run("hyprctl", &["setcursor", id, &size_s])?;
        }
        Desktop::Sway => {
            run("swaymsg", &["seat", "*", "xcursor_theme", id, &size_s])?;
        }
        Desktop::Niri | Desktop::Cosmic | Desktop::Other | Desktop::Dms => {
            how.push_str(". Log out and back in to see it everywhere");
        }
    }
    let warning = cursor_pin_warning(desktop, id, &config_dir(), std::env::var("XCURSOR_THEME").ok());
    Ok(Applied { how, warning })
}

/// Config files that can pin a cursor theme for a compositor, and what to look for.
fn pin_sources(desktop: Desktop, cfg: &Path) -> (Vec<PathBuf>, &'static [&'static str]) {
    fn files_in(dir: &Path, exts: &[&str], depth: u32, out: &mut Vec<PathBuf>) {
        let Ok(entries) = fs::read_dir(dir) else { return };
        let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
        entries.sort();
        for p in entries {
            if p.is_dir() {
                if depth > 0 && !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.')) {
                    files_in(&p, exts, depth - 1, out);
                }
            } else if exts.is_empty()
                || p.extension().and_then(|e| e.to_str()).is_some_and(|e| exts.contains(&e))
            {
                out.push(p);
            }
        }
    }
    let mut files = Vec::new();
    match desktop {
        Desktop::Hyprland => {
            files_in(&cfg.join("hypr"), &["conf", "lua"], 2, &mut files);
            (files, &["XCURSOR_THEME", "HYPRCURSOR_THEME", "setcursor"])
        }
        Desktop::Sway => {
            files.push(cfg.join("sway/config"));
            files_in(&cfg.join("sway/config.d"), &[], 1, &mut files);
            (files, &["xcursor_theme"])
        }
        Desktop::Niri => {
            files.push(cfg.join("niri/config.kdl"));
            (files, &["xcursor-theme"])
        }
        _ => (files, &[]),
    }
}

/// A warning when something will put a different cursor back: a compositor config line,
/// or `XCURSOR_THEME` in the session environment.
pub fn cursor_pin_warning(
    desktop: Desktop,
    id: &str,
    cfg: &Path,
    env_theme: Option<String>,
) -> Option<String> {
    let (files, needles) = pin_sources(desktop, cfg);
    for file in files {
        let Ok(text) = fs::read_to_string(&file) else { continue };
        for (n, line) in text.lines().enumerate() {
            let t = line.trim();
            if t.starts_with('#') || t.starts_with("--") || t.starts_with("//") {
                continue;
            }
            if needles.iter().any(|nd| t.contains(nd)) && !t.contains(id) {
                return Some(format!(
                    "Your {} config also sets a cursor theme, and it takes over again the next time you log in:\n\n{}, line {}:\n{}\n\nChange that line to keep this cursor.",
                    desktop.label(),
                    file.display(),
                    n + 1,
                    t
                ));
            }
        }
    }
    // Plasma sets XCURSOR_THEME itself from its own settings; "default" follows
    // ~/.icons/default, which was just updated.
    let env_theme = env_theme.filter(|e| !e.is_empty() && e != "default" && e != id);
    if desktop != Desktop::Kde {
        if let Some(env) = env_theme {
            return Some(format!(
                "Your session sets XCURSOR_THEME={env}, so some apps keep using that cursor until it is changed where it is set (your compositor config, ~/.config/environment.d, or a shell profile)."
            ));
        }
    }
    None
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Tests that change environment variables must not run at the same time.
    pub static ENV_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn detects_desktops() {
        let none = |_: &str| false;
        assert_eq!(detect_from("KDE", none), Desktop::Kde);
        assert_eq!(detect_from("ubuntu:GNOME", none), Desktop::Gnome);
        assert_eq!(detect_from("Budgie:GNOME", none), Desktop::Gnome);
        assert_eq!(detect_from("X-Cinnamon", none), Desktop::Cinnamon);
        assert_eq!(detect_from("XFCE", none), Desktop::Xfce);
        assert_eq!(detect_from("MATE", none), Desktop::Mate);
        assert_eq!(detect_from("COSMIC", none), Desktop::Cosmic);
        assert_eq!(detect_from("Hyprland", none), Desktop::Hyprland);
        assert_eq!(detect_from("sway", none), Desktop::Sway);
        assert_eq!(detect_from("niri", none), Desktop::Niri);
        assert_eq!(detect_from("", |k| k == "SWAYSOCK"), Desktop::Sway);
        assert_eq!(detect_from("wlroots", |k| k == "HYPRLAND_INSTANCE_SIGNATURE"), Desktop::Hyprland);
        assert_eq!(detect_from("", none), Desktop::Other);
    }

    #[test]
    fn ini_editing_keeps_other_content() {
        let dir = tempdir("ini");
        let p = dir.join("kdeglobals");
        fs::write(&p, "[General]\nfoo=1\n\n[Icons]\nTheme[$e]=breeze\nOther=x\n\n[KDE]\nbar=2\n").unwrap();
        set_ini_key(&p, "Icons", "Theme", "Papirus").unwrap();
        set_ini_key(&p, "KDE", "baz", "3").unwrap();
        set_ini_key(&p, "General", "new", "y").unwrap();
        set_ini_key(&p, "Mouse", "cursorSize", "32").unwrap();
        let text = fs::read_to_string(&p).unwrap();
        assert_eq!(
            text,
            "[General]\nfoo=1\nnew=y\n\n[Icons]\nTheme=Papirus\nOther=x\n\n[KDE]\nbar=2\nbaz=3\n\n[Mouse]\ncursorSize=32\n"
        );
        assert_eq!(ini_get(&p, "Icons", "Theme").as_deref(), Some("Papirus"));
        assert_eq!(ini_get(&p, "Icons", "Missing"), None);
        // A file that does not exist yet.
        let fresh = dir.join("sub/settings.ini");
        set_ini_key(&fresh, "Settings", "gtk-icon-theme-name", "Hatter").unwrap();
        assert_eq!(fs::read_to_string(&fresh).unwrap(), "[Settings]\ngtk-icon-theme-name=Hatter\n");
    }

    #[test]
    fn warns_about_pinned_cursors() {
        let cfg = tempdir("pins");
        fs::create_dir_all(cfg.join("hypr/conf.d")).unwrap();
        fs::write(cfg.join("hypr/hyprland.conf"), "# env = XCURSOR_THEME,Old\nmonitor=,preferred,auto,1\n").unwrap();
        assert!(cursor_pin_warning(Desktop::Hyprland, "New", &cfg, None).is_none());
        fs::write(cfg.join("hypr/conf.d/env.conf"), "env = XCURSOR_THEME,Bibata\n").unwrap();
        let w = cursor_pin_warning(Desktop::Hyprland, "New", &cfg, None).unwrap();
        assert!(w.contains("env.conf, line 1") && w.contains("Bibata"), "{w}");
        // Already pinned to the new theme: nothing to warn about.
        assert!(cursor_pin_warning(Desktop::Hyprland, "Bibata", &cfg, None).is_none());

        fs::create_dir_all(cfg.join("niri")).unwrap();
        fs::write(cfg.join("niri/config.kdl"), "cursor {\n    xcursor-theme \"Adwaita\"\n}\n").unwrap();
        assert!(cursor_pin_warning(Desktop::Niri, "Sweet", &cfg, None).is_some());

        // Session environment.
        assert!(cursor_pin_warning(Desktop::Gnome, "Sweet", &cfg, Some("Old".into())).is_some());
        assert!(cursor_pin_warning(Desktop::Gnome, "Sweet", &cfg, Some("default".into())).is_none());
        assert!(cursor_pin_warning(Desktop::Kde, "Sweet", &cfg, Some("Old".into())).is_none());
    }

    pub fn tempdir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("lookbook-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// A fake home with stub commands that only log their arguments, so desktop backends
    /// can be exercised without touching the real session. Real `gsettings` is used with
    /// its keyfile backend, which writes inside the fake home.
    struct Sandbox {
        root: PathBuf,
        log: PathBuf,
    }

    impl Sandbox {
        fn new(name: &str) -> Self {
            let root = tempdir(name);
            let bin = root.join("bin");
            fs::create_dir_all(&bin).unwrap();
            let log = root.join("calls.log");
            for cmd in [
                "dms", "hyprctl", "swaymsg", "plasma-apply-cursortheme", "plasma-changeicons",
                "xfconf-query", "dbus-send", "kwriteconfig6",
            ] {
                let script = format!(
                    "#!/bin/sh\necho \"{cmd} $*\" >> '{}'\ncase \"$*\" in *\"settings set\"*) echo SETTINGS_SET_SUCCESS;; *\"settings get\"*) echo '\"Stub\"';; esac\n",
                    log.display()
                );
                let p = bin.join(cmd);
                fs::write(&p, script).unwrap();
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
            }
            // SAFETY: every test that touches the environment holds ENV_LOCK.
            unsafe {
                std::env::set_var("HOME", root.join("home"));
                std::env::set_var("XDG_CONFIG_HOME", root.join("home/.config"));
                std::env::set_var("XDG_DATA_HOME", root.join("home/.local/share"));
                std::env::set_var("GSETTINGS_BACKEND", "keyfile");
                std::env::set_var("PATH", format!("{}:/usr/bin:/bin", bin.display()));
                std::env::remove_var("XCURSOR_THEME");
            }
            // Never reach the real session's tools.
            for cmd in ["dms", "hyprctl", "swaymsg"] {
                assert_eq!(find_tool(cmd, &[]).unwrap(), bin.join(cmd).to_string_lossy());
            }
            Sandbox { root, log }
        }
        fn calls(&self) -> String {
            fs::read_to_string(&self.log).unwrap_or_default()
        }
        fn read(&self, rel: &str) -> String {
            fs::read_to_string(self.root.join("home").join(rel)).unwrap_or_default()
        }
        fn gsettings(&self) -> String {
            self.read(".config/glib-2.0/settings/keyfile")
        }
    }

    #[test]
    fn backends_write_the_right_places() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        // GNOME: gsettings plus the shared files.
        let s = Sandbox::new("gnome");
        apply_icon_theme(Desktop::Gnome, "Papirus").unwrap();
        apply_cursor_theme(Desktop::Gnome, "Bibata", 32).unwrap();
        let gs = s.gsettings();
        assert!(gs.contains("icon-theme='Papirus'") && gs.contains("cursor-theme='Bibata'") && gs.contains("cursor-size=32"), "{gs}");
        assert!(s.read(".config/gtk-4.0/settings.ini").contains("gtk-icon-theme-name=Papirus"));
        assert!(s.read(".config/gtk-3.0/settings.ini").contains("gtk-cursor-theme-size=32"));
        assert!(s.read(".icons/default/index.theme").contains("Inherits=Bibata"));
        let cur = current(Desktop::Gnome);
        assert_eq!((cur.icon_theme.as_str(), cur.cursor_theme.as_str(), cur.cursor_size), ("Papirus", "Bibata", 32));
        assert_eq!(s.calls(), "", "GNOME must not run desktop-specific tools");

        // KDE: Plasma's own tools, size saved in kcminputrc.
        let s = Sandbox::new("kde");
        apply_icon_theme(Desktop::Kde, "Papirus").unwrap();
        apply_cursor_theme(Desktop::Kde, "Bibata", 48).unwrap();
        let calls = s.calls();
        assert!(calls.contains("plasma-changeicons Papirus") && calls.contains("plasma-apply-cursortheme Bibata"), "{calls}");
        assert!(s.read(".config/kcminputrc").contains("cursorSize=48"));

        // Xfce: xfconf.
        let s = Sandbox::new("xfce");
        apply_icon_theme(Desktop::Xfce, "Papirus").unwrap();
        apply_cursor_theme(Desktop::Xfce, "Bibata", 24).unwrap();
        let calls = s.calls();
        assert!(calls.contains("-p /Net/IconThemeName -n -t string -s Papirus"), "{calls}");
        assert!(calls.contains("-p /Gtk/CursorThemeName -n -t string -s Bibata"), "{calls}");
        assert!(calls.contains("-p /Gtk/CursorThemeSize -n -t int -s 24"), "{calls}");

        // Hyprland and Sway: live cursor change through their IPC.
        let s = Sandbox::new("hypr");
        apply_cursor_theme(Desktop::Hyprland, "Bibata", 24).unwrap();
        apply_cursor_theme(Desktop::Sway, "Bibata", 24).unwrap();
        let calls = s.calls();
        assert!(calls.contains("hyprctl setcursor Bibata 24") && calls.contains("swaymsg seat * xcursor_theme Bibata 24"), "{calls}");

        // COSMIC: its own icon theme file.
        let s = Sandbox::new("cosmic");
        apply_icon_theme(Desktop::Cosmic, "Papirus").unwrap();
        assert_eq!(s.read(".config/cosmic/com.system76.CosmicTk/v1/icon_theme"), "\"Papirus\"\n");
        assert_eq!(current(Desktop::Cosmic).icon_theme, "Papirus");

        // DMS: icons over IPC, cursor in its settings file, nothing else touched.
        let s = Sandbox::new("dms");
        let settings = s.root.join("home/.config/DankMaterialShell/settings.json");
        fs::create_dir_all(settings.parent().unwrap()).unwrap();
        fs::write(&settings, "{\"a\": 1, \"cursorSettings\": {\"theme\": \"Adwaita\", \"size\": 24, \"hyprland\": {\"hideOnKeyPress\": true}}}").unwrap();
        apply_icon_theme(Desktop::Dms, "Papirus").unwrap();
        apply_cursor_theme(Desktop::Dms, "Bibata", 32).unwrap();
        assert!(s.calls().contains("dms ipc call settings set iconThemeDark Papirus"));
        let v: serde_json::Value = serde_json::from_str(&fs::read_to_string(&settings).unwrap()).unwrap();
        assert_eq!(v["cursorSettings"]["theme"], "Bibata");
        assert_eq!(v["cursorSettings"]["size"], 32);
        assert_eq!(v["cursorSettings"]["hyprland"]["hideOnKeyPress"], true);
        assert_eq!(v["a"], 1);
        assert_eq!(s.gsettings(), "", "DMS mode must leave gsettings to DMS");

        // A linked ~/.icons/default (a real theme) is left alone.
        let s = Sandbox::new("default-link");
        let icons = s.root.join("home/.icons");
        fs::create_dir_all(icons.join("Real/cursors")).unwrap();
        std::os::unix::fs::symlink(icons.join("Real"), icons.join("default")).unwrap();
        apply_cursor_theme(Desktop::Other, "Bibata", 24).unwrap();
        assert!(!icons.join("Real/index.theme").exists());
    }
}

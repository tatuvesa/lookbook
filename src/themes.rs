//! Finding installed icon and cursor themes on disk.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use gtk::gio;
use gtk::prelude::*;

/// Theme folders that exist for plumbing reasons and should never be listed. Themes marked
/// `Hidden=true` are listed anyway: Adwaita, the default theme, is marked hidden, and
/// people need to be able to switch back to it.
const HIDDEN: &[&str] = &["default", "hicolor", "locolor", "AdwaitaLegacy"];

#[derive(Clone, Debug)]
pub struct Theme {
    /// Folder name. This is what gsettings, GTK and DMS expect.
    pub id: String,
    /// Display name from index.theme.
    pub name: String,
    pub comment: String,
    pub path: PathBuf,
    pub has_icons: bool,
    pub has_cursors: bool,
    pub inherits: Vec<String>,
    /// Lives in the user's home directory (and so can be removed without sudo).
    pub user_installed: bool,
}

fn home() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"))
}

/// `~/.local/share/icons`, where the app installs themes.
pub fn user_icons_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| home().join(".local/share"))
        .join("icons")
}

/// Directories searched for themes, highest priority first. The bool marks user directories.
pub fn search_dirs() -> Vec<(PathBuf, bool)> {
    let mut out = vec![(user_icons_dir(), true), (home().join(".icons"), true)];
    let data_dirs = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    for d in data_dirs.split(':').filter(|d| !d.is_empty()) {
        let p = PathBuf::from(d).join("icons");
        if !out.iter().any(|(q, _)| *q == p) {
            out.push((p, false));
        }
    }
    out
}

/// Reads the `[Icon Theme]` section of a theme's index.theme, if there is one.
pub fn read_index(dir: &Path) -> Option<HashMap<String, String>> {
    let bytes = fs::read(dir.join("index.theme")).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let mut in_section = false;
    let mut found = false;
    let mut map = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_section = line == "[Icon Theme]";
            found |= in_section;
            continue;
        }
        if !in_section || line.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let k = k.trim();
            // Skip translated keys such as Name[de].
            if !k.contains('[') {
                map.entry(k.to_string()).or_insert_with(|| v.trim().to_string());
            }
        }
    }
    found.then_some(map)
}

fn non_empty(map: &HashMap<String, String>, key: &str) -> bool {
    map.get(key).is_some_and(|v| !v.trim().is_empty())
}

/// Lists every installed icon and cursor theme. A theme in a user directory hides a
/// system theme with the same folder name, matching how GTK resolves them.
pub fn discover() -> Vec<Theme> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for (dir, is_user) in search_dirs() {
        let Ok(entries) = fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let id = entry.file_name().to_string_lossy().to_string();
            if id.starts_with('.') || HIDDEN.contains(&id.as_str()) || seen.contains(&id) {
                continue;
            }
            let index = read_index(&path);
            let has_cursors = path.join("cursors").is_dir();
            let has_icons = index
                .as_ref()
                .is_some_and(|m| non_empty(m, "Directories") || non_empty(m, "ScaledDirectories"));
            if !has_icons && !has_cursors {
                continue;
            }
            seen.insert(id.clone());
            let get = |k: &str| index.as_ref().and_then(|m| m.get(k)).cloned().unwrap_or_default();
            let name = Some(get("Name")).filter(|n| !n.is_empty()).unwrap_or_else(|| id.clone());
            out.push(Theme {
                inherits: get("Inherits")
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect(),
                comment: get("Comment"),
                name,
                id,
                path,
                has_icons,
                has_cursors,
                user_installed: is_user,
            });
        }
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.id.cmp(&b.id)));
    out
}

/// Where a theme folder lives, following the same priority as [`discover`].
pub fn find_theme_dir(id: &str) -> Option<PathBuf> {
    search_dirs()
        .into_iter()
        .map(|(d, _)| d.join(id))
        .find(|p| p.is_dir())
}

/// Which of `wanted` (icon names) a theme provides, including the themes it inherits from,
/// except the generic `hicolor` fallback. Used to work out app coverage. Only the wanted
/// names are kept: a whole theme can have tens of thousands.
pub fn icons_among(id: &str, wanted: &HashSet<String>) -> HashSet<String> {
    let mut found = HashSet::new();
    let mut visited = HashSet::new();
    collect_names(id, wanted, &mut found, &mut visited);
    found
}

fn collect_names(id: &str, wanted: &HashSet<String>, found: &mut HashSet<String>, visited: &mut HashSet<String>) {
    if id == "hicolor" || !visited.insert(id.to_string()) {
        return;
    }
    let Some(dir) = find_theme_dir(id) else { return };
    let root = dir.canonicalize().unwrap_or_else(|_| dir.clone());
    walk_icons(&dir, &root, wanted, found, 0);
    if let Some(index) = read_index(&dir) {
        if let Some(parents) = index.get("Inherits") {
            for parent in parents.split(',') {
                collect_names(parent.trim(), wanted, found, visited);
            }
        }
    }
}

fn walk_icons(dir: &Path, root: &Path, wanted: &HashSet<String>, found: &mut HashSet<String>, depth: u32) {
    if depth > 6 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else { continue };
        let path = entry.path();
        if ft.is_dir() {
            walk_icons(&path, root, wanted, found, depth + 1);
        } else if ft.is_symlink() && path.is_dir() {
            // Links inside the theme (e.g. 48x48@2x -> 48x48) only duplicate content, but
            // some themes link whole folders to a sibling theme (Colloid -> Colloid-Light).
            if path.canonicalize().is_ok_and(|t| !t.starts_with(root)) {
                walk_icons(&path, root, wanted, found, depth + 1);
            }
        } else if matches!(
            path.extension().and_then(|e| e.to_str()),
            Some("svg" | "png" | "xpm")
        ) {
            if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                if wanted.contains(stem) && !found.contains(stem) {
                    found.insert(stem.to_string());
                }
            }
        }
    }
}

#[derive(Clone, Debug)]
pub enum AppIcon {
    /// Looked up by name in the icon theme, so themes can replace it.
    Named(String),
    /// Hard-coded image file, which no theme can change.
    File(PathBuf),
}

#[derive(Clone, Debug)]
pub struct AppEntry {
    pub name: String,
    pub icon: AppIcon,
}

/// Apps that show up in the launcher, with how their icon is specified.
pub fn installed_apps() -> Vec<AppEntry> {
    let mut seen = HashSet::new();
    let mut apps: Vec<AppEntry> = gio::AppInfo::all()
        .into_iter()
        .filter(|a| a.should_show())
        .filter_map(|a| {
            let icon = a.icon()?;
            let icon = if let Some(themed) = icon.downcast_ref::<gio::ThemedIcon>() {
                AppIcon::Named(themed.names().first()?.to_string())
            } else if let Some(file) = icon.downcast_ref::<gio::FileIcon>() {
                AppIcon::File(file.file().path()?)
            } else {
                return None;
            };
            Some(AppEntry { name: a.display_name().to_string(), icon })
        })
        .filter(|a| {
            let key = match &a.icon {
                AppIcon::Named(n) => format!("{}|{n}", a.name),
                AppIcon::File(p) => format!("{}|{}", a.name, p.display()),
            };
            seen.insert(key)
        })
        .collect();
    apps.sort_by_key(|a| a.name.to_lowercase());
    apps
}

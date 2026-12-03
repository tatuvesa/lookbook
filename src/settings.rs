//! The app's own preferences, saved in `~/.config/lookbook/settings.json`.

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::desktop::{self, Desktop};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PreviewSize {
    Small,
    #[default]
    Medium,
    Large,
}

impl PreviewSize {
    /// Pixel size for the Icons page's folder, file and system previews.
    pub fn icon(self) -> i32 {
        match self {
            PreviewSize::Small => 48,
            PreviewSize::Medium => 64,
            PreviewSize::Large => 96,
        }
    }

    /// Pixel size for the icons of the user's apps.
    pub fn app_icon(self) -> i32 {
        match self {
            PreviewSize::Small => 32,
            PreviewSize::Medium => 48,
            PreviewSize::Large => 64,
        }
    }

    /// Pixel size for cursor previews.
    pub fn cursor(self) -> i32 {
        match self {
            PreviewSize::Small => 48,
            PreviewSize::Medium => 64,
            PreviewSize::Large => 96,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StartPage {
    #[default]
    Icons,
    Cursors,
    Explore,
    /// Whichever page was open when the app was last closed.
    Last,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub appearance: Appearance,
    pub icon_preview_size: PreviewSize,
    pub cursor_preview_size: PreviewSize,
    pub animate_cursors: bool,
    pub show_apps: bool,
    /// Use `window_corner_radius` for the window's corners instead of libadwaita's.
    pub custom_window_corners: bool,
    pub window_corner_radius: u32,
    /// Use `corner_radius` for corners inside the app (buttons, cards, dialogs…).
    pub custom_corners: bool,
    /// Corner radius of buttons; everything else is scaled to match.
    pub corner_radius: u32,
    pub start_page: StartPage,
    pub last_page: String,
    /// Desktop to apply themes for, by the names `LOOKBOOK_DESKTOP` takes. Empty means
    /// detect it.
    pub desktop: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            appearance: Appearance::System,
            icon_preview_size: PreviewSize::Medium,
            cursor_preview_size: PreviewSize::Medium,
            animate_cursors: true,
            show_apps: true,
            custom_window_corners: false,
            window_corner_radius: 15,
            custom_corners: false,
            corner_radius: 9,
            start_page: StartPage::Icons,
            last_page: "icons".into(),
            desktop: String::new(),
        }
    }
}

/// Where the settings live. None while taking screenshots, which always use the defaults
/// so they come out the same on every machine.
fn path() -> Option<PathBuf> {
    if std::env::var_os("LOOKBOOK_SCREENSHOTS").is_some() {
        return None;
    }
    Some(dirs::config_dir()?.join("lookbook").join("settings.json"))
}

impl Settings {
    /// The saved settings, or the defaults if there are none (or they can't be read).
    pub fn load() -> Self {
        path()
            .and_then(|p| fs::read(p).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        let Some(path) = path() else { return Ok(()) };
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let json = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        // Write a copy and swap it in, so a crash can't leave half a file.
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, json).map_err(|e| e.to_string())?;
        fs::rename(&tmp, &path).map_err(|e| e.to_string())
    }

    /// Custom radii for the window and for the inside of the app, where switched on.
    pub fn corners(&self) -> (Option<u32>, Option<u32>) {
        (
            self.custom_window_corners.then_some(self.window_corner_radius),
            self.custom_corners.then_some(self.corner_radius),
        )
    }

    /// The desktop chosen in the settings, if one was.
    pub fn desktop_override(&self) -> Option<Desktop> {
        Desktop::from_name(&self.desktop)
    }

    /// The desktop to apply themes for: the one chosen in the settings, or the detected one.
    pub fn desktop(&self) -> Desktop {
        self.desktop_override().unwrap_or_else(desktop::detect)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_and_unknown_fields_fall_back_to_defaults() {
        let s: Settings = serde_json::from_str(r#"{"appearance": "dark", "future_option": 3}"#).unwrap();
        assert_eq!(s.appearance, Appearance::Dark);
        assert_eq!(s.icon_preview_size, PreviewSize::Medium);
        assert!(s.animate_cursors && s.show_apps);
        assert_eq!(s.corners(), (None, None));
        assert_eq!(s.desktop_override(), None);

        let s = Settings { desktop: "kde".into(), ..Settings::default() };
        let round_trip: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(round_trip, s);
        assert_eq!(round_trip.desktop_override(), Some(Desktop::Kde));
        for d in Desktop::ALL {
            assert_eq!(Desktop::from_name(d.key()), Some(d));
        }
    }
}

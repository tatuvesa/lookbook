//! Command-line use: `lookbook --info`, `--list`, `--set-icons NAME`, `--set-cursor NAME [SIZE]`.

use std::process::ExitCode;

use crate::{desktop, themes};

const HELP: &str = "Lookbook: switch, preview and discover icon and cursor themes.

Run without arguments to open the app.

  lookbook --info                   detected desktop and active themes
  lookbook --list                   installed icon and cursor themes
  lookbook --set-icons NAME         apply an icon theme (folder name, see --list)
  lookbook --set-cursor NAME [SIZE] apply a cursor theme, optionally with a size
  lookbook --help

The desktop can be chosen in the app's Preferences, or with LOOKBOOK_DESKTOP (dms, gnome,
kde, xfce, cinnamon, mate, cosmic, hyprland, sway, niri, other) when set to Automatic.";

/// Handles command-line arguments. Returns None when the app should open normally.
pub fn run(args: &[String]) -> Option<ExitCode> {
    let first = args.first()?;
    let code = match first.as_str() {
        "--help" | "-h" => {
            println!("{HELP}");
            ExitCode::SUCCESS
        }
        "--info" => {
            let settings = crate::settings::Settings::load();
            let d = settings.desktop();
            let c = desktop::current(d);
            let how = if settings.desktop_override().is_some() { "chosen in Preferences" } else { "detected" };
            println!("Desktop:      {} ({d:?}, {how})", d.label());
            println!("Icon theme:   {}", c.icon_theme);
            println!("Cursor theme: {} (size {})", c.cursor_theme, c.cursor_size);
            ExitCode::SUCCESS
        }
        "--list" => {
            for t in themes::discover() {
                let kinds = match (t.has_icons, t.has_cursors) {
                    (true, true) => "icons+cursors",
                    (true, false) => "icons",
                    _ => "cursors",
                };
                println!("{:<32} {:<14} {}", t.id, kinds, t.path.display());
            }
            ExitCode::SUCCESS
        }
        "--set-icons" | "--set-cursor" => {
            let Some(name) = args.get(1) else {
                eprintln!("{first} needs a theme name. See lookbook --list.");
                return Some(ExitCode::from(2));
            };
            let found = themes::discover().into_iter().find(|t| &t.id == name);
            let wants_cursor = first == "--set-cursor";
            match found {
                Some(t) if (wants_cursor && t.has_cursors) || (!wants_cursor && t.has_icons) => {}
                _ => {
                    eprintln!(
                        "No installed {} theme named {name:?}. See lookbook --list.",
                        if wants_cursor { "cursor" } else { "icon" }
                    );
                    return Some(ExitCode::FAILURE);
                }
            }
            let d = crate::settings::Settings::load().desktop();
            let result = if wants_cursor {
                let size = match args.get(2).map(|s| s.parse::<i32>()) {
                    None => desktop::current(d).cursor_size.max(1),
                    Some(Ok(s)) if s > 0 => s,
                    Some(_) => {
                        eprintln!("The cursor size must be a positive number.");
                        return Some(ExitCode::from(2));
                    }
                };
                desktop::apply_cursor_theme(d, name, size)
            } else {
                desktop::apply_icon_theme(d, name)
            };
            match result {
                Ok(applied) => {
                    println!("Applied {name} {}.", applied.how);
                    if let Some(w) = applied.warning {
                        println!("\nNote: {w}");
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("Could not apply {name}: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        other => {
            eprintln!("Unknown option {other:?}.\n\n{HELP}");
            ExitCode::from(2)
        }
    };
    Some(code)
}

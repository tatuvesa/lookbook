//! Takes the screenshots for the README, all the same size:
//!
//!   LOOKBOOK_SCREENSHOTS=docs lookbook
//!
//! shows each page in turn, saves it as e.g. icons-dark.png and quits. LOOKBOOK_SCREENSHOT_ICONS and
//! LOOKBOOK_SCREENSHOT_CURSORS pick the themes shown (the active ones by default).

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::{gdk, glib, graphene, gsk};

use super::AppState;

/// Window size for every screenshot, before scaling.
const SIZE: (i32, i32) = (1024, 768);

/// Page, theme to select on it, and seconds to wait for it to finish loading.
type Step = (&'static str, Option<String>, u64);

pub fn start(window: &adw::ApplicationWindow, state: &Rc<AppState>) {
    let Some(dir) = std::env::var_os("LOOKBOOK_SCREENSHOTS").map(PathBuf::from) else {
        return;
    };
    if let Err(e) = std::fs::create_dir_all(&dir) {
        eprintln!("Can't create {}: {e}", dir.display());
        return;
    }
    // Same size every time, so screenshots taken on different days still line up.
    window.set_default_size(SIZE.0, SIZE.1);
    let pick = |var: &str, current: String| std::env::var(var).ok().filter(|s| !s.is_empty()).unwrap_or(current);
    let steps: Rc<Vec<Step>> = Rc::new(vec![
        ("icons", Some(pick("LOOKBOOK_SCREENSHOT_ICONS", state.current_icon_theme())), 4),
        ("cursors", Some(pick("LOOKBOOK_SCREENSHOT_CURSORS", state.current_cursor_theme())), 4),
        // The store's preview images come over the network.
        ("explore", None, 15),
    ]);
    // Give the window time to appear and lay itself out first.
    let (window, state) = (window.clone(), state.clone());
    glib::timeout_add_local_once(Duration::from_secs(2), move || run(window, state, dir, steps, 0));
}

fn run(window: adw::ApplicationWindow, state: Rc<AppState>, dir: PathBuf, steps: Rc<Vec<Step>>, i: usize) {
    let Some((page, theme, wait)) = steps.get(i).cloned() else {
        window.close();
        return;
    };
    match &theme {
        Some(id) => state.show_theme(page, id),
        None => state.stack.set_visible_child_name(page),
    }
    glib::timeout_add_local_once(Duration::from_secs(wait), move || {
        save(window, state, dir, steps, i, page, 0)
    });
}

fn save(window: adw::ApplicationWindow, state: Rc<AppState>, dir: PathBuf, steps: Rc<Vec<Step>>, i: usize, page: &'static str, attempt: u32) {
    let scheme = if adw::StyleManager::default().is_dark() { "dark" } else { "light" };
    let path = dir.join(format!("{page}-{scheme}.png"));
    match capture(&window, &path) {
        Ok(()) => eprintln!("Saved {}", path.display()),
        // A frame can be caught mid-update; try again shortly.
        Err(e) if attempt < 50 && !e.starts_with("the window is") => {
            glib::timeout_add_local_once(Duration::from_millis(300), move || {
                save(window, state, dir, steps, i, page, attempt + 1)
            });
            return;
        }
        Err(e) => eprintln!("Couldn't save {}: {e}", path.display()),
    }
    run(window, state, dir, steps, i + 1);
}

/// Draws the window into a PNG at the screen's scale.
fn capture(window: &adw::ApplicationWindow, path: &Path) -> Result<(), String> {
    if (window.width(), window.height()) != (SIZE.0, SIZE.1) {
        return Err(format!(
            "the window is {}×{} instead of {}×{}; make the screen (or the browser showing it) bigger",
            window.width(),
            window.height(),
            SIZE.0,
            SIZE.1
        ));
    }
    let (w, h) = (window.width() as f32, window.height() as f32);
    let scale = window.scale_factor() as f32;
    let snapshot = gtk::Snapshot::new();
    snapshot.scale(scale, scale);
    let paintable = gtk::WidgetPaintable::new(Some(window));
    gdk::prelude::PaintableExt::snapshot(&paintable, &snapshot, w as f64, h as f64);
    let node = snapshot.to_node().ok_or("nothing was drawn")?;
    let renderer = gsk::CairoRenderer::new();
    renderer.realize_for_display(&WidgetExt::display(window)).map_err(|e| e.to_string())?;
    let texture = renderer.render_texture(&node, Some(&graphene::Rect::new(0.0, 0.0, w * scale, h * scale)));
    renderer.unrealize();
    texture.save_to_png(path).map_err(|e| e.to_string())
}

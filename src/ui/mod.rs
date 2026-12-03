pub mod cursors_page;
pub mod explore_page;
pub mod icons_page;
mod preferences;
pub mod rounding;
mod screenshot;
pub mod theme_list;
pub mod thumb;
pub mod window;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::{gdk, gio, glib};

use crate::desktop::{self, Applied, Current, Desktop};
use crate::settings::{Appearance, Settings};
use crate::store;
use crate::themes::{AppEntry, Theme};

/// State shared by the three pages.
pub struct AppState {
    pub themes: RefCell<Vec<Theme>>,
    pub apps: Vec<AppEntry>,
    desktop: Cell<Desktop>,
    /// What detection found, shown next to "Automatic" in the preferences.
    pub detected: Desktop,
    settings: RefCell<Settings>,
    settings_listeners: RefCell<Vec<Rc<dyn Fn()>>>,
    current: RefCell<Current>,
    refreshing: Cell<bool>,
    pub toasts: adw::ToastOverlay,
    pub stack: adw::ViewStack,
    listeners: RefCell<Vec<Rc<dyn Fn()>>>,
    current_listeners: RefCell<Vec<Rc<dyn Fn()>>>,
    selectors: RefCell<HashMap<&'static str, Rc<dyn Fn(&str)>>>,
}

impl AppState {
    pub fn new(
        themes: Vec<Theme>,
        apps: Vec<AppEntry>,
        settings: Settings,
        detected: Desktop,
        current: Current,
        toasts: adw::ToastOverlay,
        stack: adw::ViewStack,
    ) -> Rc<Self> {
        Rc::new(Self {
            themes: RefCell::new(themes),
            apps,
            desktop: Cell::new(settings.desktop_override().unwrap_or(detected)),
            detected,
            settings: RefCell::new(settings),
            settings_listeners: RefCell::default(),
            current: RefCell::new(current),
            refreshing: Cell::new(false),
            toasts,
            stack,
            listeners: RefCell::default(),
            current_listeners: RefCell::default(),
            selectors: RefCell::default(),
        })
    }

    /// The desktop themes are applied for.
    pub fn desktop(&self) -> Desktop {
        self.desktop.get()
    }

    pub fn settings(&self) -> Settings {
        self.settings.borrow().clone()
    }

    /// Changes the settings, saves them and tells every page.
    pub fn update_settings(self: &Rc<Self>, change: impl FnOnce(&mut Settings)) {
        let mut new = self.settings();
        change(&mut new);
        if new == *self.settings.borrow() {
            return;
        }
        *self.settings.borrow_mut() = new.clone();
        if let Err(e) = new.save() {
            self.toast(&format!("Couldn't save the settings: {e}"));
        }
        apply_appearance(new.appearance);
        let (window, inside) = new.corners();
        rounding::apply(window, inside);
        let desktop = new.desktop_override().unwrap_or(self.detected);
        if self.desktop.replace(desktop) != desktop {
            self.refresh_current();
        }
        let listeners = self.settings_listeners.borrow().clone();
        for l in listeners {
            l();
        }
    }

    pub fn on_settings_changed(&self, f: impl Fn() + 'static) {
        self.settings_listeners.borrow_mut().push(Rc::new(f));
    }

    pub fn theme(&self, id: &str) -> Option<Theme> {
        self.themes.borrow().iter().find(|t| t.id == id).cloned()
    }

    pub fn current_icon_theme(&self) -> String {
        self.current.borrow().icon_theme.clone()
    }

    pub fn current_cursor_theme(&self) -> String {
        self.current.borrow().cursor_theme.clone()
    }

    pub fn cursor_size(&self) -> i32 {
        Some(self.current.borrow().cursor_size).filter(|s| *s > 0).unwrap_or(24)
    }

    /// Re-reads the active themes from the desktop in the background, and tells the pages
    /// if they changed (for example in the desktop's own settings app).
    pub fn refresh_current(self: &Rc<Self>) {
        if self.refreshing.replace(true) {
            return;
        }
        let desktop = self.desktop();
        let state = self.clone();
        spawn(
            move || desktop::current(desktop),
            move |current| {
                state.refreshing.set(false);
                if *state.current.borrow() == current {
                    return;
                }
                *state.current.borrow_mut() = current;
                let listeners = state.current_listeners.borrow().clone();
                for l in listeners {
                    l();
                }
            },
        );
    }

    /// Some desktops apply a change a moment after being asked, so check again shortly.
    pub fn refresh_current_soon(self: &Rc<Self>) {
        let state = self.clone();
        glib::timeout_add_local_once(Duration::from_millis(700), move || state.refresh_current());
    }

    pub fn on_current_changed(&self, f: impl Fn() + 'static) {
        self.current_listeners.borrow_mut().push(Rc::new(f));
    }

    /// Reports a finished apply: a toast, plus a dialog when something needs attention.
    pub fn report_applied(self: &Rc<Self>, name: &str, applied: Applied, parent: &impl IsA<gtk::Widget>) {
        self.toast(&format!("Applied {name} {}", applied.how));
        if let Some(warning) = applied.warning {
            let dialog = adw::AlertDialog::new(Some(&format!("{name} is applied, but…")), Some(&warning));
            dialog.add_response("ok", "OK");
            dialog.present(Some(parent));
        }
        self.refresh_current_soon();
    }

    /// Rescans the disk and tells every page.
    pub fn refresh_themes(&self) {
        *self.themes.borrow_mut() = crate::themes::discover();
        let listeners = self.listeners.borrow().clone();
        for l in listeners {
            l();
        }
    }

    pub fn on_themes_changed(&self, f: impl Fn() + 'static) {
        self.listeners.borrow_mut().push(Rc::new(f));
    }

    /// Lets a page be told to select a theme, e.g. after installing one.
    pub fn register_selector(&self, page: &'static str, f: impl Fn(&str) + 'static) {
        self.selectors.borrow_mut().insert(page, Rc::new(f));
    }

    pub fn show_theme(&self, page: &str, id: &str) {
        self.stack.set_visible_child_name(page);
        let f = self.selectors.borrow().get(page).cloned();
        if let Some(f) = f {
            f(id);
        }
    }

    pub fn toast(&self, msg: &str) {
        let toast = adw::Toast::new(&glib::markup_escape_text(msg));
        self.toasts.add_toast(toast);
    }
}

/// Follows the system's light or dark style, or overrides it.
pub fn apply_appearance(appearance: Appearance) {
    adw::StyleManager::default().set_color_scheme(match appearance {
        Appearance::System => adw::ColorScheme::Default,
        Appearance::Light => adw::ColorScheme::ForceLight,
        Appearance::Dark => adw::ColorScheme::ForceDark,
    });
}

/// How long a list selection has to rest before a theme that was only passed over is drawn.
const SETTLE: Duration = Duration::from_millis(200);

/// Drawing a theme's previews loads a hundred or more icons, so when the selection moves
/// faster than anyone could look at them (an arrow key held down, quick clicks down the
/// list), only the theme it stops on is drawn. A selection on its own is drawn at once.
#[derive(Default)]
pub struct Settle {
    last: Cell<Option<Instant>>,
    pending: RefCell<Option<glib::SourceId>>,
}

impl Settle {
    pub fn run(self: &Rc<Self>, f: impl FnOnce() + 'static) {
        let now = Instant::now();
        let quick = self.last.replace(Some(now)).is_some_and(|t| now - t < SETTLE);
        if let Some(id) = self.pending.take() {
            id.remove();
        }
        if !quick {
            f();
            return;
        }
        let this = self.clone();
        let id = glib::timeout_add_local_once(SETTLE, move || {
            this.pending.take();
            f();
        });
        *self.pending.borrow_mut() = Some(id);
    }
}

#[cfg(target_env = "gnu")]
unsafe extern "C" {
    fn malloc_trim(pad: usize) -> i32;
}

/// Hands memory back to the system a couple of seconds after the last call. glibc keeps
/// freed memory for reuse, so after browsing themes much of the app's memory can be free
/// yet still counted against it until it is trimmed.
pub fn trim_memory_soon() {
    thread_local! {
        static PENDING: RefCell<Option<glib::SourceId>> = const { RefCell::new(None) };
    }
    PENDING.with(|pending| {
        if let Some(id) = pending.take() {
            id.remove();
        }
        let id = glib::timeout_add_local_once(Duration::from_secs(2), || {
            PENDING.with(|p| p.take());
            // SAFETY: malloc_trim only releases free memory; it's safe to call at any time.
            #[cfg(target_env = "gnu")]
            unsafe {
                malloc_trim(0);
            }
        });
        *pending.borrow_mut() = Some(id);
    });
}

/// Runs `work` on a worker thread and hands its result to `done` on the main thread.
pub fn spawn<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
    done: impl FnOnce(T) + 'static,
) {
    glib::spawn_future_local(async move {
        if let Ok(v) = gio::spawn_blocking(work).await {
            done(v);
        }
    });
}

/// Fills a picture with an image from the store, in the background.
pub fn load_picture(pic: &gtk::Picture, url: String) {
    let weak = pic.downgrade();
    spawn(
        move || store::fetch_image(&url),
        move |res| {
            let (Some(pic), Ok(bytes)) = (weak.upgrade(), res) else { return };
            if let Ok(tex) = gdk::Texture::from_bytes(&glib::Bytes::from_owned(bytes)) {
                pic.set_paintable(Some(&tex));
            }
        },
    );
}

/// An icon of `size` pixels with a caption under it.
pub fn preview_tile(image: &impl IsA<gtk::Widget>, label: &str, size: i32) -> gtk::Box {
    let tile = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .width_request(92.max(size + 28))
        .css_classes(["preview-tile"])
        .build();
    tile.append(image);
    tile.append(
        &gtk::Label::builder()
            .label(label)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .max_width_chars(12)
            .justify(gtk::Justification::Center)
            .build(),
    );
    tile
}

pub fn preview_grid() -> gtk::FlowBox {
    gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .homogeneous(true)
        .min_children_per_line(3)
        .max_children_per_line(12)
        .column_spacing(6)
        .row_spacing(14)
        .valign(gtk::Align::Start)
        .build()
}

pub fn section_label(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .css_classes(["heading"])
        .margin_top(6)
        .build()
}

/// Header shared by the Icons and Cursors pages: name, details, and actions.
pub struct ThemeHeader {
    pub widget: gtk::Box,
    pub title: gtk::Label,
    pub subtitle: gtk::Label,
    pub actions: gtk::Box,
    pub apply: gtk::Button,
    pub remove: gtk::Button,
}

impl ThemeHeader {
    pub fn new() -> Self {
        let title = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .css_classes(["title-1"])
            .build();
        let subtitle = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .css_classes(["dim-label"])
            .build();
        let text = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(4)
            .hexpand(true)
            .build();
        text.append(&title);
        text.append(&subtitle);
        let remove = gtk::Button::builder()
            .label("Remove")
            .valign(gtk::Align::Center)
            .css_classes(["pill", "destructive-action"])
            .build();
        let apply = gtk::Button::builder()
            .label("Apply")
            .valign(gtk::Align::Center)
            .css_classes(["pill", "suggested-action"])
            .build();
        let actions = gtk::Box::builder().spacing(10).valign(gtk::Align::Center).build();
        actions.append(&remove);
        actions.append(&apply);
        let widget = gtk::Box::builder().spacing(12).build();
        widget.append(&text);
        widget.append(&actions);
        Self { widget, title, subtitle, actions, apply, remove }
    }

    pub fn show(&self, theme: &Theme, active: bool) {
        self.title.set_label(&theme.name);
        let mut parts = Vec::new();
        if theme.name != theme.id {
            parts.push(theme.id.clone());
        }
        parts.push(if theme.user_installed { "Installed by you".into() } else { "System theme".into() });
        let parents: Vec<&str> = theme
            .inherits
            .iter()
            .map(String::as_str)
            .filter(|p| *p != "hicolor")
            .collect();
        if !parents.is_empty() {
            parts.push(format!("Falls back to {}", parents.join(", ")));
        }
        let mut sub = parts.join(" · ");
        if !theme.comment.is_empty() && theme.comment != theme.name {
            sub = format!("{}\n{sub}", theme.comment);
        }
        self.subtitle.set_label(&sub);
        self.set_active(active, theme.user_installed);
    }

    pub fn set_active(&self, active: bool, removable: bool) {
        self.apply.set_label(if active { "Active" } else { "Apply" });
        self.apply.set_sensitive(!active);
        self.remove.set_visible(removable);
        self.remove.set_sensitive(!active);
        self.remove.set_tooltip_text(Some(if active {
            "Switch to another theme before removing this one"
        } else {
            "Move this theme to the trash"
        }));
    }
}

/// Asks, then moves a user-installed theme folder to the trash.
pub fn confirm_remove(state: &Rc<AppState>, parent: &impl IsA<gtk::Widget>, theme: &Theme) {
    let mut body = "Its folder will be moved to the trash, so you can restore it from there.".to_string();
    if theme.has_icons && theme.has_cursors {
        body.push_str(" This removes both its icons and its cursors.");
    }
    let dialog = adw::AlertDialog::new(Some(&format!("Remove {}?", theme.name)), Some(&body));
    dialog.add_responses(&[("cancel", "Cancel"), ("remove", "Remove")]);
    dialog.set_response_appearance("remove", adw::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    let state = state.clone();
    let theme = theme.clone();
    dialog.connect_response(None, move |_, resp| {
        if resp != "remove" {
            return;
        }
        match gio::File::for_path(&theme.path).trash(gio::Cancellable::NONE) {
            Ok(()) => {
                store::forget_theme(&theme.id);
                state.refresh_themes();
                state.toast(&format!("Moved {} to the trash", theme.name));
            }
            Err(e) => state.toast(&format!("Could not remove {}: {e}", theme.name)),
        }
    });
    dialog.present(Some(parent));
}

pub const CSS: &str = "
.preview-tile label { font-size: 0.85em; }
.uncovered { opacity: 0.35; }
.cursor-tile { padding: 14px 8px 10px 8px; }
.store-card .thumb { background-color: alpha(currentColor, 0.06); }
.installed-badge { color: @success_color; font-weight: bold; font-size: 0.85em; }
";

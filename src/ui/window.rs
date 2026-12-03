use adw::prelude::*;
use gtk::{gdk, gio};

use super::{apply_appearance, cursors_page, explore_page, icons_page, preferences, AppState, CSS};
use crate::settings::{Settings, StartPage};
use crate::{desktop, themes};

pub fn build(app: &adw::Application) {
    if let Some(window) = app.active_window() {
        window.present();
        return;
    }

    let css = gtk::CssProvider::new();
    css.load_from_string(CSS);
    if let Some(display) = gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &display,
            &css,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }

    let settings = Settings::load();
    apply_appearance(settings.appearance);
    let (window_corners, corners) = settings.corners();
    super::rounding::apply(window_corners, corners);
    let detected = desktop::detect();
    let desktop = settings.desktop_override().unwrap_or(detected);
    let toasts = adw::ToastOverlay::new();
    let stack = adw::ViewStack::new();
    let state = AppState::new(
        themes::discover(),
        themes::installed_apps(),
        settings.clone(),
        detected,
        desktop::current(desktop),
        toasts.clone(),
        stack.clone(),
    );

    stack.add_titled_with_icon(&icons_page::build(&state), Some("icons"), "Icons", "view-grid-symbolic");
    stack.add_titled_with_icon(&cursors_page::build(&state), Some("cursors"), "Cursors", "input-mouse-symbolic");
    stack.add_titled_with_icon(&explore_page::build(&state), Some("explore"), "Explore", "system-search-symbolic");

    let switcher = adw::ViewSwitcher::builder()
        .stack(&stack)
        .policy(adw::ViewSwitcherPolicy::Wide)
        .build();
    let header = adw::HeaderBar::builder().title_widget(&switcher).build();
    header.pack_start(
        &gtk::Button::builder()
            .icon_name("emblem-system-symbolic")
            .tooltip_text("Preferences (Ctrl+,)")
            .action_name("win.preferences")
            .build(),
    );
    toasts.set_child(Some(&stack));
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&toasts));

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Lookbook")
        .default_width(1200)
        .default_height(820)
        .content(&toolbar)
        .build();

    {
        let preferences_action = gio::SimpleAction::new("preferences", None);
        let s = state.clone();
        let w = window.clone();
        preferences_action.connect_activate(move |_, _| preferences::present(&s, &w));
        window.add_action(&preferences_action);
        app.set_accels_for_action("win.preferences", &["<Control>comma"]);
    }

    let start = match settings.start_page {
        StartPage::Icons => "icons",
        StartPage::Cursors => "cursors",
        StartPage::Explore => "explore",
        StartPage::Last => match settings.last_page.as_str() {
            page @ ("cursors" | "explore") => page,
            _ => "icons",
        },
    };
    stack.set_visible_child_name(start);
    {
        // Remember the open page, for "Open on: Last used page".
        let s = state.clone();
        let st = stack.clone();
        window.connect_close_request(move |_| {
            if let Some(page) = st.visible_child_name() {
                s.update_settings(|set| set.last_page = page.to_string());
            }
            gtk::glib::Propagation::Proceed
        });
    }

    // Notice theme changes made elsewhere: right away where gsettings is used, and
    // whenever the window comes back into focus everywhere else.
    let schema = gio::SettingsSchemaSource::default()
        .and_then(|s| s.lookup("org.gnome.desktop.interface", true));
    if schema.is_some() {
        let settings = gio::Settings::new("org.gnome.desktop.interface");
        let s = state.clone();
        settings.connect_changed(None, move |_, key| {
            if matches!(key, "icon-theme" | "cursor-theme" | "cursor-size") {
                s.refresh_current();
            }
        });
        // Signals only arrive for keys that were read while connected.
        for key in ["icon-theme", "cursor-theme", "cursor-size"] {
            let _ = settings.value(key);
        }
        // Keep the settings object (and its signal) alive with the window.
        let keep = std::cell::RefCell::new(Some(settings));
        window.connect_destroy(move |_| drop(keep.borrow_mut().take()));
    }
    {
        let s = state.clone();
        window.connect_is_active_notify(move |w| {
            if w.is_active() {
                s.refresh_current();
            }
        });
    }
    super::screenshot::start(&window, &state);
    window.present();
}

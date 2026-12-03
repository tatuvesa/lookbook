//! The preferences dialog, opened from the gear button in the header bar.

use std::rc::Rc;

use adw::prelude::*;

use super::rounding::{STOCK_RADIUS, STOCK_WINDOW_RADIUS};
use super::{spawn, AppState};
use crate::desktop::Desktop;
use crate::settings::{Appearance, PreviewSize, StartPage};
use crate::store;

const APPEARANCES: &[(Appearance, &str, &str)] = &[
    (Appearance::System, "system", "System"),
    (Appearance::Light, "light", "Light"),
    (Appearance::Dark, "dark", "Dark"),
];
const SIZES: &[(PreviewSize, &str, &str)] = &[
    (PreviewSize::Small, "small", "Small"),
    (PreviewSize::Medium, "medium", "Medium"),
    (PreviewSize::Large, "large", "Large"),
];
const START_PAGES: &[(StartPage, &str)] = &[
    (StartPage::Icons, "Icons"),
    (StartPage::Cursors, "Cursors"),
    (StartPage::Explore, "Explore"),
    (StartPage::Last, "Last used page"),
];

pub fn present(state: &Rc<AppState>, parent: &impl IsA<gtk::Widget>) {
    let s = state.settings();
    let page = adw::PreferencesPage::new();

    let look = adw::PreferencesGroup::builder().title("Appearance").build();
    look.add(&toggle_row("Style", None, APPEARANCES, s.appearance, state, |s, v| s.appearance = v));
    look.add(&corner_row(
        "Custom window corners",
        "Round or square off the corners of Lookbook's window",
        (s.custom_window_corners, s.window_corner_radius),
        (40, STOCK_WINDOW_RADIUS),
        state,
        |s, on| s.custom_window_corners = on,
        |s, r| s.window_corner_radius = r,
    ));
    look.add(&corner_row(
        "Custom corners inside the app",
        "Buttons, cards, menus and dialogs like this one; the rest scales to match",
        (s.custom_corners, s.corner_radius),
        (24, STOCK_RADIUS),
        state,
        |s, on| s.custom_corners = on,
        |s, r| s.corner_radius = r,
    ));
    page.add(&look);

    let previews = adw::PreferencesGroup::builder().title("Previews").build();
    previews.add(&toggle_row(
        "Icon size",
        Some("Icon previews on the Icons page"),
        SIZES,
        s.icon_preview_size,
        state,
        |s, v| s.icon_preview_size = v,
    ));
    previews.add(&toggle_row(
        "Cursor size",
        Some("Cursor previews on the Cursors page"),
        SIZES,
        s.cursor_preview_size,
        state,
        |s, v| s.cursor_preview_size = v,
    ));
    previews.add(&switch_row(
        "Animate cursors",
        "Play animated cursors such as Busy",
        s.animate_cursors,
        state,
        |s, on| s.animate_cursors = on,
    ));
    previews.add(&switch_row(
        "Show your apps",
        "List your apps on the Icons page, with how many of them each theme has icons for",
        s.show_apps,
        state,
        |s, on| s.show_apps = on,
    ));
    page.add(&previews);

    let general = adw::PreferencesGroup::builder().title("General").build();
    let start = combo_row("Open on", None, START_PAGES.iter().map(|(_, l)| l.to_string()).collect());
    start.set_selected(START_PAGES.iter().position(|(p, _)| *p == s.start_page).unwrap_or(0) as u32);
    {
        let state = state.clone();
        start.connect_selected_notify(move |row| {
            if let Some((p, _)) = START_PAGES.get(row.selected() as usize) {
                state.update_settings(|s| s.start_page = *p);
            }
        });
    }
    general.add(&start);

    // "Automatic" first, then every desktop by name.
    let detected = if state.detected == Desktop::Other {
        "not recognised".to_string()
    } else {
        state.detected.label().to_string()
    };
    let mut names = vec![format!("Automatic ({detected})")];
    names.extend(Desktop::ALL.iter().map(|d| match d {
        Desktop::Other => "Other (shared settings only)".to_string(),
        d => d.label().to_string(),
    }));
    let desktop = combo_row("Desktop", Some("Which desktop's way of applying themes to use"), names);
    desktop.set_selected(
        s.desktop_override()
            .and_then(|d| Desktop::ALL.iter().position(|a| *a == d))
            .map_or(0, |i| i as u32 + 1),
    );
    {
        let state = state.clone();
        desktop.connect_selected_notify(move |row| {
            let key = match row.selected() {
                0 => String::new(),
                i => Desktop::ALL.get(i as usize - 1).map(|d| d.key().to_string()).unwrap_or_default(),
            };
            state.update_settings(|s| s.desktop = key);
        });
    }
    general.add(&desktop);
    page.add(&general);

    let storage = adw::PreferencesGroup::builder().title("Explore").build();
    let cache = adw::ActionRow::builder()
        .title("Preview images")
        .subtitle("Downloaded store images, kept so pages load faster")
        .build();
    let clear = gtk::Button::builder()
        .label("Clear")
        .valign(gtk::Align::Center)
        .sensitive(false)
        .build();
    cache.add_suffix(&clear);
    let show_size = {
        let (cache, clear) = (cache.clone(), clear.clone());
        move || {
            let (cache, clear) = (cache.clone(), clear.clone());
            spawn(store::image_cache_kb, move |kb| {
                cache.set_subtitle(&if kb == 0 {
                    "No images downloaded yet".to_string()
                } else {
                    format!("{} of downloaded store images, kept so pages load faster", store::format_size(kb))
                });
                clear.set_sensitive(kb > 0);
            });
        }
    };
    show_size();
    {
        let state = state.clone();
        clear.connect_clicked(move |b| {
            b.set_sensitive(false);
            if let Err(e) = store::clear_image_cache() {
                state.toast(&format!("Couldn't clear the images: {e}"));
            }
            show_size();
        });
    }
    storage.add(&cache);
    page.add(&storage);

    let about_group = adw::PreferencesGroup::new();
    let about = adw::ActionRow::builder().title("About Lookbook").activatable(true).build();
    about.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
    about_group.add(&about);
    page.add(&about_group);

    let dialog = adw::PreferencesDialog::builder().title("Preferences").build();
    dialog.add(&page);
    about.connect_activated(move |row| show_about(row));
    dialog.present(Some(parent));
}

/// A row with a small set of exclusive choices, saved as soon as one is picked.
fn toggle_row<T: Copy + PartialEq + 'static>(
    title: &str,
    subtitle: Option<&str>,
    options: &'static [(T, &'static str, &'static str)],
    current: T,
    state: &Rc<AppState>,
    set: impl Fn(&mut crate::settings::Settings, T) + 'static,
) -> adw::ActionRow {
    let group = adw::ToggleGroup::builder().valign(gtk::Align::Center).build();
    for (_, name, label) in options {
        group.add(adw::Toggle::builder().name(*name).label(*label).build());
    }
    if let Some((_, name, _)) = options.iter().find(|(v, _, _)| *v == current) {
        group.set_active_name(Some(name));
    }
    let state = state.clone();
    group.connect_active_name_notify(move |g| {
        let active = g.active_name();
        if let Some((v, _, _)) = options.iter().find(|(_, n, _)| Some(*n) == active.as_deref()) {
            state.update_settings(|s| set(s, *v));
        }
    });
    let row = adw::ActionRow::builder().title(title).build();
    if let Some(sub) = subtitle {
        row.set_subtitle(sub);
    }
    row.add_suffix(&group);
    row
}

/// A switch that reveals a corner radius setting with − and + buttons.
fn corner_row(
    title: &str,
    subtitle: &str,
    (on, radius): (bool, u32),
    (max, default): (u32, u32),
    state: &Rc<AppState>,
    set_on: impl Fn(&mut crate::settings::Settings, bool) + 'static,
    set_radius: impl Fn(&mut crate::settings::Settings, u32) + 'static,
) -> adw::ExpanderRow {
    let row = adw::ExpanderRow::builder()
        .title(title)
        .subtitle(subtitle)
        .show_enable_switch(true)
        .enable_expansion(on)
        .expanded(on)
        .build();
    let spin = adw::SpinRow::with_range(0.0, max as f64, 1.0);
    spin.set_title("Corner radius");
    spin.set_subtitle(&format!("In pixels. 0 is square; the default is {default}"));
    spin.set_value(radius.min(max) as f64);
    let reset = gtk::Button::builder()
        .icon_name("edit-undo-symbolic")
        .tooltip_text(format!("Back to {default}"))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    {
        let spin = spin.clone();
        reset.connect_clicked(move |_| spin.set_value(default as f64));
    }
    spin.add_suffix(&reset);
    row.add_row(&spin);
    {
        let state = state.clone();
        row.connect_enable_expansion_notify(move |r| {
            let on = r.enables_expansion();
            if on {
                r.set_expanded(true);
            }
            state.update_settings(|s| set_on(s, on));
        });
    }
    {
        let state = state.clone();
        spin.connect_value_notify(move |sp| {
            let radius = sp.value().round().max(0.0) as u32;
            state.update_settings(|s| set_radius(s, radius));
        });
    }
    row
}

fn switch_row(
    title: &str,
    subtitle: &str,
    on: bool,
    state: &Rc<AppState>,
    set: impl Fn(&mut crate::settings::Settings, bool) + 'static,
) -> adw::SwitchRow {
    let row = adw::SwitchRow::builder().title(title).subtitle(subtitle).active(on).build();
    let state = state.clone();
    row.connect_active_notify(move |r| {
        let on = r.is_active();
        state.update_settings(|s| set(s, on));
    });
    row
}

fn combo_row(title: &str, subtitle: Option<&str>, items: Vec<String>) -> adw::ComboRow {
    let refs: Vec<&str> = items.iter().map(String::as_str).collect();
    let row = adw::ComboRow::builder()
        .title(title)
        .model(&gtk::StringList::new(&refs))
        .build();
    if let Some(sub) = subtitle {
        row.set_subtitle(sub);
    }
    row
}

fn show_about(parent: &impl IsA<gtk::Widget>) {
    let repo = env!("CARGO_PKG_REPOSITORY");
    adw::AboutDialog::builder()
        .application_name("Lookbook")
        .application_icon(crate::APP_ID)
        .version(env!("CARGO_PKG_VERSION"))
        .comments(env!("CARGO_PKG_DESCRIPTION"))
        .website(repo)
        .issue_url(format!("{repo}/issues"))
        .license_type(gtk::License::Gpl30)
        .build()
        .present(Some(parent));
}

//! Icons page: installed icon themes on the left, a preview of the selected one on the right.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use adw::prelude::*;

use super::theme_list::{ListEntry, ThemeList};
use super::{preview_grid, preview_tile, section_label, spawn, trim_memory_soon, AppState, Settle, ThemeHeader};
use crate::desktop;
use crate::settings::PreviewSize;
use crate::themes::{self, AppIcon, Theme};

/// Preview tiles: candidate icon names (first is preferred) and a caption.
const FOLDERS: &[(&[&str], &str)] = &[
    (&["folder"], "Folder"),
    (&["user-home"], "Home"),
    (&["user-desktop"], "Desktop"),
    (&["folder-documents"], "Documents"),
    (&["folder-download"], "Downloads"),
    (&["folder-music"], "Music"),
    (&["folder-pictures"], "Pictures"),
    (&["folder-videos"], "Videos"),
    (&["user-trash"], "Trash"),
];
const FILES: &[(&[&str], &str)] = &[
    (&["text-x-generic"], "Text"),
    (&["image-x-generic"], "Image"),
    (&["audio-x-generic"], "Audio"),
    (&["video-x-generic"], "Video"),
    (&["application-pdf", "x-office-document"], "PDF"),
    (&["package-x-generic", "application-x-archive"], "Archive"),
    (&["application-x-executable", "application-x-sharedlib"], "Program"),
    (&["text-x-script", "application-x-shellscript"], "Script"),
];
const SYSTEM: &[(&[&str], &str)] = &[
    (&["utilities-terminal", "org.gnome.Terminal"], "Terminal"),
    (&["system-file-manager", "org.gnome.Nautilus"], "Files"),
    (&["web-browser", "firefox", "org.mozilla.firefox"], "Browser"),
    (&["accessories-text-editor", "org.gnome.TextEditor"], "Text editor"),
    (&["preferences-system", "org.gnome.Settings"], "Settings"),
    (&["system-software-install", "org.gnome.Software"], "Software"),
    (&["multimedia-volume-control", "audio-volume-high"], "Sound"),
    (&["drive-harddisk"], "Disk"),
];

pub struct IconsPage {
    state: Rc<AppState>,
    pub root: gtk::Box,
    list: Rc<ThemeList>,
    header: ThemeHeader,
    folders: gtk::FlowBox,
    files: gtk::FlowBox,
    system: gtk::FlowBox,
    apps: gtk::FlowBox,
    apps_label: gtk::Label,
    current: RefCell<Option<Theme>>,
    /// For each theme shown, which of the apps' icon names it has.
    coverage: RefCell<HashMap<String, Rc<HashSet<String>>>>,
    generation: Cell<u64>,
    settle: Rc<Settle>,
    /// One icon theme for every preview, switched by name. A fresh one per theme looked
    /// tidier, but GTK kept every icon of a discarded theme alive, so each theme viewed
    /// added tens of megabytes for good.
    icon_theme: gtk::IconTheme,
    /// The settings the previews were last drawn with.
    drawn_with: Cell<(PreviewSize, bool)>,
}

pub fn build(state: &Rc<AppState>) -> gtk::Widget {
    let list = ThemeList::new();
    let header = ThemeHeader::new();
    let (folders, files, system, apps) = (preview_grid(), preview_grid(), preview_grid(), preview_grid());
    let apps_label = section_label("Your apps");

    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(14)
        .margin_top(24)
        .margin_bottom(32)
        .margin_start(32)
        .margin_end(32)
        .build();
    content.append(&header.widget);
    for (label, grid) in [("Folders", &folders), ("Files", &files), ("System", &system)] {
        content.append(&section_label(label));
        content.append(grid);
    }
    content.append(&apps_label);
    content.append(&apps);

    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .hexpand(true)
        .child(&content)
        .build();
    let root = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    root.append(&list.widget);
    root.append(&gtk::Separator::new(gtk::Orientation::Vertical));
    root.append(&scroller);

    let page = Rc::new(IconsPage {
        state: state.clone(),
        root: root.clone(),
        list,
        header,
        folders,
        files,
        system,
        apps,
        apps_label,
        current: RefCell::default(),
        coverage: RefCell::default(),
        generation: Cell::new(0),
        settle: Rc::default(),
        icon_theme: gtk::IconTheme::new(),
        drawn_with: Cell::new((PreviewSize::default(), true)),
    });

    {
        let p = page.clone();
        page.list.connect_selected(move |id| {
            let Some(t) = p.state.theme(id) else { return };
            // The header (and what Apply applies) follows the selection right away; the
            // previews wait for it to rest if it's moving quickly.
            p.header.show(&t, t.id == p.state.current_icon_theme());
            *p.current.borrow_mut() = Some(t.clone());
            let q = p.clone();
            p.settle.run(move || q.show(t));
        });
    }
    {
        let p = page.clone();
        page.header.apply.connect_clicked(move |_| p.apply());
    }
    {
        let p = page.clone();
        page.header.remove.connect_clicked(move |_| {
            let shown = p.current.borrow().clone();
            if let Some(t) = shown {
                super::confirm_remove(&p.state, &p.root, &t);
            }
        });
    }
    {
        let p = page.clone();
        state.on_current_changed(move || p.active_changed());
    }
    {
        let p = page.clone();
        state.on_themes_changed(move || p.reload_list());
    }
    {
        let p = page.clone();
        state.on_settings_changed(move || {
            let s = p.state.settings();
            if p.drawn_with.get() != (s.icon_preview_size, s.show_apps) {
                let shown = p.current.borrow().clone();
                if let Some(t) = shown {
                    p.show(t);
                }
            }
        });
    }
    {
        let p = page.clone();
        state.register_selector("icons", move |id| p.list.select(id));
    }
    {
        // Previews are drawn for the screen's scale, so redraw once that is known.
        let p = page.clone();
        root.connect_scale_factor_notify(move |_| {
            let shown = p.current.borrow().clone();
            if let Some(t) = shown {
                p.show(t);
            }
        });
    }
    page.reload_list();
    root.upcast()
}

impl IconsPage {
    fn reload_list(&self) {
        let entries: Vec<ListEntry> = self
            .state
            .themes
            .borrow()
            .iter()
            .filter(|t| t.has_icons)
            .map(|t| ListEntry {
                id: t.id.clone(),
                name: t.name.clone(),
                subtitle: list_subtitle(t),
            })
            .collect();
        self.list.set_themes(entries, &self.state.current_icon_theme());
    }

    fn active_changed(&self) {
        let active = self.state.current_icon_theme();
        self.list.set_active(&active);
        if let Some(t) = self.current.borrow().as_ref() {
            self.header.set_active(t.id == active, t.user_installed);
        }
    }

    fn show(self: &Rc<Self>, theme: Theme) {
        let generation = self.generation.get() + 1;
        self.generation.set(generation);
        // The previous theme's icons are freed below.
        trim_memory_soon();
        self.header.show(&theme, theme.id == self.state.current_icon_theme());

        let settings = self.state.settings();
        self.drawn_with.set((settings.icon_preview_size, settings.show_apps));
        let (size, app_size) = (settings.icon_preview_size.icon(), settings.icon_preview_size.app_icon());
        let icon_theme = &self.icon_theme;
        icon_theme.set_theme_name(Some(&theme.id));
        let scale = self.root.scale_factor();
        let lookup = |names: &[&str], size: i32| {
            let image = gtk::Image::from_paintable(Some(&icon_theme.lookup_icon(
                names[0],
                &names[1..],
                size,
                scale,
                gtk::TextDirection::None,
                gtk::IconLookupFlags::empty(),
            )));
            image.set_pixel_size(size);
            image
        };
        for (grid, specs) in [(&self.folders, FOLDERS), (&self.files, FILES), (&self.system, SYSTEM)] {
            grid.remove_all();
            for (names, label) in specs {
                grid.append(&preview_tile(&lookup(names, size), label, size));
            }
        }

        // The user's own apps, dimmed where the theme has no icon for them.
        self.apps.remove_all();
        self.apps.set_visible(settings.show_apps);
        self.apps_label.set_visible(settings.show_apps);
        *self.current.borrow_mut() = Some(theme.clone());
        if !settings.show_apps {
            return;
        }
        let mut tiles = Vec::new();
        for app in &self.state.apps {
            let image = match &app.icon {
                AppIcon::Named(n) => lookup(&[n.as_str()], app_size),
                AppIcon::File(p) => {
                    let i = gtk::Image::from_file(p);
                    i.set_pixel_size(app_size);
                    i
                }
            };
            let tile = preview_tile(&image, &app.name, app_size);
            tile.set_tooltip_text(Some(&app.name));
            self.apps.append(&tile);
            tiles.push((tile, app.icon.clone()));
        }
        self.apps_label.set_label("Your apps");

        let cached = self.coverage.borrow().get(&theme.id).cloned();
        match cached {
            Some(names) => self.mark_coverage(&names, &tiles),
            None => {
                let p = self.clone();
                let id = theme.id.clone();
                let wanted: Vec<String> = tiles
                    .iter()
                    .filter_map(|(_, icon)| match icon {
                        AppIcon::Named(n) => Some(n.clone()),
                        AppIcon::File(_) => None,
                    })
                    .collect();
                spawn(
                    move || themes::icons_among(&id, &wanted.into_iter().collect()),
                    move |names| {
                        trim_memory_soon();
                        let names = Rc::new(names);
                        p.coverage.borrow_mut().insert(theme.id.clone(), names.clone());
                        if p.generation.get() == generation {
                            p.mark_coverage(&names, &tiles);
                        }
                    },
                );
            }
        }
    }

    fn mark_coverage(&self, names: &HashSet<String>, tiles: &[(gtk::Box, AppIcon)]) {
        let (mut covered, mut themable) = (0, 0);
        for (tile, icon) in tiles {
            match icon {
                AppIcon::Named(n) => {
                    themable += 1;
                    if names.contains(n) {
                        covered += 1;
                    } else {
                        tile.add_css_class("uncovered");
                        tile.set_tooltip_text(Some(
                            "Not in this theme, so the app's own icon is used",
                        ));
                    }
                }
                AppIcon::File(_) => {
                    tile.add_css_class("uncovered");
                    tile.set_tooltip_text(Some(
                        "This app points at a fixed image file, so no theme can change its icon",
                    ));
                }
            }
        }
        self.apps_label.set_label(&format!(
            "Your apps · this theme has icons for {covered} of {themable}"
        ));
    }

    fn apply(self: &Rc<Self>) {
        let Some(theme) = self.current.borrow().clone() else { return };
        self.header.apply.set_sensitive(false);
        let p = self.clone();
        let id = theme.id.clone();
        let desktop = self.state.desktop();
        spawn(
            move || desktop::apply_icon_theme(desktop, &id),
            move |res| match res {
                Ok(applied) => {
                    p.state.report_applied(&theme.name, applied, &p.root);
                    // Show it as active right away; the desktop catches up shortly.
                    if p.current.borrow().as_ref().is_some_and(|t| t.id == theme.id) {
                        p.header.set_active(true, theme.user_installed);
                    }
                    p.list.set_active(&theme.id);
                }
                Err(e) => {
                    p.header.apply.set_sensitive(true);
                    p.state.toast(&format!("Could not apply {}: {e}", theme.name));
                }
            },
        );
    }
}

pub fn list_subtitle(t: &Theme) -> String {
    let origin = if t.user_installed { "Installed by you" } else { "System" };
    if t.name != t.id {
        format!("{} · {origin}", t.id)
    } else {
        origin.to_string()
    }
}

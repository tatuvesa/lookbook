//! Cursors page: installed cursor themes, with animated previews of each cursor state.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::glib;

use super::icons_page::list_subtitle;
use super::theme_list::{ListEntry, ThemeList};
use super::{section_label, spawn, trim_memory_soon, AppState, Settle, ThemeHeader};
use crate::desktop;
use crate::settings::PreviewSize;
use crate::cursors::{self, RawCursor};
use crate::themes::Theme;

const SIZES: &[i32] = &[24, 32, 40, 48, 64, 96];

pub struct CursorsPage {
    state: Rc<AppState>,
    pub root: gtk::Box,
    list: Rc<ThemeList>,
    header: ThemeHeader,
    size: gtk::DropDown,
    sizes: RefCell<Vec<i32>>,
    grid: gtk::FlowBox,
    current: RefCell<Option<Theme>>,
    generation: Cell<u64>,
    settle: Rc<Settle>,
    /// The settings the previews were last drawn with.
    drawn_with: Cell<(PreviewSize, bool)>,
}

pub fn build(state: &Rc<AppState>) -> gtk::Widget {
    let list = ThemeList::new();
    let header = ThemeHeader::new();

    let mut sizes = SIZES.to_vec();
    let current_size = state.cursor_size();
    if !sizes.contains(&current_size) {
        sizes.push(current_size);
        sizes.sort_unstable();
    }
    let labels: Vec<String> = sizes.iter().map(|s| format!("Size {s}")).collect();
    let label_refs: Vec<&str> = labels.iter().map(String::as_str).collect();
    let size = gtk::DropDown::from_strings(&label_refs);
    size.set_valign(gtk::Align::Center);
    size.set_tooltip_text(Some("Cursor size"));
    size.set_selected(sizes.iter().position(|s| *s == current_size).unwrap_or(0) as u32);
    header.actions.prepend(&size);

    let grid = gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .homogeneous(true)
        .min_children_per_line(2)
        .max_children_per_line(8)
        .column_spacing(14)
        .row_spacing(14)
        .valign(gtk::Align::Start)
        .build();

    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(14)
        .margin_top(24)
        .margin_bottom(32)
        .margin_start(32)
        .margin_end(32)
        .build();
    content.append(&header.widget);
    content.append(&section_label("Cursor states"));
    content.append(
        &gtk::Label::builder()
            .label("Hover over a preview to try that cursor.")
            .xalign(0.0)
            .css_classes(["dim-label"])
            .build(),
    );
    content.append(&grid);

    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .hexpand(true)
        .child(&content)
        .build();
    let root = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    root.append(&list.widget);
    root.append(&gtk::Separator::new(gtk::Orientation::Vertical));
    root.append(&scroller);

    let page = Rc::new(CursorsPage {
        state: state.clone(),
        root: root.clone(),
        list,
        header,
        size,
        sizes: RefCell::new(sizes),
        grid,
        current: RefCell::default(),
        generation: Cell::new(0),
        settle: Rc::default(),
        drawn_with: Cell::new((PreviewSize::default(), true)),
    });

    {
        let p = page.clone();
        page.list.connect_selected(move |id| {
            let Some(t) = p.state.theme(id) else { return };
            // As on the Icons page: the header follows at once, the previews once the
            // selection rests.
            p.header.show(&t, p.is_active(&t));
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
        // A different size is a change worth applying, even for the active theme.
        let p = page.clone();
        page.size.connect_selected_notify(move |_| p.active_changed());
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
            if p.drawn_with.get() != (s.cursor_preview_size, s.animate_cursors) {
                let shown = p.current.borrow().clone();
                if let Some(t) = shown {
                    p.show(t);
                }
            }
        });
    }
    {
        let p = page.clone();
        state.register_selector("cursors", move |id| p.list.select(id));
    }
    {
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

impl CursorsPage {
    fn reload_list(&self) {
        let entries: Vec<ListEntry> = self
            .state
            .themes
            .borrow()
            .iter()
            .filter(|t| t.has_cursors)
            .map(|t| ListEntry {
                id: t.id.clone(),
                name: t.name.clone(),
                subtitle: list_subtitle(t),
            })
            .collect();
        self.list.set_themes(entries, &self.state.current_cursor_theme());
    }

    fn selected_size(&self) -> i32 {
        self.sizes
            .borrow()
            .get(self.size.selected() as usize)
            .copied()
            .unwrap_or(24)
    }

    fn is_active(&self, theme: &Theme) -> bool {
        theme.id == self.state.current_cursor_theme()
            && self.selected_size() == self.state.cursor_size()
    }

    fn active_changed(&self) {
        self.list.set_active(&self.state.current_cursor_theme());
        if let Some(t) = self.current.borrow().as_ref() {
            self.header.set_active(self.is_active(t), t.user_installed);
        }
    }

    fn show(self: &Rc<Self>, theme: Theme) {
        let generation = self.generation.get() + 1;
        self.generation.set(generation);
        self.header.show(&theme, self.is_active(&theme));
        *self.current.borrow_mut() = Some(theme.clone());
        let settings = self.state.settings();
        self.drawn_with.set((settings.cursor_preview_size, settings.animate_cursors));
        let (size, animated) = (settings.cursor_preview_size.cursor(), settings.animate_cursors);

        let p = self.clone();
        let id = theme.id.clone();
        let target = (size * self.root.scale_factor()) as u32;
        spawn(
            move || {
                cursors::STATES
                    .iter()
                    .map(|(_, names)| cursors::load(&id, names, target))
                    .collect::<Vec<_>>()
            },
            move |loaded| {
                if p.generation.get() != generation {
                    return;
                }
                p.grid.remove_all();
                for ((label, _), cursor) in cursors::STATES.iter().zip(loaded) {
                    p.add_tile(label, cursor, size, animated);
                }
                trim_memory_soon();
            },
        );
    }

    fn add_tile(&self, label: &str, cursor: Option<RawCursor>, size: i32, animated: bool) {
        let image = gtk::Image::builder()
            .pixel_size(size)
            .halign(gtk::Align::Center)
            .build();
        let tile = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(8)
            .css_classes(["card", "cursor-tile"])
            .build();
        tile.append(&image);
        tile.append(&gtk::Label::builder().label(label).css_classes(["caption"]).build());
        self.grid.append(&tile);

        let Some(cursor) = cursor else {
            image.set_icon_name(Some("action-unavailable-symbolic"));
            image.set_pixel_size(32);
            image.set_size_request(size, size);
            tile.add_css_class("uncovered");
            tile.set_tooltip_text(Some("This theme has no cursor for this state"));
            return;
        };
        if cursor.inherited {
            tile.add_css_class("uncovered");
            tile.set_tooltip_text(Some(
                "Not in this theme; borrowed from the theme it falls back to",
            ));
        }
        let frames = cursors::frames(&cursor);
        if let Some((first, _)) = frames.first() {
            image.set_paintable(Some(first));
        }
        if let Some(c) = cursors::gdk_cursor(&cursor) {
            tile.set_cursor(Some(&c));
        }
        if animated && frames.len() > 1 {
            animate(&image, frames);
        }
    }

    fn apply(self: &Rc<Self>) {
        let Some(theme) = self.current.borrow().clone() else { return };
        let size = self.selected_size();
        self.header.apply.set_sensitive(false);
        let p = self.clone();
        let id = theme.id.clone();
        let desktop = self.state.desktop();
        spawn(
            move || desktop::apply_cursor_theme(desktop, &id, size),
            move |res| match res {
                Ok(mut applied) => {
                    applied.how.push_str(". Apps that are already open may keep the old cursor until restarted");
                    p.state.report_applied(&format!("{} (size {size})", theme.name), applied, &p.root);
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

/// Cycles through animation frames until the image is removed.
fn animate(image: &gtk::Image, frames: Vec<(gtk::gdk::Texture, u32)>) {
    let weak = image.downgrade();
    let index = Cell::new(0usize);
    let delay = frames[0].1.clamp(16, 1000) as u64;
    glib::timeout_add_local(Duration::from_millis(delay), move || {
        let Some(image) = weak.upgrade() else { return glib::ControlFlow::Break };
        if image.root().is_none() {
            return glib::ControlFlow::Break;
        }
        let next = (index.get() + 1) % frames.len();
        index.set(next);
        image.set_paintable(Some(&frames[next].0));
        glib::ControlFlow::Continue
    });
}

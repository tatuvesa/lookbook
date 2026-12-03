//! Explore page: browse icon and cursor themes from the Pling store and install them.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use super::thumb::Thumb;
use super::{load_picture, spawn, trim_memory_soon, AppState};
use crate::store::{self, Item, Kind, Sort};

const SORTS: &[(Sort, &str)] = &[
    (Sort::Downloads, "Most downloaded"),
    (Sort::Rating, "Top rated"),
    (Sort::Newest, "Newest"),
];

pub struct ExplorePage {
    state: Rc<AppState>,
    pub root: gtk::Box,
    kind: Cell<Kind>,
    sort: Cell<Sort>,
    query: RefCell<String>,
    page: Cell<u32>,
    generation: Cell<u64>,
    items: RefCell<Vec<Item>>,
    badges: RefCell<Vec<(String, gtk::Label)>>,
    flow: gtk::FlowBox,
    more: gtk::Button,
    view: gtk::Stack,
    error: adw::StatusPage,
}

pub fn build(state: &Rc<AppState>) -> gtk::Widget {
    let kinds = adw::ToggleGroup::new();
    kinds.add(adw::Toggle::builder().name("icons").label("Icons").build());
    kinds.add(adw::Toggle::builder().name("cursors").label("Cursors").build());
    kinds.set_active_name(Some("icons"));

    let search = gtk::SearchEntry::builder()
        .placeholder_text("Search the store")
        .hexpand(true)
        .build();
    let sort_labels: Vec<&str> = SORTS.iter().map(|(_, l)| *l).collect();
    let sort = gtk::DropDown::from_strings(&sort_labels);

    let bar = gtk::Box::builder()
        .spacing(12)
        .margin_top(12)
        .margin_bottom(12)
        .margin_start(18)
        .margin_end(18)
        .build();
    bar.append(&kinds);
    bar.append(&search);
    bar.append(&sort);

    let flow = gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .activate_on_single_click(true)
        .homogeneous(true)
        .min_children_per_line(1)
        .max_children_per_line(6)
        .column_spacing(18)
        .row_spacing(18)
        .valign(gtk::Align::Start)
        .build();
    let more = gtk::Button::builder()
        .label("Load more")
        .halign(gtk::Align::Center)
        .css_classes(["pill"])
        .build();
    let results = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(24)
        .margin_top(6)
        .margin_bottom(24)
        .margin_start(18)
        .margin_end(18)
        .build();
    results.append(&flow);
    results.append(&more);
    let results_scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&results)
        .build();

    let spinner = adw::Spinner::builder()
        .width_request(48)
        .height_request(48)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .build();
    let error = adw::StatusPage::builder()
        .icon_name("network-offline-symbolic")
        .title("Couldn't load the store")
        .build();
    let retry = gtk::Button::builder()
        .label("Try again")
        .halign(gtk::Align::Center)
        .css_classes(["pill", "suggested-action"])
        .build();
    error.set_child(Some(&retry));
    let empty = adw::StatusPage::builder()
        .icon_name("system-search-symbolic")
        .title("No themes found")
        .description("Try a different search.")
        .build();

    let view = gtk::Stack::builder().vexpand(true).build();
    view.add_named(&spinner, Some("loading"));
    view.add_named(&error, Some("error"));
    view.add_named(&empty, Some("empty"));
    view.add_named(&results_scroller, Some("results"));

    let footer = gtk::Label::builder()
        .label("Themes come from the Pling store (gnome-look.org) and install into ~/.local/share/icons, without sudo.")
        .css_classes(["dim-label", "caption"])
        .margin_top(6)
        .margin_bottom(8)
        .build();

    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root.append(&bar);
    root.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    root.append(&view);
    root.append(&footer);

    let page = Rc::new(ExplorePage {
        state: state.clone(),
        root: root.clone(),
        kind: Cell::new(Kind::Icons),
        sort: Cell::new(Sort::Downloads),
        query: RefCell::default(),
        page: Cell::new(0),
        generation: Cell::new(0),
        items: RefCell::default(),
        badges: RefCell::default(),
        flow,
        more,
        view,
        error,
    });

    {
        let p = page.clone();
        kinds.connect_active_name_notify(move |g| {
            p.kind.set(if g.active_name().as_deref() == Some("cursors") {
                Kind::Cursors
            } else {
                Kind::Icons
            });
            p.reload();
        });
    }
    {
        let p = page.clone();
        sort.connect_selected_notify(move |d| {
            p.sort.set(SORTS.get(d.selected() as usize).map(|s| s.0).unwrap_or(Sort::Downloads));
            p.reload();
        });
    }
    {
        let p = page.clone();
        search.connect_search_changed(move |s| {
            *p.query.borrow_mut() = s.text().to_string();
            p.reload();
        });
    }
    {
        let p = page.clone();
        page.more.connect_clicked(move |_| {
            p.page.set(p.page.get() + 1);
            p.load_page();
        });
    }
    {
        let p = page.clone();
        retry.connect_clicked(move |_| p.reload());
    }
    {
        let p = page.clone();
        page.flow.connect_child_activated(move |_, child| {
            let item = p.items.borrow().get(child.index().max(0) as usize).cloned();
            if let Some(item) = item {
                p.open_details(item);
            }
        });
    }
    {
        // Load the store the first time the page is opened, not at startup.
        let p = page.clone();
        let loaded = Cell::new(false);
        root.connect_map(move |_| {
            if !loaded.replace(true) {
                p.reload();
            }
        });
    }
    {
        let p = page.clone();
        state.on_themes_changed(move || p.refresh_badges());
    }
    root.upcast()
}

impl ExplorePage {
    fn reload(self: &Rc<Self>) {
        self.generation.set(self.generation.get() + 1);
        self.page.set(0);
        self.items.borrow_mut().clear();
        self.badges.borrow_mut().clear();
        self.flow.remove_all();
        trim_memory_soon();
        self.view.set_visible_child_name("loading");
        self.load_page();
    }

    fn load_page(self: &Rc<Self>) {
        let generation = self.generation.get();
        let (kind, sort, page) = (self.kind.get(), self.sort.get(), self.page.get());
        let query = self.query.borrow().clone();
        self.more.set_sensitive(false);
        let p = self.clone();
        spawn(
            move || store::search(kind, sort, &query, page),
            move |res| {
                if p.generation.get() != generation {
                    return;
                }
                p.more.set_sensitive(true);
                match res {
                    Ok(result) => {
                        for item in &result.items {
                            p.flow.append(&p.card(item));
                        }
                        let got_new = !result.items.is_empty();
                        p.items.borrow_mut().extend(result.items);
                        let count = p.items.borrow().len() as u64;
                        p.more.set_visible(got_new && count < result.total);
                        p.view.set_visible_child_name(if count == 0 { "empty" } else { "results" });
                    }
                    Err(e) if page == 0 => {
                        p.error.set_description(Some(&glib::markup_escape_text(&e)));
                        p.view.set_visible_child_name("error");
                    }
                    Err(e) => {
                        p.page.set(page.saturating_sub(1));
                        p.state.toast(&e);
                    }
                }
            },
        );
    }

    fn card(&self, item: &Item) -> gtk::Widget {
        let thumb = Thumb::new();
        thumb.add_css_class("thumb");
        if let Some(url) = &item.thumb {
            load_picture(thumb.picture(), url.clone());
        }
        // A small max width keeps the card's preferred width down; the labels still
        // fill whatever width the card gets.
        let name = gtk::Label::builder()
            .label(&item.name)
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .max_width_chars(10)
            .tooltip_text(&item.name)
            .css_classes(["heading"])
            .build();
        let meta = gtk::Label::builder()
            .label(format!(
                "by {} · {} downloads",
                item.author,
                store::format_count(item.downloads)
            ))
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .max_width_chars(10)
            .css_classes(["dim-label", "caption"])
            .build();
        let badge = gtk::Label::builder()
            .label("Installed")
            .xalign(0.0)
            .css_classes(["installed-badge"])
            .visible(!store::installed_files(&item.id).is_empty())
            .build();
        self.badges.borrow_mut().push((item.id.clone(), badge.clone()));

        let text = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(4)
            .margin_top(10)
            .margin_bottom(12)
            .margin_start(12)
            .margin_end(12)
            .build();
        text.append(&name);
        text.append(&meta);
        text.append(&badge);
        let card = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .overflow(gtk::Overflow::Hidden)
            .css_classes(["card", "store-card"])
            .build();
        card.append(&thumb);
        card.append(&text);
        card.set_cursor_from_name(Some("pointer"));
        card.upcast()
    }

    fn refresh_badges(&self) {
        for (id, badge) in self.badges.borrow().iter() {
            badge.set_visible(!store::installed_files(id).is_empty());
        }
    }

    fn open_details(self: &Rc<Self>, item: Item) {
        let dialog = adw::Dialog::builder()
            .title(&item.name)
            .content_width(820)
            .content_height(820)
            .build();
        let toasts = adw::ToastOverlay::new();
        let body = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(16)
            .margin_top(12)
            .margin_bottom(24)
            .margin_start(24)
            .margin_end(24)
            .build();

        if !item.previews.is_empty() {
            let carousel = adw::Carousel::builder().height_request(400).spacing(12).build();
            // Pictures are fetched as they come into view, plus the next one so it's ready,
            // rather than all of them when the dialog opens.
            let unloaded: Rc<RefCell<Vec<Option<(glib::WeakRef<gtk::Picture>, String)>>>> = Rc::default();
            for url in &item.previews {
                let pic = gtk::Picture::builder()
                    .content_fit(gtk::ContentFit::Contain)
                    .can_shrink(true)
                    .hexpand(true)
                    .build();
                carousel.append(&pic);
                unloaded.borrow_mut().push(Some((pic.downgrade(), url.clone())));
            }
            let load_near = move |page: usize| {
                for i in [page, page + 1] {
                    let next = unloaded.borrow_mut().get_mut(i).and_then(Option::take);
                    if let Some((pic, url)) = next {
                        if let Some(pic) = pic.upgrade() {
                            load_picture(&pic, url);
                        }
                    }
                }
            };
            load_near(0);
            carousel.connect_page_changed(move |_, page| load_near(page as usize));
            body.append(&carousel);
            if item.previews.len() > 1 {
                let dots = adw::CarouselIndicatorDots::builder().carousel(&carousel).build();
                let prev = gtk::Button::builder()
                    .icon_name("go-previous-symbolic")
                    .tooltip_text("Previous picture")
                    .css_classes(["circular", "flat"])
                    .build();
                let next = gtk::Button::builder()
                    .icon_name("go-next-symbolic")
                    .tooltip_text("Next picture")
                    .css_classes(["circular", "flat"])
                    .build();
                for (button, step) in [(&prev, -1.0), (&next, 1.0)] {
                    let carousel = carousel.clone();
                    button.connect_clicked(move |_| {
                        let n = carousel.n_pages();
                        if n == 0 {
                            return;
                        }
                        let target = (carousel.position().round() + step).rem_euclid(n as f64) as u32;
                        carousel.scroll_to(&carousel.nth_page(target), true);
                    });
                }
                let nav = gtk::Box::builder().halign(gtk::Align::Center).spacing(6).build();
                nav.append(&prev);
                nav.append(&dots);
                nav.append(&next);
                body.append(&nav);
            }
        }

        let title = gtk::Label::builder()
            .label(&item.name)
            .xalign(0.0)
            .wrap(true)
            .css_classes(["title-2"])
            .build();
        let mut meta = format!("by {} · {} downloads", item.author, store::format_count(item.downloads));
        if item.score > 0 {
            meta.push_str(&format!(" · rated {:.1}/10", item.score as f64 / 10.0));
        }
        let meta = gtk::Label::builder()
            .label(meta)
            .xalign(0.0)
            .css_classes(["dim-label"])
            .build();
        let header = gtk::Box::builder().spacing(12).build();
        let header_text = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(4)
            .hexpand(true)
            .build();
        header_text.append(&title);
        header_text.append(&meta);
        header.append(&header_text);
        if !item.page_url.is_empty() {
            let link = gtk::LinkButton::with_label(&item.page_url, "Store page");
            link.set_valign(gtk::Align::Center);
            header.append(&link);
        }
        body.append(&header);

        body.append(&super::section_label("Downloads"));
        if item.files.is_empty() {
            body.append(
                &gtk::Label::builder()
                    .label("This entry has no downloads that can be installed directly. Check its store page.")
                    .xalign(0.0)
                    .wrap(true)
                    .css_classes(["dim-label"])
                    .build(),
            );
        } else {
            let installed = store::installed_files(&item.id);
            let list = gtk::ListBox::builder()
                .selection_mode(gtk::SelectionMode::None)
                .css_classes(["boxed-list"])
                .build();
            for file in &item.files {
                let row = adw::ActionRow::builder()
                    .title(&file.name)
                    .subtitle(store::format_size(file.size_kb))
                    .use_markup(false)
                    .build();
                let is_installed = installed.contains(&file.name);
                let button = gtk::Button::builder()
                    .label(if is_installed { "Reinstall" } else { "Install" })
                    .valign(gtk::Align::Center)
                    .build();
                if !is_installed {
                    button.add_css_class("suggested-action");
                }
                let p = self.clone();
                let (item_id, index) = (item.id.clone(), file.index);
                // Weak, so the closed dialog and its pictures can be freed: the button
                // lives inside the dialog, and a strong reference back would keep it alive.
                let (dialog, toasts) = (dialog.downgrade(), toasts.downgrade());
                button.connect_clicked(move |b| {
                    if let (Some(dialog), Some(toasts)) = (dialog.upgrade(), toasts.upgrade()) {
                        p.install(b, item_id.clone(), index, &dialog, &toasts);
                    }
                });
                row.add_suffix(&button);
                list.append(&row);
            }
            body.append(&list);
        }

        if !item.description.is_empty() {
            body.append(&super::section_label("About"));
            let mut text: String = item.description.chars().take(4000).collect();
            if text.len() < item.description.len() {
                text.push('…');
            }
            body.append(
                &gtk::Label::builder()
                    .label(text)
                    .xalign(0.0)
                    .wrap(true)
                    .selectable(true)
                    .build(),
            );
        }

        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .child(&body)
            .build();
        // The dialog has its own toasts: the window's would be hidden behind it.
        toasts.set_child(Some(&scroller));
        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&adw::HeaderBar::new());
        toolbar.set_content(Some(&toasts));
        dialog.set_child(Some(&toolbar));
        // Its pictures are freed once it closes.
        dialog.connect_closed(|_| trim_memory_soon());
        dialog.present(Some(&self.root));
    }

    fn install(
        self: &Rc<Self>,
        button: &gtk::Button,
        item_id: String,
        index: u32,
        dialog: &adw::Dialog,
        toasts: &adw::ToastOverlay,
    ) {
        button.set_sensitive(false);
        button.set_label("Installing…");
        // Weak: the dialog may be closed, and freed, before the download finishes.
        let (button, dialog, toasts) = (button.downgrade(), dialog.downgrade(), toasts.downgrade());
        let page = match self.kind.get() {
            Kind::Icons => "icons",
            Kind::Cursors => "cursors",
        };
        let p = self.clone();
        spawn(
            move || store::install(&item_id, index),
            move |res| {
                let toast = match res {
                    Ok(ids) => {
                        p.state.refresh_themes();
                        if let Some(button) = button.upgrade() {
                            button.set_label("Installed");
                            button.remove_css_class("suggested-action");
                        }
                        let title = if ids.len() == 1 {
                            format!("Installed {}", ids[0])
                        } else {
                            format!("Installed {} themes: {}", ids.len(), ids.join(", "))
                        };
                        let toast = adw::Toast::builder()
                            .title(glib::markup_escape_text(&title))
                            .button_label("Show")
                            .timeout(8)
                            .build();
                        let state = p.state.clone();
                        let first = ids[0].clone();
                        toast.connect_button_clicked(move |_| {
                            if let Some(dialog) = dialog.upgrade() {
                                dialog.close();
                            }
                            state.show_theme(page, &first);
                        });
                        toast
                    }
                    Err(e) => {
                        if let Some(button) = button.upgrade() {
                            button.set_sensitive(true);
                            button.set_label("Install");
                        }
                        adw::Toast::builder()
                            .title(glib::markup_escape_text(&format!("Install failed: {e}")))
                            .timeout(10)
                            .build()
                    }
                };
                // In the dialog while it is open, otherwise in the main window.
                match toasts.upgrade().filter(|t| t.root().is_some()) {
                    Some(toasts) => toasts.add_toast(toast),
                    None => p.state.toasts.add_toast(toast),
                }
            },
        );
    }
}

//! The searchable sidebar list of themes used by the Icons and Cursors pages.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use gtk::prelude::*;

pub struct ListEntry {
    pub id: String,
    pub name: String,
    pub subtitle: String,
}

pub struct ThemeList {
    pub widget: gtk::Box,
    listbox: gtk::ListBox,
    checks: RefCell<HashMap<String, gtk::Image>>,
    rows: RefCell<HashMap<String, gtk::ListBoxRow>>,
    haystacks: Rc<RefCell<HashMap<String, String>>>,
    on_select: RefCell<Option<Rc<dyn Fn(&str)>>>,
    rebuilding: Cell<bool>,
}

impl ThemeList {
    pub fn new() -> Rc<Self> {
        let search = gtk::SearchEntry::builder()
            .placeholder_text("Search installed themes")
            .margin_top(10)
            .margin_bottom(6)
            .margin_start(10)
            .margin_end(10)
            .build();
        let listbox = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::Single)
            .css_classes(["navigation-sidebar"])
            .build();
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(&listbox)
            .build();
        let widget = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .width_request(290)
            .build();
        widget.append(&search);
        widget.append(&scroller);

        let haystacks: Rc<RefCell<HashMap<String, String>>> = Rc::default();
        {
            let haystacks = haystacks.clone();
            let search = search.clone();
            listbox.set_filter_func(move |row| {
                let q = search.text().to_lowercase();
                q.is_empty()
                    || haystacks
                        .borrow()
                        .get(row.widget_name().as_str())
                        .is_some_and(|h| h.contains(&q))
            });
        }
        {
            let listbox = listbox.clone();
            search.connect_search_changed(move |_| listbox.invalidate_filter());
        }

        let this = Rc::new(Self {
            widget,
            listbox,
            checks: RefCell::default(),
            rows: RefCell::default(),
            haystacks,
            on_select: RefCell::default(),
            rebuilding: Cell::new(false),
        });
        let weak = Rc::downgrade(&this);
        this.listbox.connect_row_selected(move |_, row| {
            let (Some(this), Some(row)) = (weak.upgrade(), row) else { return };
            if this.rebuilding.get() {
                return;
            }
            let f = this.on_select.borrow().clone();
            if let Some(f) = f {
                f(row.widget_name().as_str());
            }
        });
        this
    }

    pub fn connect_selected(&self, f: impl Fn(&str) + 'static) {
        *self.on_select.borrow_mut() = Some(Rc::new(f));
    }

    pub fn selected(&self) -> Option<String> {
        self.listbox.selected_row().map(|r| r.widget_name().to_string())
    }

    /// Replaces the rows, keeping the selection where possible (else the active theme).
    pub fn set_themes(&self, entries: Vec<ListEntry>, active: &str) {
        let previous = self.selected();
        self.rebuilding.set(true);
        self.listbox.remove_all();
        let (mut checks, mut rows, mut hay) = (HashMap::new(), HashMap::new(), HashMap::new());
        for e in &entries {
            let title = gtk::Label::builder()
                .label(&e.name)
                .xalign(0.0)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .build();
            let sub = gtk::Label::builder()
                .label(&e.subtitle)
                .xalign(0.0)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .css_classes(["dim-label", "caption"])
                .build();
            let text = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(2)
                .hexpand(true)
                .build();
            text.append(&title);
            text.append(&sub);
            let check = gtk::Image::builder()
                .icon_name("object-select-symbolic")
                .tooltip_text("Active")
                .visible(e.id == active)
                .build();
            let content = gtk::Box::builder()
                .spacing(8)
                .margin_top(4)
                .margin_bottom(4)
                .build();
            content.append(&text);
            content.append(&check);
            let row = gtk::ListBoxRow::builder().child(&content).build();
            row.set_widget_name(&e.id);
            self.listbox.append(&row);
            checks.insert(e.id.clone(), check);
            rows.insert(e.id.clone(), row);
            hay.insert(e.id.clone(), format!("{} {}", e.name, e.id).to_lowercase());
        }
        *self.checks.borrow_mut() = checks;
        *self.rows.borrow_mut() = rows;
        *self.haystacks.borrow_mut() = hay;
        self.rebuilding.set(false);

        let target = previous
            .filter(|id| self.rows.borrow().contains_key(id))
            .or_else(|| self.rows.borrow().contains_key(active).then(|| active.to_string()))
            .or_else(|| entries.first().map(|e| e.id.clone()));
        if let Some(id) = target {
            self.select(&id);
        }
    }

    pub fn select(&self, id: &str) {
        let row = self.rows.borrow().get(id).cloned();
        if let Some(row) = row {
            if self.listbox.selected_row().as_ref() == Some(&row) {
                // Already selected: announce it again so the page refreshes.
                let f = self.on_select.borrow().clone();
                if let Some(f) = f {
                    f(id);
                }
            } else {
                self.listbox.select_row(Some(&row));
            }
            let listbox = self.listbox.clone();
            gtk::glib::idle_add_local_once(move || {
                if let Some(r) = listbox.selected_row() {
                    r.grab_focus();
                }
            });
        }
    }

    pub fn set_active(&self, id: &str) {
        for (k, check) in self.checks.borrow().iter() {
            check.set_visible(k == id);
        }
    }
}

//! A picture with a fixed preferred size. A plain `gtk::Picture` asks for the full size of
//! its image, which made store cards as wide as their (large) thumbnails.

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

mod imp {
    use super::*;
    use std::cell::OnceCell;

    #[derive(Default)]
    pub struct Thumb {
        pub picture: OnceCell<gtk::Picture>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Thumb {
        const NAME: &'static str = "LookbookThumb";
        type Type = super::Thumb;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Thumb {
        fn constructed(&self) {
            self.parent_constructed();
            let picture = gtk::Picture::builder()
                .content_fit(gtk::ContentFit::Cover)
                .can_shrink(true)
                .build();
            picture.set_parent(&*self.obj());
            let _ = self.picture.set(picture);
        }

        fn dispose(&self) {
            if let Some(p) = self.picture.get() {
                p.unparent();
            }
        }
    }

    impl WidgetImpl for Thumb {
        fn measure(&self, orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            match orientation {
                gtk::Orientation::Horizontal => (220, 270, -1, -1),
                _ => (165, 165, -1, -1),
            }
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            if let Some(p) = self.picture.get() {
                p.allocate(width, height, baseline, None);
            }
        }
    }
}

glib::wrapper! {
    pub struct Thumb(ObjectSubclass<imp::Thumb>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Thumb {
    pub fn new() -> Self {
        glib::Object::new()
    }

    pub fn picture(&self) -> &gtk::Picture {
        self.imp().picture.get().expect("constructed")
    }
}

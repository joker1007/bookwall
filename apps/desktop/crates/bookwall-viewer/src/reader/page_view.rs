//! The widget that paints the current page.

use relm4::gtk::subclass::prelude::*;
use relm4::gtk::{self, gdk, glib, graphene, gsk, prelude::*};

mod imp {
    use std::cell::RefCell;

    use super::*;

    #[derive(Debug, Default)]
    pub struct PageView {
        pub(super) texture: RefCell<Option<gdk::Texture>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for PageView {
        const NAME: &'static str = "BookwallPageView";
        type Type = super::PageView;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for PageView {}

    impl WidgetImpl for PageView {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let widget = self.obj();
            let (width, height) = (widget.width() as f32, widget.height() as f32);
            snapshot.append_color(
                &gdk::RGBA::BLACK,
                &graphene::Rect::new(0.0, 0.0, width, height),
            );

            let texture = self.texture.borrow();
            let Some(texture) = texture.as_ref() else {
                return;
            };
            let (page_width, page_height) = (texture.width() as f32, texture.height() as f32);
            if page_width <= 0.0 || page_height <= 0.0 {
                return;
            }
            let scale = (width / page_width).min(height / page_height);
            let (shown_width, shown_height) = (page_width * scale, page_height * scale);
            let bounds = graphene::Rect::new(
                (width - shown_width) / 2.0,
                (height - shown_height) / 2.0,
                shown_width,
                shown_height,
            );
            snapshot.append_scaled_texture(texture, gsk::ScalingFilter::Trilinear, &bounds);
        }
    }
}

glib::wrapper! {
    /// Paints one page scaled to fit, centered on black.
    pub struct PageView(ObjectSubclass<imp::PageView>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for PageView {
    fn default() -> Self {
        glib::Object::builder()
            .property("hexpand", true)
            .property("vexpand", true)
            .property("focusable", true)
            .build()
    }
}

impl PageView {
    pub fn set_texture(&self, texture: Option<&gdk::Texture>) {
        let imp = self.imp();
        if imp.texture.borrow().as_ref() == texture {
            return;
        }
        imp.texture.replace(texture.cloned());
        self.queue_draw();
    }
}

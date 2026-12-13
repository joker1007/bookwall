//! The widget that paints the pages on screen.

use bookwall_core::page::PageArea;
use bookwall_core::reader::Placement;
use relm4::gtk::subclass::prelude::*;
use relm4::gtk::{self, gdk, glib, graphene, gsk, prelude::*};

/// A page texture and where to draw it.
#[derive(Debug, Clone, PartialEq)]
pub struct PlacedPage {
    pub texture: gdk::Texture,
    pub placement: Placement,
    /// The areas of the page whose text is selected.
    pub selected: Vec<PageArea>,
}

/// The tint over selected text.
const SELECTION: gdk::RGBA = gdk::RGBA::new(0.21, 0.52, 0.89, 0.35);

mod imp {
    use std::cell::{Cell, RefCell};

    use super::*;

    type ResizeHandler = Box<dyn Fn(i32, i32)>;

    #[derive(Default)]
    pub struct PageView {
        pub(super) pages: RefCell<Vec<PlacedPage>>,
        pub(super) resized: RefCell<Option<ResizeHandler>>,
        size: Cell<(i32, i32)>,
    }

    impl std::fmt::Debug for PageView {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("PageView")
                .field("pages", &self.pages)
                .field("size", &self.size)
                .finish_non_exhaustive()
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for PageView {
        const NAME: &'static str = "BookwallPageView";
        type Type = super::PageView;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for PageView {}

    impl WidgetImpl for PageView {
        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            self.parent_size_allocate(width, height, baseline);
            if self.size.replace((width, height)) != (width, height)
                && let Some(resized) = self.resized.borrow().as_ref()
            {
                resized(width, height);
            }
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let widget = self.obj();
            let viewport =
                graphene::Rect::new(0.0, 0.0, widget.width() as f32, widget.height() as f32);
            snapshot.append_color(&gdk::RGBA::BLACK, &viewport);
            snapshot.push_clip(&viewport);
            for page in self.pages.borrow().iter() {
                let Placement {
                    source_left,
                    source_right,
                    bounds,
                    ..
                } = page.placement;
                let shown = source_right - source_left;
                if shown <= 0.0 {
                    continue;
                }
                // Draw the whole texture so that its visible strip lands on
                // the bounds, and clip the rest away.
                let full_width = bounds.width / shown;
                let texture_bounds = graphene::Rect::new(
                    bounds.x - source_left * full_width,
                    bounds.y,
                    full_width,
                    bounds.height,
                );
                snapshot.push_clip(&graphene::Rect::new(
                    bounds.x,
                    bounds.y,
                    bounds.width,
                    bounds.height,
                ));
                snapshot.append_scaled_texture(
                    &page.texture,
                    gsk::ScalingFilter::Trilinear,
                    &texture_bounds,
                );
                for area in &page.selected {
                    let tinted = graphene::Rect::new(
                        texture_bounds.x() + area.left * full_width,
                        bounds.y + area.top * bounds.height,
                        (area.right - area.left) * full_width,
                        (area.bottom - area.top) * bounds.height,
                    );
                    snapshot.append_color(&SELECTION, &tinted);
                }
                snapshot.pop();
            }
            snapshot.pop();
        }
    }
}

glib::wrapper! {
    /// Paints page textures where the reader's layout puts them, on black.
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
    pub fn set_pages(&self, pages: Vec<PlacedPage>) {
        let imp = self.imp();
        if *imp.pages.borrow() == pages {
            return;
        }
        imp.pages.replace(pages);
        self.queue_draw();
    }

    /// Calls `handler` with the new size whenever the widget is resized.
    pub fn connect_resized(&self, handler: impl Fn(i32, i32) + 'static) {
        self.imp().resized.replace(Some(Box::new(handler)));
    }
}

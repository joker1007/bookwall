//! The overlay that shows every page as a thumbnail to jump to.

use relm4::ComponentSender;
use relm4::gtk::{self, prelude::*};

use super::thumbnails::SharedThumbnails;
use super::window::{ReaderInput, ReaderWindow};

/// Room left above and below the grid for the header bar and the page slider.
const BAR_CLEARANCE: i32 = 56;

#[derive(Debug)]
pub(super) struct ThumbnailGrid {
    root: gtk::Box,
    grid: gtk::GridView,
    /// Given to the grid only while it is shown: a grid binds its cells, and
    /// so asks for their thumbnails, even while hidden.
    model: gtk::NoSelection,
}

impl ThumbnailGrid {
    pub(super) fn new(
        page_count: usize,
        thumbnails: &SharedThumbnails,
        sender: &ComponentSender<ReaderWindow>,
    ) -> Self {
        let labels: Vec<String> = (1..=page_count).map(|page| page.to_string()).collect();
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        let model = gtk::NoSelection::new(Some(gtk::StringList::new(&labels)));

        let factory = gtk::SignalListItemFactory::new();
        factory.connect_setup(|_, item| {
            let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
                return;
            };
            let picture = gtk::Picture::builder()
                .content_fit(gtk::ContentFit::Contain)
                .width_request(150)
                .height_request(210)
                .build();
            let cell = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(4)
                .margin_top(6)
                .margin_bottom(6)
                .margin_start(6)
                .margin_end(6)
                .build();
            cell.append(&picture);
            cell.append(
                &gtk::Label::builder()
                    .css_classes(["caption", "numeric"])
                    .build(),
            );
            item.set_child(Some(&cell));
        });
        factory.connect_bind({
            let (thumbnails, sender) = (thumbnails.clone(), sender.clone());
            move |_, item| {
                let Some((index, picture, label)) = cell_of(item) else {
                    return;
                };
                label.set_label(&(index + 1).to_string());
                let mut thumbnails = thumbnails.borrow_mut();
                thumbnails.bind(index, &picture);
                picture.set_paintable(thumbnails.request(index, &sender).as_ref());
            }
        });
        factory.connect_unbind({
            let thumbnails = thumbnails.clone();
            move |_, item| {
                if let Some((index, ..)) = cell_of(item) {
                    thumbnails.borrow_mut().unbind(index);
                }
            }
        });

        let grid = gtk::GridView::builder()
            .factory(&factory)
            .min_columns(2)
            .max_columns(16)
            .single_click_activate(true)
            .build();
        grid.connect_activate({
            let sender = sender.clone();
            move |_, position| sender.input(ReaderInput::SelectThumbnail(position as usize))
        });

        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .margin_top(BAR_CLEARANCE)
            .margin_bottom(BAR_CLEARANCE)
            .child(&grid)
            .build();
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["background"])
            .visible(false)
            .build();
        root.append(&scroller);
        Self { root, grid, model }
    }

    pub(super) fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Shows or hides the grid; when it appears, `page` is scrolled into view.
    pub(super) fn set_visible(&self, visible: bool, page: usize) {
        if self.root.is_visible() == visible {
            return;
        }
        self.root.set_visible(visible);
        if visible {
            self.grid.set_model(Some(&self.model));
            self.grid
                .scroll_to(page as u32, gtk::ListScrollFlags::FOCUS, None);
        } else {
            self.grid.set_model(None::<&gtk::NoSelection>);
        }
    }
}

/// The page a grid cell shows and the widgets it is made of.
fn cell_of(item: &relm4::gtk::glib::Object) -> Option<(usize, gtk::Picture, gtk::Label)> {
    let item = item.downcast_ref::<gtk::ListItem>()?;
    let cell = item.child()?;
    let picture = cell.first_child()?.downcast::<gtk::Picture>().ok()?;
    let label = cell.last_child()?.downcast::<gtk::Label>().ok()?;
    Some((item.position() as usize, picture, label))
}

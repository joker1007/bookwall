//! The popover listing a book's table of contents.

use relm4::gtk::{self, pango, prelude::*};
use relm4::{ComponentSender, RelmWidgetExt as _};

use super::window::{ReaderInput, ReaderWindow};

/// Indentation of each nesting level, in pixels.
const INDENT: i32 = 16;

/// A line of the table of contents.
#[derive(Debug)]
pub(super) struct TocRow {
    pub(super) title: String,
    pub(super) depth: usize,
    /// Shown at the end of the line: a page number, for instance.
    pub(super) detail: Option<String>,
    /// Whether the entry leads somewhere.
    pub(super) linked: bool,
}

#[derive(Debug)]
pub(super) struct TocPanel {
    button: gtk::MenuButton,
    list: gtk::ListBox,
}

impl TocPanel {
    /// A panel without entries; its button stays hidden until it has some.
    pub(super) fn new(sender: &ComponentSender<ReaderWindow>) -> Self {
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["navigation-sidebar"])
            .build();
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(520)
            .width_request(360)
            .child(&list)
            .build();
        let popover = gtk::Popover::builder()
            .halign(gtk::Align::Start)
            .child(&scroller)
            .build();
        list.connect_row_activated({
            let (sender, popover) = (sender.clone(), popover.downgrade());
            move |_, row| {
                if let Ok(index) = usize::try_from(row.index()) {
                    sender.input(ReaderInput::OpenTocEntry(index));
                }
                if let Some(popover) = popover.upgrade() {
                    popover.popdown();
                }
            }
        });
        let button = gtk::MenuButton::builder()
            .icon_name("view-list-symbolic")
            .popover(&popover)
            .visible(false)
            .build();
        button.set_tooltip("目次");
        Self { button, list }
    }

    pub(super) fn button(&self) -> &gtk::MenuButton {
        &self.button
    }

    pub(super) fn is_empty(&self) -> bool {
        self.list.first_child().is_none()
    }

    /// Replaces the entries. Rows keep the order given, so a row's index is
    /// its entry's position.
    pub(super) fn set_rows(&self, rows: impl IntoIterator<Item = TocRow>) {
        self.list.remove_all();
        for entry in rows {
            let title = gtk::Label::builder()
                .label(&entry.title)
                .xalign(0.0)
                .hexpand(true)
                .ellipsize(pango::EllipsizeMode::End)
                .margin_start(INDENT * i32::try_from(entry.depth).unwrap_or(0))
                .build();
            let line = gtk::Box::builder()
                .orientation(gtk::Orientation::Horizontal)
                .spacing(12)
                .build();
            line.append(&title);
            if let Some(detail) = &entry.detail {
                let detail = gtk::Label::builder()
                    .label(detail)
                    .css_classes(["dim-label", "numeric"])
                    .build();
                line.append(&detail);
            }
            let row = gtk::ListBoxRow::builder()
                .child(&line)
                .activatable(entry.linked)
                .build();
            self.list.append(&row);
        }
        self.button.set_visible(!self.is_empty());
    }
}

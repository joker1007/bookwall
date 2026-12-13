//! The side pane listing a book's table of contents.

use relm4::gtk::{self, pango, prelude::*};
use relm4::{ComponentSender, adw};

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
    button: gtk::Button,
    pane: adw::ToolbarView,
    list: gtk::ListBox,
}

impl TocPanel {
    /// A panel without entries; its button stays hidden until it has some.
    pub(super) fn new(sender: &ComponentSender<ReaderWindow>) -> Self {
        // Keys stay with the window, where the shortcuts are.
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["navigation-sidebar"])
            .can_focus(false)
            .build();
        list.connect_row_activated({
            let sender = sender.clone();
            move |_, row| {
                if let Ok(index) = usize::try_from(row.index()) {
                    sender.input(ReaderInput::OpenTocEntry(index));
                }
            }
        });
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(&list)
            .build();
        let header = adw::HeaderBar::builder()
            .title_widget(&adw::WindowTitle::new("目次", ""))
            .show_start_title_buttons(false)
            .show_end_title_buttons(false)
            .build();
        let pane = adw::ToolbarView::builder().content(&scroller).build();
        pane.add_top_bar(&header);
        let button = gtk::Button::builder()
            .icon_name("view-list-symbolic")
            .tooltip_text("目次")
            .action_name("win.show-toc")
            .visible(false)
            .build();
        Self { button, pane, list }
    }

    pub(super) fn button(&self) -> &gtk::Button {
        &self.button
    }

    /// The pane to show beside the book.
    pub(super) fn pane(&self) -> &adw::ToolbarView {
        &self.pane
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

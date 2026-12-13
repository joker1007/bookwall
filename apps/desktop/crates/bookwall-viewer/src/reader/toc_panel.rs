//! The popover listing a book's table of contents.

use bookwall_core::pdf::TocEntry;
use relm4::gtk::{self, pango, prelude::*};
use relm4::{ComponentSender, RelmWidgetExt as _};

use super::window::{ReaderInput, ReaderWindow};

/// Indentation of each nesting level, in pixels.
const INDENT: i32 = 16;

#[derive(Debug)]
pub(super) struct TocPanel {
    button: gtk::MenuButton,
}

impl TocPanel {
    pub(super) fn new(toc: &[TocEntry], sender: &ComponentSender<ReaderWindow>) -> Self {
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["navigation-sidebar"])
            .build();
        for entry in toc {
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
            if let Some(page) = entry.page {
                let number = gtk::Label::builder()
                    .label((page + 1).to_string())
                    .css_classes(["dim-label", "numeric"])
                    .build();
                line.append(&number);
            }
            let row = gtk::ListBoxRow::builder()
                .child(&line)
                .activatable(entry.page.is_some())
                .build();
            list.append(&row);
        }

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
            .build();
        button.set_tooltip("目次");
        Self { button }
    }

    pub(super) fn button(&self) -> &gtk::MenuButton {
        &self.button
    }
}

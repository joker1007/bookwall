//! The dialog that picks the collection a book is added to.

use relm4::adw::prelude::*;
use relm4::gtk::glib;
use relm4::{ComponentSender, adw, gtk};

use super::catalog::{CollectionPicker, PickerState};
use super::window::{LibraryInput, LibraryWindow};

const LOADING: &str = "loading";
const FAILED: &str = "failed";
const EMPTY: &str = "empty";
const COLLECTIONS: &str = "collections";

#[derive(Debug)]
pub(super) struct CollectionDialog {
    dialog: adw::Dialog,
    stack: gtk::Stack,
    failure: adw::StatusPage,
    collections: gtk::ListBox,
    shown: Option<PickerState>,
}

impl CollectionDialog {
    pub(super) fn present(
        parent: &adw::ApplicationWindow,
        picker: &CollectionPicker,
        sender: &ComponentSender<LibraryWindow>,
    ) -> Self {
        let collections = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["boxed-list"])
            .margin_top(12)
            .margin_bottom(12)
            .margin_start(12)
            .margin_end(12)
            .valign(gtk::Align::Start)
            .build();
        collections.connect_row_activated({
            let sender = sender.clone();
            move |_, row| {
                let index = usize::try_from(row.index()).unwrap_or_default();
                sender.input(LibraryInput::AddToCollection(index));
            }
        });
        let spinner = gtk::Spinner::builder()
            .spinning(true)
            .width_request(32)
            .height_request(32)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .build();
        let failure = adw::StatusPage::builder()
            .icon_name("dialog-error-symbolic")
            .title("コレクションを読み込めませんでした")
            .build();
        let empty = adw::StatusPage::builder()
            .icon_name("folder-symbolic")
            .title("コレクションがありません")
            .description("コレクションはサーバーの Web 画面で作成できます")
            .build();
        let stack = gtk::Stack::new();
        stack.add_named(&spinner, Some(LOADING));
        stack.add_named(&failure, Some(FAILED));
        stack.add_named(&empty, Some(EMPTY));
        let scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&collections)
            .build();
        stack.add_named(&scrolled, Some(COLLECTIONS));

        let title = adw::WindowTitle::new("コレクションに追加", picker.title());
        let header = adw::HeaderBar::builder().title_widget(&title).build();
        let view = adw::ToolbarView::new();
        view.add_top_bar(&header);
        view.set_content(Some(&stack));
        let dialog = adw::Dialog::builder()
            .title("コレクションに追加")
            .content_width(420)
            .content_height(420)
            .child(&view)
            .build();
        dialog.connect_closed({
            let sender = sender.clone();
            let id = picker.dialog;
            move |_| sender.input(LibraryInput::ClosePicker(id))
        });
        dialog.present(Some(parent));

        let mut dialog = Self {
            dialog,
            stack,
            failure,
            collections,
            shown: None,
        };
        dialog.sync(picker);
        dialog
    }

    pub(super) fn sync(&mut self, picker: &CollectionPicker) {
        if self.shown.as_ref() == Some(picker.state()) {
            return;
        }
        let page = match picker.state() {
            PickerState::Loading => LOADING,
            PickerState::Failed(reason) => {
                let reason = glib::markup_escape_text(reason);
                self.failure.set_description(Some(&reason));
                FAILED
            }
            PickerState::Loaded(collections) if collections.is_empty() => EMPTY,
            PickerState::Loaded(collections) => {
                self.collections.remove_all();
                for collection in collections {
                    let row = adw::ActionRow::builder()
                        .title(glib::markup_escape_text(&collection.title))
                        .activatable(true)
                        .build();
                    self.collections.append(&row);
                }
                COLLECTIONS
            }
        };
        self.stack.set_visible_child_name(page);
        self.shown = Some(picker.state().clone());
    }

    pub(super) fn close(&self) {
        self.dialog.close();
    }
}

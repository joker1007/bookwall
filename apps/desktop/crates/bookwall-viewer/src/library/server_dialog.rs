//! The dialog that adds or edits a server.

use std::rc::Rc;

use bookwall_core::server::CertificatePolicy;
use relm4::adw::prelude::*;
use relm4::{ComponentSender, adw, gtk};

use super::servers::{AuthChoice, Connection, ServerForm};
use super::window::{Editor, LibraryInput, LibraryWindow};

pub(super) struct ServerDialog {
    dialog: adw::Dialog,
    error: gtk::Label,
    connection: gtk::Label,
    test: gtk::Button,
}

impl ServerDialog {
    /// Shows the dialog over `parent`, filled in with `form`.
    pub(super) fn present(
        parent: &adw::ApplicationWindow,
        form: &ServerForm,
        editor: &Editor,
        sender: &ComponentSender<LibraryWindow>,
    ) -> Self {
        let editing = editor.editing().is_some();
        let (fields, groups) = Fields::new(form, editing);
        let read_form: Rc<dyn Fn() -> ServerForm> = Rc::new(move || fields.read(editing));
        let (testing, test, connection) = testing_row(&read_form, sender);

        let error = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .visible(false)
            .css_classes(["error"])
            .build();

        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(18)
            .margin_top(12)
            .margin_bottom(18)
            .margin_start(18)
            .margin_end(18)
            .build();
        for group in &groups {
            content.append(group);
        }
        content.append(&testing);
        content.append(&error);

        let cancel = gtk::Button::with_label("キャンセル");
        let save = gtk::Button::builder()
            .label("保存")
            .css_classes(["suggested-action"])
            .build();
        save.connect_clicked({
            let sender = sender.clone();
            move |_| sender.input(LibraryInput::SubmitServer(read_form()))
        });
        let header = adw::HeaderBar::builder()
            .show_start_title_buttons(false)
            .show_end_title_buttons(false)
            .build();
        header.pack_start(&cancel);
        header.pack_end(&save);

        let view = adw::ToolbarView::new();
        view.add_top_bar(&header);
        view.set_content(Some(
            &gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .propagate_natural_height(true)
                .child(&content)
                .build(),
        ));
        let dialog = adw::Dialog::builder()
            .title(if editing {
                "サーバーを編集"
            } else {
                "サーバーを追加"
            })
            .content_width(480)
            .child(&view)
            .default_widget(&save)
            .build();
        cancel.connect_clicked({
            let dialog = dialog.downgrade();
            move |_| {
                if let Some(dialog) = dialog.upgrade() {
                    dialog.close();
                }
            }
        });
        dialog.connect_closed({
            let sender = sender.clone();
            let id = editor.dialog();
            move |_| sender.input(LibraryInput::CloseEditor(id))
        });
        dialog.present(Some(parent));

        let dialog = Self {
            dialog,
            error,
            connection,
            test,
        };
        dialog.sync(editor);
        dialog
    }

    pub(super) fn sync(&self, editor: &Editor) {
        self.error.set_visible(editor.error().is_some());
        self.error.set_label(editor.error().unwrap_or_default());

        let connection = editor.connection();
        self.test.set_sensitive(*connection != Connection::Testing);
        for class in ["success", "error"] {
            self.connection.remove_css_class(class);
        }
        let label = match connection {
            Connection::Untested => String::new(),
            Connection::Testing => "接続しています…".to_owned(),
            Connection::Reachable { title } => {
                self.connection.add_css_class("success");
                format!("接続できました: {title}")
            }
            Connection::Failed(reason) => {
                self.connection.add_css_class("error");
                reason.clone()
            }
        };
        self.connection.set_label(&label);
    }

    pub(super) fn close(&self) {
        self.dialog.close();
    }
}

/// The rows of the dialog that are read back into a [`ServerForm`].
struct Fields {
    name: adw::EntryRow,
    url: adw::EntryRow,
    auth: adw::ComboRow,
    username: adw::EntryRow,
    secret: adw::PasswordEntryRow,
    accept_invalid: adw::SwitchRow,
    auto_connect: adw::SwitchRow,
}

impl Fields {
    /// The rows filled in with `form`, and the groups that hold them, in order.
    fn new(form: &ServerForm, editing: bool) -> (Self, [adw::PreferencesGroup; 4]) {
        let name = adw::EntryRow::builder()
            .title("名前")
            .text(&form.name)
            .build();
        let url = adw::EntryRow::builder()
            .title("OPDS の URL")
            .text(&form.url)
            .input_purpose(gtk::InputPurpose::Url)
            .build();
        let server = adw::PreferencesGroup::new();
        server.add(&name);
        server.add(&url);

        let labels: Vec<&str> = AuthChoice::ALL
            .iter()
            .map(|choice| choice.label())
            .collect();
        let selected = AuthChoice::ALL
            .iter()
            .position(|choice| *choice == form.auth);
        let auth = adw::ComboRow::builder()
            .title("方式")
            .model(&gtk::StringList::new(&labels))
            .selected(selected.unwrap_or(0) as u32)
            .build();
        let username = adw::EntryRow::builder()
            .title("ユーザー名")
            .text(&form.username)
            .build();
        let secret = adw::PasswordEntryRow::new();
        let authentication = adw::PreferencesGroup::builder().title("認証").build();
        authentication.add(&auth);
        authentication.add(&username);
        authentication.add(&secret);
        if editing {
            authentication.set_description(Some(
                "パスワードやトークンは、空欄のままにすると保存済みのものを使います",
            ));
        }

        let show_auth_rows = {
            let (username, secret) = (username.clone(), secret.clone());
            move |row: &adw::ComboRow| {
                let choice = AuthChoice::ALL[row.selected() as usize];
                username.set_visible(choice == AuthChoice::Basic);
                secret.set_visible(choice != AuthChoice::None);
                secret.set_title(if choice == AuthChoice::Bearer {
                    "トークン"
                } else {
                    "パスワード"
                });
            }
        };
        show_auth_rows(&auth);
        auth.connect_selected_notify(show_auth_rows);

        let accept_invalid = adw::SwitchRow::builder()
            .title("自己署名証明書を許可")
            .subtitle("このサーバーへの接続に限り、証明書を検証しません")
            .active(form.certificates == CertificatePolicy::AcceptInvalid)
            .build();
        let security = adw::PreferencesGroup::new();
        security.add(&accept_invalid);

        let auto_connect = adw::SwitchRow::builder()
            .title("起動時に自動で接続")
            .subtitle("次回から、起動するとこのサーバーのカタログを開きます")
            .active(form.auto_connect)
            .build();
        let startup = adw::PreferencesGroup::new();
        startup.add(&auto_connect);

        let fields = Self {
            name,
            url,
            auth,
            username,
            secret,
            accept_invalid,
            auto_connect,
        };
        (fields, [server, authentication, security, startup])
    }

    /// What is typed in. An empty secret of a server being edited is left as it is kept.
    fn read(&self, editing: bool) -> ServerForm {
        let typed = self.secret.text().to_string();
        ServerForm {
            name: self.name.text().to_string(),
            url: self.url.text().to_string(),
            auth: AuthChoice::ALL[self.auth.selected() as usize],
            username: self.username.text().to_string(),
            secret: (!editing || !typed.is_empty()).then_some(typed),
            certificates: if self.accept_invalid.is_active() {
                CertificatePolicy::AcceptInvalid
            } else {
                CertificatePolicy::Verify
            },
            auto_connect: self.auto_connect.is_active(),
        }
    }
}

/// The button that tests the connection, the label that tells how it went, and their row.
fn testing_row(
    read_form: &Rc<dyn Fn() -> ServerForm>,
    sender: &ComponentSender<LibraryWindow>,
) -> (gtk::Box, gtk::Button, gtk::Label) {
    let test = gtk::Button::builder()
        .label("接続テスト")
        .halign(gtk::Align::Start)
        .build();
    test.connect_clicked({
        let (read_form, sender) = (Rc::clone(read_form), sender.clone());
        move |_| sender.input(LibraryInput::TestConnection(read_form()))
    });
    let connection = gtk::Label::builder()
        .xalign(0.0)
        .wrap(true)
        .hexpand(true)
        .build();
    let testing = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    testing.append(&test);
    testing.append(&connection);
    (testing, test, connection)
}

use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use bookwall_core::server::{SecretStore, Server, ServerId};
use bookwall_core::store::Store;
use relm4::adw::prelude::*;
use relm4::gtk::gio;
use relm4::{Component, ComponentParts, ComponentSender, adw, gtk};

use crate::app::Presentation;

use super::server_dialog::ServerDialog;
use super::servers::{Connection, ServerForm, describe_invalid, describe_remote, probe};

pub struct LibraryInit {
    pub store: Rc<Store>,
    pub secrets: Arc<dyn SecretStore>,
    pub presentation: Presentation,
}

impl fmt::Debug for LibraryInit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LibraryInit")
            .field("presentation", &self.presentation)
            .finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub enum LibraryInput {
    AddServer,
    EditServer(ServerId),
    /// Leave the editor without saving.
    CloseEditor,
    /// Save what the editor holds.
    SubmitServer(ServerForm),
    /// See whether the server the editor holds can be reached.
    TestConnection(ServerForm),
    /// Forget a server and its secret. The books stay on the server.
    DeleteServer(ServerId),
}

#[derive(Debug)]
pub enum LibraryCommand {
    Probed {
        probe: u64,
        outcome: Result<String, String>,
    },
    /// The keyring was updated, or could not be.
    SecretStored(Result<(), String>),
}

/// The server being added or edited.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Editor {
    editing: Option<ServerId>,
    error: Option<String>,
    connection: Connection,
    /// The connection test whose result is awaited.
    probe: u64,
}

impl Editor {
    /// The server being edited, or `None` when one is being added.
    #[must_use]
    pub fn editing(&self) -> Option<ServerId> {
        self.editing
    }

    /// Why the form could not be saved.
    #[must_use]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    #[must_use]
    pub fn connection(&self) -> &Connection {
        &self.connection
    }
}

pub struct LibraryWindow {
    store: Rc<Store>,
    secrets: Arc<dyn SecretStore>,
    presentation: Presentation,
    servers: Vec<Server>,
    editor: Option<Editor>,
    probes: u64,
    /// Messages to show briefly, oldest first.
    notices: Vec<String>,
}

impl fmt::Debug for LibraryWindow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LibraryWindow")
            .field("servers", &self.servers)
            .field("editor", &self.editor)
            .finish_non_exhaustive()
    }
}

impl LibraryWindow {
    #[must_use]
    pub fn servers(&self) -> &[Server] {
        &self.servers
    }

    #[must_use]
    pub fn editor(&self) -> Option<&Editor> {
        self.editor.as_ref()
    }

    /// The messages shown to the user so far, oldest first.
    #[must_use]
    pub fn notices(&self) -> &[String] {
        &self.notices
    }

    fn reload_servers(&mut self) {
        match self.store.servers() {
            Ok(servers) => self.servers = servers,
            Err(error) => {
                tracing::warn!(%error, "cannot list the servers");
                self.notices
                    .push("サーバーの一覧を読み込めませんでした".to_owned());
            }
        }
    }

    fn open_editor(&mut self, editing: Option<ServerId>) {
        self.editor = Some(Editor {
            editing,
            error: None,
            connection: Connection::Untested,
            probe: 0,
        });
    }

    fn submit(&mut self, form: ServerForm, sender: &ComponentSender<Self>) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        let profile = match form.profile() {
            Ok(profile) => profile,
            Err(error) => {
                editor.error = Some(describe_invalid(&error).to_owned());
                return;
            }
        };
        let saved = match editor.editing {
            Some(server) => self.store.update_server(server, &profile).map(|()| server),
            None => self.store.add_server(&profile),
        };
        let server = match saved {
            Ok(server) => server,
            Err(error) => {
                tracing::warn!(%error, "cannot save a server");
                editor.error = Some("サーバーを保存できませんでした".to_owned());
                return;
            }
        };
        self.editor = None;
        self.reload_servers();

        let secrets = Arc::clone(&self.secrets);
        let needs_secret = profile.auth().needs_secret();
        sender.spawn_oneshot_command(move || {
            let stored = if !needs_secret {
                secrets.delete_secret(server)
            } else if let Some(secret) = &form.secret {
                secrets.set_secret(server, secret)
            } else {
                Ok(())
            };
            LibraryCommand::SecretStored(stored.map_err(|error| {
                tracing::warn!(
                    error = &error as &dyn std::error::Error,
                    "cannot store a secret"
                );
                "パスワードをキーリングに保存できませんでした。今回の起動中のみ有効です".to_owned()
            }))
        });
    }

    fn test_connection(&mut self, form: ServerForm, sender: &ComponentSender<Self>) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        let profile = match form.profile() {
            Ok(profile) => profile,
            Err(error) => {
                editor.connection = Connection::Failed(describe_invalid(&error).to_owned());
                return;
            }
        };
        self.probes += 1;
        let probe_id = self.probes;
        editor.probe = probe_id;
        editor.connection = Connection::Testing;

        let secrets = Arc::clone(&self.secrets);
        let editing = editor.editing;
        sender.spawn_oneshot_command(move || {
            let stored = || {
                let secret = editing.map(|server| secrets.secret(server));
                secret.and_then(|secret| secret.ok().flatten())
            };
            let secret = form.secret.or_else(stored);
            let outcome = probe(&profile, secret.as_deref());
            LibraryCommand::Probed {
                probe: probe_id,
                outcome: outcome.map_err(|error| describe_remote(&error)),
            }
        });
    }

    fn delete(&mut self, server: ServerId, sender: &ComponentSender<Self>) {
        if let Err(error) = self.store.delete_server(server) {
            tracing::warn!(%error, "cannot delete a server");
            self.notices
                .push("サーバーを削除できませんでした".to_owned());
            return;
        }
        self.reload_servers();
        let secrets = Arc::clone(&self.secrets);
        sender.spawn_oneshot_command(move || {
            if let Err(error) = secrets.delete_secret(server) {
                tracing::warn!(
                    error = &error as &dyn std::error::Error,
                    "cannot delete a secret"
                );
            }
            LibraryCommand::SecretStored(Ok(()))
        });
    }
}

pub struct LibraryWidgets {
    window: adw::ApplicationWindow,
    toasts: adw::ToastOverlay,
    stack: gtk::Stack,
    servers: gtk::ListBox,
    /// The servers the list shows, to rebuild it only when they change.
    listed: Vec<Server>,
    dialog: Option<ServerDialog>,
    /// How many of the model's notices have been shown.
    shown_notices: usize,
}

impl fmt::Debug for LibraryWidgets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LibraryWidgets").finish_non_exhaustive()
    }
}

const EMPTY_PAGE: &str = "empty";
const SERVERS_PAGE: &str = "servers";

impl Component for LibraryWindow {
    type CommandOutput = LibraryCommand;
    type Init = LibraryInit;
    type Input = LibraryInput;
    type Output = ();
    type Root = adw::ApplicationWindow;
    type Widgets = LibraryWidgets;

    fn init_root() -> Self::Root {
        adw::ApplicationWindow::builder()
            .title("Bookwall")
            .default_width(1100)
            .default_height(720)
            .build()
    }

    fn init(
        init: Self::Init,
        window: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let mut model = Self {
            store: init.store,
            secrets: init.secrets,
            presentation: init.presentation,
            servers: Vec::new(),
            editor: None,
            probes: 0,
            notices: Vec::new(),
        };
        model.reload_servers();

        let open_file = gtk::Button::builder()
            .label("ファイルを開く")
            .action_name("app.open-file")
            .css_classes(["pill"])
            .build();
        let open_folder = gtk::Button::builder()
            .label("フォルダを開く")
            .action_name("app.open-folder")
            .css_classes(["pill"])
            .build();
        let buttons = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .halign(gtk::Align::Center)
            .build();
        let add_server = gtk::Button::builder()
            .label("サーバーを追加")
            .action_name("win.add-server")
            .css_classes(["pill", "suggested-action"])
            .build();
        buttons.append(&add_server);
        buttons.append(&open_file);
        buttons.append(&open_folder);
        let empty = adw::StatusPage::builder()
            .icon_name("library-symbolic")
            .title("Bookwall")
            .description(
                "OPDS サーバーを追加するか、ローカルのファイルやフォルダを開いて読み始められます",
            )
            .child(&buttons)
            .build();

        let servers = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["boxed-list"])
            .build();
        let heading = gtk::Label::builder()
            .label("サーバー")
            .xalign(0.0)
            .css_classes(["title-4"])
            .build();
        let listing = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .margin_top(24)
            .margin_bottom(24)
            .margin_start(12)
            .margin_end(12)
            .build();
        listing.append(&heading);
        listing.append(&servers);
        let scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(
                &adw::Clamp::builder()
                    .maximum_size(720)
                    .child(&listing)
                    .build(),
            )
            .build();

        let stack = gtk::Stack::new();
        stack.add_named(&empty, Some(EMPTY_PAGE));
        stack.add_named(&scrolled, Some(SERVERS_PAGE));

        let add_action = gio::ActionEntry::builder("add-server")
            .activate({
                let sender = sender.clone();
                move |_: &adw::ApplicationWindow, _, _| sender.input(LibraryInput::AddServer)
            })
            .build();
        window.add_action_entries([add_action]);

        let header = adw::HeaderBar::new();
        let add = gtk::Button::builder()
            .icon_name("list-add-symbolic")
            .tooltip_text("サーバーを追加")
            .action_name("win.add-server")
            .build();
        header.pack_start(&add);
        let open = gtk::Button::builder()
            .icon_name("document-open-symbolic")
            .tooltip_text("ファイルを開く")
            .action_name("app.open-file")
            .build();
        let open_dir = gtk::Button::builder()
            .icon_name("folder-open-symbolic")
            .tooltip_text("フォルダを開く")
            .action_name("app.open-folder")
            .build();
        header.pack_end(&open_dir);
        header.pack_end(&open);

        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&stack));
        let view = adw::ToolbarView::new();
        view.add_top_bar(&header);
        view.set_content(Some(&toasts));
        window.set_content(Some(&view));

        let mut widgets = LibraryWidgets {
            window,
            toasts,
            stack,
            servers,
            listed: Vec::new(),
            dialog: None,
            shown_notices: 0,
        };
        model.sync(&mut widgets, &sender);
        ComponentParts { model, widgets }
    }

    fn update_with_view(
        &mut self,
        widgets: &mut Self::Widgets,
        input: Self::Input,
        sender: ComponentSender<Self>,
        _root: &Self::Root,
    ) {
        match input {
            LibraryInput::AddServer => self.open_editor(None),
            LibraryInput::EditServer(server) => {
                if self.servers.iter().any(|known| known.id == server) {
                    self.open_editor(Some(server));
                }
            }
            LibraryInput::CloseEditor => self.editor = None,
            LibraryInput::SubmitServer(form) => self.submit(form, &sender),
            LibraryInput::TestConnection(form) => self.test_connection(form, &sender),
            LibraryInput::DeleteServer(server) => self.delete(server, &sender),
        }
        self.sync(widgets, &sender);
    }

    fn update_cmd_with_view(
        &mut self,
        widgets: &mut Self::Widgets,
        command: Self::CommandOutput,
        sender: ComponentSender<Self>,
        _root: &Self::Root,
    ) {
        match command {
            LibraryCommand::Probed { probe, outcome } => {
                if let Some(editor) = &mut self.editor
                    && editor.probe == probe
                {
                    editor.connection = match outcome {
                        Ok(title) => Connection::Reachable { title },
                        Err(reason) => Connection::Failed(reason),
                    };
                }
            }
            LibraryCommand::SecretStored(Ok(())) => {}
            LibraryCommand::SecretStored(Err(notice)) => self.notices.push(notice),
        }
        self.sync(widgets, &sender);
    }
}

impl LibraryWindow {
    /// Brings the widgets in line with the model.
    fn sync(&self, widgets: &mut LibraryWidgets, sender: &ComponentSender<Self>) {
        if widgets.listed != self.servers {
            widgets.servers.remove_all();
            for server in &self.servers {
                widgets
                    .servers
                    .append(&server_row(server, &widgets.window, sender));
            }
            widgets.listed.clone_from(&self.servers);
        }
        let page = if self.servers.is_empty() {
            EMPTY_PAGE
        } else {
            SERVERS_PAGE
        };
        widgets.stack.set_visible_child_name(page);

        for notice in &self.notices[widgets.shown_notices..] {
            widgets.toasts.add_toast(adw::Toast::new(notice));
        }
        widgets.shown_notices = self.notices.len();

        match (&self.editor, &widgets.dialog) {
            (Some(editor), Some(dialog)) => dialog.sync(editor),
            (Some(editor), None) if self.presentation == Presentation::Visible => {
                let editing = editor.editing.and_then(|id| {
                    let server = self.servers.iter().find(|server| server.id == id);
                    server.map(ServerForm::of)
                });
                widgets.dialog = Some(ServerDialog::present(
                    &widgets.window,
                    &editing.unwrap_or_default(),
                    editor,
                    sender,
                ));
            }
            (None, Some(_)) => {
                if let Some(dialog) = widgets.dialog.take() {
                    dialog.close();
                }
            }
            _ => {}
        }
    }
}

fn server_row(
    server: &Server,
    window: &adw::ApplicationWindow,
    sender: &ComponentSender<LibraryWindow>,
) -> adw::ActionRow {
    let id = server.id;
    let row = adw::ActionRow::builder()
        .title(glib_escape(server.profile.name()))
        .subtitle(glib_escape(server.profile.base_url().as_str()))
        .build();
    let edit = gtk::Button::builder()
        .icon_name("document-edit-symbolic")
        .tooltip_text("編集")
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    edit.connect_clicked({
        let sender = sender.clone();
        move |_| sender.input(LibraryInput::EditServer(id))
    });
    let delete = gtk::Button::builder()
        .icon_name("user-trash-symbolic")
        .tooltip_text("削除")
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    delete.connect_clicked({
        let (sender, window) = (sender.clone(), window.clone());
        let name = server.profile.name().to_owned();
        move |_| confirm_delete(&window, id, &name, &sender)
    });
    row.add_suffix(&edit);
    row.add_suffix(&delete);
    row
}

fn confirm_delete(
    window: &adw::ApplicationWindow,
    server: ServerId,
    name: &str,
    sender: &ComponentSender<LibraryWindow>,
) {
    const DELETE: &str = "delete";
    let dialog = adw::AlertDialog::builder()
        .heading("サーバーを削除しますか？")
        .body(format!(
            "「{name}」の登録と保存したパスワードを削除します。サーバー上の書籍は削除されません。"
        ))
        .close_response("cancel")
        .default_response("cancel")
        .build();
    dialog.add_responses(&[("cancel", "キャンセル"), (DELETE, "削除")]);
    dialog.set_response_appearance(DELETE, adw::ResponseAppearance::Destructive);
    dialog.connect_response(Some(DELETE), {
        let sender = sender.clone();
        move |_, _| sender.input(LibraryInput::DeleteServer(server))
    });
    dialog.present(Some(window));
}

/// Row titles are Pango markup.
fn glib_escape(text: &str) -> String {
    gtk::glib::markup_escape_text(text).to_string()
}

use std::cell::RefCell;
use std::collections::HashSet;
use std::fmt;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use bookwall_core::book::OpenBook;
use bookwall_core::catalog::{BookFileError, Catalog, FeedProgress, SortOrder, progress_url};
use bookwall_core::disk_cache::DiskCache;
use bookwall_core::epub::EpubPosition;
use bookwall_core::opds::{Book, Entry, Feed, FeedLinks};
use bookwall_core::page::PageImage;
use bookwall_core::server::{SecretStore, Server, ServerId};
use bookwall_core::store::Store;
use bookwall_core::sync::{ProgressSync, SyncActivity};
use relm4::adw::prelude::*;
use relm4::gtk::gio;
use relm4::{Component, ComponentParts, ComponentSender, adw, gtk};

use crate::reader::texture::texture_from;
use crate::reader::{RemoteBook, RemoteOpen};

use super::catalog::{
    Browsing, Collection, CollectionPicker, Covers, Detail, FeedPage, FeedState, LIBRARIES_ID,
    Layout, PickerState, Section, SectionKind, describe_cache_usage, fetch_collections,
    fetch_cover, fetch_feed, library_sections, root_sections,
};
use super::collection_dialog::CollectionDialog;
use super::feed_view::{FeedView, cache_usage_label};
use super::server_dialog::ServerDialog;
use super::servers::{Connection, ServerForm, describe_invalid, describe_remote, probe};

pub struct LibraryInit {
    pub store: Rc<Store>,
    pub secrets: Arc<dyn SecretStore>,
    /// Where pages, covers and books fetched from servers are kept.
    pub cache: Arc<DiskCache>,
    /// The progress readers are sending to servers.
    pub sync_activity: Arc<SyncActivity>,
}

impl fmt::Debug for LibraryInit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LibraryInit").finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub enum LibraryInput {
    AddServer,
    EditServer(ServerId),
    /// The editor dialog with this id was closed, without saving.
    CloseEditor(u64),
    /// Save what the editor holds.
    SubmitServer(ServerForm),
    /// See whether the server the editor holds can be reached.
    TestConnection(ServerForm),
    /// Forget a server and its secret. The books stay on the server.
    DeleteServer(ServerId),
    /// Browse the catalog of a server, from its root feed.
    OpenServer(ServerId),
    /// Open an entry of the feed on top, by its position in the feed: a link
    /// leads to another feed, a book opens in a reader.
    OpenEntry(usize),
    /// Show the feed on top filtered or sorted by one of its facets.
    OpenFacet(usize),
    ReloadFeed,
    /// Go back from the feed on top.
    CloseFeed,
    /// The view went back from the feed with this id.
    FeedClosed(u64),
    SetSort(SortOrder),
    /// Narrow the entries the feed with this id shows down to those holding
    /// every word of a query.
    SetFilter {
        page: u64,
        query: String,
    },
    /// Show the field to narrow the feed on top down with.
    Search,
    SetLayout(Layout),
    ToggleLayout,
    /// A cell that shows the cover at this URL came into view.
    NeedCover(String),
    /// A cell that showed the cover at this URL went out of view.
    CoverUnneeded(String),
    /// Open the book that follows this one in the feed it was opened from,
    /// in place of its reader window.
    OpenAfter(RemoteBook),
    /// The entries of the feed with this id selected now, by their positions in the feed.
    Select {
        page: u64,
        entries: Vec<usize>,
    },
    /// Mark books as favorites.
    AddFavorites(Books),
    /// Choose the collection books are added to.
    PickCollection(Books),
    /// Open a page with the details of an entry of the feed on top, by its
    /// position in the feed, or of the first one selected.
    ShowDetails(Option<usize>),
    /// Open the feed of an author of the book whose details are shown, by
    /// the author's position among them.
    OpenAuthor(usize),
    /// Open the feed of the series of the book whose details are shown.
    OpenSeries,
    /// Read the book whose details are shown.
    ReadShown,
    /// Show the details of the book selected beside the feeds, or hide them.
    ToggleDetailsPane,
    /// Add the books being picked for to a collection, by its position in the list.
    AddToCollection(usize),
    /// The collection dialog with this id was closed.
    ClosePicker(u64),
    /// See again how much the disk cache holds.
    MeasureCache,
    /// Show the sidebar, or hide it.
    ToggleSidebar,
    /// Open a section of the sidebar, by its position in it.
    OpenSection(usize),
    /// A book of a server was read: fetch again the progress the open feeds show.
    RefreshProgress,
}

/// The books an action is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Books {
    /// Those selected in the feed on top.
    Selected,
    /// The one whose details are shown on top.
    Shown,
}

/// What the library asks the application to do.
#[derive(Debug)]
pub enum LibraryOutput {
    OpenBook(Box<RemoteOpen>),
    /// No book follows this one where the library is looking.
    NoNextBook(RemoteBook),
}

/// What the feed of a book's series lists after the book.
#[derive(Debug)]
pub enum VolumeAfter {
    /// The feed does not list the book.
    Unlisted,
    Last,
    Next(Box<Book>),
}

#[derive(Debug)]
pub enum LibraryCommand {
    Probed {
        probe: u64,
        outcome: Result<String, String>,
    },
    /// The keyring was updated, or could not be.
    SecretStored(Result<(), String>),
    /// A server was saved and the keyring updated for it, or not.
    ServerSaved {
        server: ServerId,
        /// Whether its catalog was being browsed, to open it again.
        reopen: bool,
        stored: Result<(), String>,
    },
    FeedLoaded {
        page: u64,
        /// Where it was fetched from: the page may have moved on since.
        url: url::Url,
        /// The connection the feed was fetched over.
        catalog: Option<Arc<Catalog>>,
        feed: Result<Feed, String>,
    },
    CoverLoaded {
        url: String,
        image: Option<PageImage>,
    },
    /// A book's file was downloaded, or could not be.
    BookFile {
        opening: Opening,
        /// The file, and where the server knows the book was left.
        outcome: Result<(PathBuf, Option<EpubPosition>), String>,
    },
    /// Something the user asked of the server was done, or failed.
    Acted(String),
    SeriesNext {
        after: RemoteBook,
        series: url::Url,
        next: Result<VolumeAfter, String>,
    },
    Collections(Result<Vec<Collection>, String>),
    ProgressLoaded {
        page: u64,
        /// The round of fetches it belongs to.
        round: u64,
        progress: Option<FeedProgress>,
    },
    /// The feed that lists the libraries of the server being browsed.
    LibrariesLoaded {
        server: ServerId,
        url: url::Url,
        feed: Result<Feed, String>,
    },
}

/// A book on its way to a reader window.
#[derive(Debug)]
pub struct Opening {
    book: RemoteBook,
    sync: Option<ProgressSync>,
    replaces: Option<RemoteBook>,
}

/// The server being added or edited.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Editor {
    /// Tells this editor's dialog from those closed before.
    dialog: u64,
    editing: Option<ServerId>,
    error: Option<String>,
    connection: Connection,
    /// The connection test whose result is awaited.
    probe: u64,
}

impl Editor {
    /// Which dialog shows this editor: a close from an earlier one is ignored.
    #[must_use]
    pub fn dialog(&self) -> u64 {
        self.dialog
    }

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
    servers: Vec<Server>,
    editor: Option<Editor>,
    probes: u64,
    /// Messages to show briefly, oldest first.
    notices: Vec<String>,
    cache: Arc<DiskCache>,
    sync_activity: Arc<SyncActivity>,
    /// Counts the times the progress of the open feeds was asked for; only
    /// the latest answers are shown.
    progress_round: u64,
    browsing: Option<Browsing>,
    layout: Layout,
    covers: Rc<RefCell<Covers>>,
    /// The ids of the books being browsed whose files are kept in the cache.
    cached: Rc<RefCell<HashSet<String>>>,
    /// The id of the feed page opened last.
    last_page: u64,
    picker: Option<CollectionPicker>,
    /// The server whose catalog opens when the library starts.
    auto_connect: Option<ServerId>,
    /// The bytes the disk cache held when last measured.
    cache_used: u64,
    /// Counts the dialogs opened, to know which one a close is from.
    dialogs: u64,
    /// Whether the sidebar is shown while a catalog is browsed.
    sidebar: bool,
    /// The libraries of the server being browsed, for the sidebar.
    libraries: Vec<Section>,
    /// Whether the details of the book selected are shown beside the feeds.
    details_pane: bool,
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

    /// The catalog being browsed, if one is open.
    #[must_use]
    pub fn browsing(&self) -> Option<&Browsing> {
        self.browsing.as_ref()
    }

    /// The choice of a collection in progress, if there is one.
    #[must_use]
    pub fn picker(&self) -> Option<&CollectionPicker> {
        self.picker.as_ref()
    }

    #[must_use]
    pub fn layout(&self) -> Layout {
        self.layout
    }

    /// The server whose catalog opens when the library starts.
    #[must_use]
    pub fn auto_connect(&self) -> Option<ServerId> {
        self.auto_connect
    }

    /// Whether the sidebar is shown while a catalog is browsed.
    #[must_use]
    pub fn sidebar(&self) -> bool {
        self.sidebar
    }

    /// Whether the details of the book selected are shown beside the feeds.
    #[must_use]
    pub fn details_pane(&self) -> bool {
        self.details_pane
    }

    /// The sections the sidebar leads to: the root feed and the feeds it
    /// leads to, then the server's libraries.
    #[must_use]
    pub fn sections(&self) -> Vec<Section> {
        let Some(root) = self.browsing.as_ref().and_then(|b| b.pages.first()) else {
            return Vec::new();
        };
        let Some(feed) = root.feed() else {
            return Vec::new();
        };
        let mut sections = root_sections(feed, &root.url);
        sections.extend(self.libraries.iter().cloned());
        sections
    }

    /// The position in the sidebar of the section being browsed.
    #[must_use]
    pub fn current_section(&self) -> Option<usize> {
        let pages = self.browsing.as_ref()?.pages();
        let sections = self.sections();
        match pages {
            [_] => sections.iter().position(|s| s.kind == SectionKind::Top),
            [_, section, ..] => sections
                .iter()
                .position(|s| s.kind != SectionKind::Top && s.url == section.url),
            [] => None,
        }
    }

    /// Whether the file of the book with `id`, among those browsed, is kept in the cache.
    #[must_use]
    pub fn is_book_cached(&self, id: &str) -> bool {
        self.cached.borrow().contains(id)
    }

    /// How the disk cache's use is shown in the header bars.
    #[must_use]
    pub fn cache_usage(&self) -> String {
        describe_cache_usage(self.cache_used, self.cache.capacity())
    }

    /// Whether the cover at `url` has been fetched and decoded.
    #[must_use]
    pub fn has_cover(&self, url: &str) -> bool {
        self.covers.borrow().is_loaded(url)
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
        self.dialogs += 1;
        self.editor = Some(Editor {
            dialog: self.dialogs,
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
        // The catalog is connected with what the server was before.
        let reopen = self
            .browsing
            .as_ref()
            .is_some_and(|browsing| browsing.server.id == server);
        if reopen {
            self.browsing = None;
            self.libraries.clear();
        }
        let auto_connect = if form.auto_connect {
            Some(server)
        } else {
            self.auto_connect.filter(|chosen| *chosen != server)
        };
        self.set_auto_connect(auto_connect);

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
            let stored = stored.map_err(|error| {
                tracing::warn!(
                    error = &error as &dyn std::error::Error,
                    "cannot store a secret"
                );
                "パスワードをキーリングに保存できませんでした。今回の起動中のみ有効です".to_owned()
            });
            LibraryCommand::ServerSaved {
                server,
                reopen,
                stored,
            }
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

    fn set_auto_connect(&mut self, server: Option<ServerId>) {
        if server == self.auto_connect {
            return;
        }
        match self.store.set_auto_connect(server) {
            Ok(()) => self.auto_connect = server,
            Err(error) => {
                tracing::warn!(%error, "cannot save the server to connect to");
                self.notices
                    .push("自動接続の設定を保存できませんでした".to_owned());
            }
        }
    }

    fn delete(&mut self, server: ServerId, sender: &ComponentSender<Self>) {
        if let Err(error) = self.store.delete_server(server) {
            tracing::warn!(%error, "cannot delete a server");
            self.notices
                .push("サーバーを削除できませんでした".to_owned());
            return;
        }
        self.reload_servers();
        if self.auto_connect == Some(server) {
            self.auto_connect = None;
        }
        if self
            .browsing
            .as_ref()
            .is_some_and(|browsing| browsing.server.id == server)
        {
            self.browsing = None;
        }
        let secrets = Arc::clone(&self.secrets);
        let cache = Arc::clone(&self.cache);
        sender.spawn_oneshot_command(move || {
            cache.remove_server(server);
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
    picker: Option<CollectionDialog>,
    navigation: adw::NavigationView,
    /// The views of the feeds being browsed, the root first.
    feed_views: Vec<FeedView>,
    /// How many of the model's notices have been shown.
    shown_notices: usize,
    cache_usage: gtk::Label,
    split: adw::OverlaySplitView,
    sections: gtk::ListBox,
    sidebar_title: adw::WindowTitle,
    /// The sections the sidebar lists, to rebuild it only when they change.
    listed_sections: Vec<Section>,
}

impl fmt::Debug for LibraryWidgets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LibraryWidgets").finish_non_exhaustive()
    }
}

const LAYOUT_PREFERENCE: &str = "catalog.layout";
const SIDEBAR_PREFERENCE: &str = "catalog.sidebar";
const DETAILS_PANE_PREFERENCE: &str = "catalog.details-pane";
/// The name of the sidebar's row that the libraries' heading goes above.
const FIRST_LIBRARY: &str = "first-library";
/// How often the header bars catch up with what the disk cache holds.
const CACHE_MEASURE_SECONDS: u32 = 2;
/// How long the progress a closed reader sends is waited for before the
/// library asks for it.
const PROGRESS_SETTLE: Duration = Duration::from_secs(5);
const EMPTY_PAGE: &str = "empty";
const SERVERS_PAGE: &str = "servers";

impl Component for LibraryWindow {
    type CommandOutput = LibraryCommand;
    type Init = LibraryInit;
    type Input = LibraryInput;
    type Output = LibraryOutput;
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
        let (layout, auto_connect, sidebar, details_pane) = kept_preferences(&init.store);
        let mut model = Self {
            store: init.store,
            secrets: init.secrets,
            servers: Vec::new(),
            editor: None,
            probes: 0,
            notices: Vec::new(),
            cache: init.cache,
            sync_activity: init.sync_activity,
            progress_round: 0,
            browsing: None,
            layout,
            covers: Rc::default(),
            cached: Rc::default(),
            last_page: 0,
            picker: None,
            auto_connect,
            cache_used: 0,
            dialogs: 0,
            sidebar,
            libraries: Vec::new(),
            details_pane,
        };
        model.cache_used = model.cache.size();
        model.reload_servers();
        if let Some(server) = auto_connect {
            model.open_server(server, &sender);
        }

        let empty = empty_page();

        let (servers, scrolled) = server_listing();

        let stack = gtk::Stack::new();
        stack.add_named(&empty, Some(EMPTY_PAGE));
        stack.add_named(&scrolled, Some(SERVERS_PAGE));

        install_actions(&window, sidebar, details_pane, &sender);

        let (header, cache_usage) = servers_header();

        let toasts = adw::ToastOverlay::new();
        let view = adw::ToolbarView::new();
        view.add_top_bar(&header);
        view.set_content(Some(&stack));
        let navigation = page_navigation(&view, &sender);
        let (sections, sidebar_title, sidebar_view) = section_sidebar(&sender);
        let split = adw::OverlaySplitView::builder()
            .sidebar(&adw::NavigationPage::new(&sidebar_view, "サイドバー"))
            .content(&navigation)
            .show_sidebar(false)
            .build();
        toasts.set_child(Some(&split));
        window.set_content(Some(&toasts));

        let mut widgets = LibraryWidgets {
            window,
            toasts,
            stack,
            servers,
            listed: Vec::new(),
            dialog: None,
            picker: None,
            navigation,
            feed_views: Vec::new(),
            shown_notices: 0,
            cache_usage,
            split,
            sections,
            sidebar_title,
            listed_sections: Vec::new(),
        };
        gtk::glib::timeout_add_seconds_local(CACHE_MEASURE_SECONDS, {
            let input = sender.input_sender().clone();
            move || match input.send(LibraryInput::MeasureCache) {
                Ok(()) => gtk::glib::ControlFlow::Continue,
                Err(_) => gtk::glib::ControlFlow::Break,
            }
        });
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
        // Measuring goes over every book browsed, too much for each cell scrolled into view.
        let measure = matches!(input, LibraryInput::MeasureCache);
        match input {
            LibraryInput::AddServer => self.open_editor(None),
            LibraryInput::EditServer(server) => {
                if self.servers.iter().any(|known| known.id == server) {
                    self.open_editor(Some(server));
                }
            }
            LibraryInput::CloseEditor(dialog) => {
                if self
                    .editor
                    .as_ref()
                    .is_some_and(|editor| editor.dialog == dialog)
                {
                    self.editor = None;
                }
            }
            LibraryInput::SubmitServer(form) => self.submit(form, &sender),
            LibraryInput::TestConnection(form) => self.test_connection(form, &sender),
            LibraryInput::DeleteServer(server) => self.delete(server, &sender),
            LibraryInput::OpenServer(server) => self.open_server(server, &sender),
            LibraryInput::OpenEntry(entry) => self.open_entry(entry, &sender),
            LibraryInput::OpenFacet(facet) => self.open_facet(facet, &sender),
            LibraryInput::ReloadFeed => {
                self.covers.borrow_mut().retry_failed();
                self.load_top_feed(&sender);
            }
            LibraryInput::RefreshProgress => self.refresh_progress(&sender),
            LibraryInput::CloseFeed => self.close_feed(None),
            LibraryInput::FeedClosed(page) => self.close_feed(Some(page)),
            LibraryInput::SetSort(order) => {
                if let Some(page) = self.top_feed_mut()
                    && page.sort != order
                {
                    page.sort = order;
                    page.revision += 1;
                }
            }
            LibraryInput::SetFilter { page, query } => {
                let pages = self.browsing.as_mut().map(|b| b.pages.iter_mut());
                if let Some(page) = pages.into_iter().flatten().find(|known| known.id == page) {
                    page.filter = query;
                }
            }
            LibraryInput::Search => {
                if let Some(view) = widgets.feed_views.last() {
                    view.start_search();
                }
            }
            LibraryInput::SetLayout(layout) => self.set_layout(layout),
            LibraryInput::ToggleLayout => self.set_layout(match self.layout {
                Layout::Grid => Layout::List,
                Layout::List => Layout::Grid,
            }),
            LibraryInput::NeedCover(url) => self.covers.borrow_mut().want(&url),
            LibraryInput::CoverUnneeded(url) => self.covers.borrow_mut().forget(&url),
            LibraryInput::OpenAfter(book) => self.open_after(book, &sender),
            LibraryInput::Select { page, entries } => {
                let pages = self.browsing.as_mut().map(|b| b.pages.iter_mut());
                if let Some(page) = pages.into_iter().flatten().find(|known| known.id == page) {
                    page.selected = entries;
                }
            }
            LibraryInput::ShowDetails(entry) => self.show_details(entry, &sender),
            LibraryInput::OpenAuthor(author) => self.open_author(author, &sender),
            LibraryInput::OpenSeries => self.open_series(&sender),
            LibraryInput::ReadShown => self.read_shown(&sender),
            LibraryInput::ToggleDetailsPane => self.set_details_pane(!self.details_pane),
            LibraryInput::AddFavorites(books) => self.add_favorites(books, &sender),
            LibraryInput::PickCollection(books) => self.pick_collection(books, &sender),
            LibraryInput::AddToCollection(collection) => {
                self.add_to_collection(collection, &sender);
            }
            LibraryInput::ClosePicker(dialog) => {
                if self
                    .picker
                    .as_ref()
                    .is_some_and(|picker| picker.dialog == dialog)
                {
                    self.picker = None;
                }
            }
            LibraryInput::MeasureCache => {}
            LibraryInput::ToggleSidebar => self.set_sidebar(!self.sidebar),
            LibraryInput::OpenSection(section) => self.open_section(section, &sender),
        }
        if measure {
            self.measure_cache(widgets);
        }
        self.fetch_covers(widgets, &sender);
        self.sync(widgets, &sender);
    }

    fn update_cmd_with_view(
        &mut self,
        widgets: &mut Self::Widgets,
        command: Self::CommandOutput,
        sender: ComponentSender<Self>,
        _root: &Self::Root,
    ) {
        let measure = matches!(
            command,
            LibraryCommand::FeedLoaded { .. } | LibraryCommand::BookFile { .. }
        );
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
            LibraryCommand::ServerSaved {
                server,
                reopen,
                stored,
            } => {
                if let Err(notice) = stored {
                    self.notices.push(notice);
                }
                if reopen && self.browsing.is_none() {
                    self.open_server(server, &sender);
                }
            }
            LibraryCommand::FeedLoaded {
                page,
                url,
                catalog,
                feed,
            } => {
                self.feed_loaded(page, &url, catalog, feed);
                self.fetch_libraries(page, &sender);
            }
            LibraryCommand::CoverLoaded { url, image } => {
                let texture = image.and_then(|image| texture_from(image).ok());
                let loaded = texture.is_some();
                self.covers.borrow_mut().finish(&url, texture);
                if loaded {
                    for view in &widgets.feed_views {
                        view.cover_loaded(&url);
                    }
                }
            }
            LibraryCommand::BookFile { opening, outcome } => {
                self.book_file_loaded(opening, outcome, &sender);
            }
            LibraryCommand::Acted(notice) => self.notices.push(notice),
            LibraryCommand::SeriesNext {
                after,
                series,
                next,
            } => self.series_next(after, &series, next, &sender),
            LibraryCommand::ProgressLoaded {
                page,
                round,
                progress,
            } => self.progress_loaded(page, round, progress),
            LibraryCommand::LibrariesLoaded { server, url, feed } => {
                let browsed = self.browsing.as_ref().map(|b| b.server.id);
                if browsed == Some(server) {
                    match feed {
                        Ok(feed) => self.libraries = library_sections(&feed, &url),
                        Err(reason) => tracing::warn!(reason, "cannot list the libraries"),
                    }
                }
            }
            LibraryCommand::Collections(collections) => {
                if let Some(picker) = &mut self.picker {
                    picker.state = match collections {
                        Ok(collections) => PickerState::Loaded(collections),
                        Err(reason) => PickerState::Failed(reason),
                    };
                }
            }
        }
        if measure {
            self.measure_cache(widgets);
        }
        self.fetch_covers(widgets, &sender);
        self.sync(widgets, &sender);
    }
}

impl LibraryWindow {
    /// Opens the book whose file was downloaded, or tells why it could not be.
    fn book_file_loaded(
        &mut self,
        opening: Opening,
        outcome: Result<(PathBuf, Option<EpubPosition>), String>,
        sender: &ComponentSender<Self>,
    ) {
        match outcome {
            Ok((path, server_epub)) => {
                let open = RemoteOpen {
                    book: opening.book,
                    content: OpenBook::Epub(path),
                    server_page: None,
                    server_epub,
                    sync: opening.sync,
                    replaces: opening.replaces,
                };
                // The application outlives its library window.
                let _ = sender.output(LibraryOutput::OpenBook(Box::new(open)));
            }
            Err(reason) => {
                let title = &opening.book.title;
                self.notices
                    .push(format!("「{title}」を開けませんでした: {reason}"));
            }
        }
    }

    fn progress_loaded(&mut self, page: u64, round: u64, progress: Option<FeedProgress>) {
        let pages = self.browsing.as_mut().map(|b| b.pages.iter_mut());
        if round == self.progress_round
            && let Some(progress) = progress
            && let Some(page) = pages.into_iter().flatten().find(|known| known.id == page)
        {
            page.update_feed(|feed| progress.apply(feed));
        }
    }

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

        let pages = self.browsing.as_ref().map_or(&[][..], Browsing::pages);
        let kept = widgets.feed_views.iter().zip(pages);
        let kept = kept.take_while(|(view, page)| view.id == page.id).count();
        while widgets.feed_views.len() > kept {
            let Some(view) = widgets.feed_views.pop() else {
                break;
            };
            // The view has gone back by itself when the user asked it to.
            if widgets.navigation.visible_page().as_ref() == Some(&view.page) {
                widgets.navigation.pop();
            }
        }
        for page in &pages[kept..] {
            let view = FeedView::new(page, &self.covers, &self.cached, sender);
            view.page.set_tag(Some(&page.id.to_string()));
            widgets.navigation.push(&view.page);
            widgets.feed_views.push(view);
        }
        self.sync_sidebar(widgets);
        let cache_usage = self.cache_usage();
        widgets.cache_usage.set_label(&cache_usage);
        for (view, page) in widgets.feed_views.iter_mut().zip(pages) {
            view.sync(page, self.layout, self.details_pane);
            view.show_cache_usage(&cache_usage);
        }

        for notice in &self.notices[widgets.shown_notices..] {
            widgets.toasts.add_toast(adw::Toast::new(notice));
        }
        widgets.shown_notices = self.notices.len();

        match (&self.editor, &widgets.dialog) {
            (Some(editor), Some(dialog)) => dialog.sync(editor),
            (Some(editor), None) => {
                let editing = editor.editing.and_then(|id| {
                    let server = self.servers.iter().find(|server| server.id == id);
                    server.map(|server| ServerForm {
                        auto_connect: self.auto_connect == Some(server.id),
                        ..ServerForm::of(server)
                    })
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

        match (&self.picker, &mut widgets.picker) {
            (Some(picker), Some(dialog)) => dialog.sync(picker),
            (Some(picker), None) => {
                let dialog = CollectionDialog::present(&widgets.window, picker, sender);
                widgets.picker = Some(dialog);
            }
            (None, Some(_)) => {
                if let Some(dialog) = widgets.picker.take() {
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
    row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
    row.set_activatable(true);
    row.connect_activated({
        let sender = sender.clone();
        move |_| sender.input(LibraryInput::OpenServer(id))
    });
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

fn section_row(section: &Section) -> gtk::ListBoxRow {
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(12)
        .build();
    content.append(&gtk::Image::from_icon_name(section.icon));
    content.append(
        &gtk::Label::builder()
            .label(&section.title)
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build(),
    );
    gtk::ListBoxRow::builder()
        .child(&content)
        .tooltip_text(&section.title)
        .build()
}

fn section_heading(title: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(title)
        .xalign(0.0)
        .margin_top(12)
        .margin_start(12)
        .margin_bottom(6)
        .css_classes(["heading", "dim-label"])
        .build()
}

/// `None` when `books` does not list the book `id`, else the first readable
/// book after it, if any.
fn readable_after<'a>(
    books: impl IntoIterator<Item = &'a Book>,
    id: &str,
) -> Option<Option<&'a Book>> {
    let mut books = books.into_iter();
    books.find(|listed| listed.id == id)?;
    Some(books.find(|listed| listed.is_readable()))
}

/// Row titles are Pango markup.
fn glib_escape(text: &str) -> String {
    gtk::glib::markup_escape_text(text).to_string()
}

/// Browsing a catalog.
impl LibraryWindow {
    fn top_feed(&self) -> Option<&FeedPage> {
        self.browsing.as_ref()?.pages.last()
    }

    fn top_feed_mut(&mut self) -> Option<&mut FeedPage> {
        self.browsing.as_mut()?.pages.last_mut()
    }

    fn open_server(&mut self, server: ServerId, sender: &ComponentSender<Self>) {
        let Some(server) = self.servers.iter().find(|known| known.id == server) else {
            return;
        };
        let url = server.profile.base_url().clone();
        let title = server.profile.name().to_owned();
        self.browsing = Some(Browsing {
            server: server.clone(),
            catalog: None,
            pages: Vec::new(),
        });
        self.libraries.clear();
        self.push_feed(url, title, sender);
    }

    fn push_feed(&mut self, url: url::Url, title: String, sender: &ComponentSender<Self>) {
        let Some(browsing) = &mut self.browsing else {
            return;
        };
        self.last_page += 1;
        browsing.pages.push(FeedPage {
            id: self.last_page,
            url,
            title,
            state: FeedState::Loading,
            sort: SortOrder::default(),
            filter: String::new(),
            revision: 0,
            selected: Vec::new(),
            detail: None,
        });
        self.load_top_feed(sender);
    }

    /// Fetches the progress of the books of every feed loaded, once what
    /// readers are sending has arrived.
    fn refresh_progress(&mut self, sender: &ComponentSender<Self>) {
        let Some(browsing) = &self.browsing else {
            return;
        };
        let Some(catalog) = browsing.catalog.clone() else {
            return;
        };
        self.progress_round += 1;
        let round = self.progress_round;
        let feeds: Vec<(u64, url::Url)> = browsing
            .pages
            .iter()
            .filter_map(|page| Some((page.id, progress_url(&page.url, page.feed()?)?)))
            .collect();
        for (page, url) in feeds {
            let catalog = Arc::clone(&catalog);
            let activity = Arc::clone(&self.sync_activity);
            sender.spawn_oneshot_command(move || {
                activity.wait_idle(PROGRESS_SETTLE);
                let progress = catalog
                    .feed_progress(&url)
                    .inspect_err(
                        |error| tracing::warn!(%error, "cannot fetch the progress of a feed"),
                    )
                    .ok();
                LibraryCommand::ProgressLoaded {
                    page,
                    round,
                    progress,
                }
            });
        }
    }

    fn load_top_feed(&mut self, sender: &ComponentSender<Self>) {
        let Some(browsing) = &mut self.browsing else {
            return;
        };
        let Some(page) = browsing.pages.last_mut() else {
            return;
        };
        // A book in no series has nothing to list beside its details.
        if page
            .detail
            .as_ref()
            .is_some_and(|detail| detail.series.is_none())
        {
            return;
        }
        page.set_state(FeedState::Loading);
        let (id, url) = (page.id, page.url.clone());
        let server = browsing.server.clone();
        let catalog = browsing.catalog.clone();
        let secrets = Arc::clone(&self.secrets);
        let cache = Arc::clone(&self.cache);
        sender.spawn_oneshot_command(move || {
            let (catalog, feed) = fetch_feed(&server, catalog, &*secrets, &cache, &url);
            LibraryCommand::FeedLoaded {
                page: id,
                url,
                catalog,
                feed,
            }
        });
    }

    fn feed_loaded(
        &mut self,
        page: u64,
        url: &url::Url,
        catalog: Option<Arc<Catalog>>,
        feed: Result<Feed, String>,
    ) {
        let Some(browsing) = &mut self.browsing else {
            return;
        };
        // The page may have been left while its feed was on the way.
        let Some(index) = browsing.pages.iter().position(|known| known.id == page) else {
            return;
        };
        if browsing.catalog.is_none() {
            browsing.catalog = catalog;
        }
        // Another facet was chosen while this one was on the way.
        if browsing.pages[index].url != *url {
            return;
        }
        if index == 0
            && let Ok(feed) = &feed
        {
            let template = feed.links.progress_sync.as_deref();
            if let Err(error) = self.store.set_progress_sync(browsing.server.id, template) {
                tracing::warn!(%error, "cannot record where the server syncs progress");
            }
            browsing.server.progress_sync = template.map(str::to_owned);
            let known = self.servers.iter_mut();
            if let Some(known) = known
                .into_iter()
                .find(|known| known.id == browsing.server.id)
            {
                known
                    .progress_sync
                    .clone_from(&browsing.server.progress_sync);
            }
        }
        browsing.pages[index].set_state(match feed {
            Ok(feed) => FeedState::Loaded(feed),
            Err(reason) => FeedState::Failed(reason),
        });
    }

    fn open_entry(&mut self, entry: usize, sender: &ComponentSender<Self>) {
        let Some(page) = self.top_feed() else {
            return;
        };
        let Some(entry) = page.feed().and_then(|feed| feed.entries.get(entry)) else {
            return;
        };
        let feed_url = page.url.clone();
        match entry.clone() {
            Entry::Navigation(navigation) => match feed_url.join(&navigation.href) {
                Ok(url) => self.push_feed(url, navigation.title, sender),
                Err(_) => self
                    .notices
                    .push("リンク先の URL が正しくありません".to_owned()),
            },
            Entry::Book(book) => self.open_book(&feed_url, book, None, sender),
        }
    }

    fn open_book(
        &mut self,
        feed_url: &url::Url,
        book: Book,
        replaces: Option<RemoteBook>,
        sender: &ComponentSender<Self>,
    ) {
        let Some(browsing) = &self.browsing else {
            return;
        };
        let Some(catalog) = browsing.catalog.clone() else {
            return;
        };
        let opening = Opening {
            book: RemoteBook {
                server: browsing.server.id,
                id: book.id.clone(),
                title: book.title.clone(),
                series: (book.series.as_ref()).and_then(|series| feed_url.join(&series.href).ok()),
            },
            sync: ProgressSync::for_book(Arc::clone(&catalog), &browsing.server, &book),
            replaces,
        };
        let streamed = book
            .pages
            .as_ref()
            .is_some_and(|pages| pages.page_count > 0);
        if streamed && let Some(source) = catalog.page_source(feed_url, &book) {
            let open = RemoteOpen {
                book: opening.book,
                content: OpenBook::Pages {
                    source: Arc::new(source),
                    start_page: None,
                    toc: Vec::new(),
                },
                server_page: book.pages.as_ref().and_then(|pages| pages.last_read),
                server_epub: None,
                sync: opening.sync,
                replaces: opening.replaces,
            };
            // The application outlives its library window.
            let _ = sender.output(LibraryOutput::OpenBook(Box::new(open)));
        } else if book.is_epub() && book.acquisition.is_some() {
            self.notices
                .push(format!("「{}」をダウンロードしています", book.title));
            let feed_url = feed_url.clone();
            sender.spawn_oneshot_command(move || {
                let outcome = catalog.book_file(&feed_url, &book).map_err(|error| {
                    tracing::warn!(
                        error = &error as &dyn std::error::Error,
                        "cannot download a book"
                    );
                    match &error {
                        BookFileError::NoFile => {
                            "ダウンロードできるファイルがありません".to_owned()
                        }
                        BookFileError::InvalidUrl(error) => {
                            format!("ファイルの URL が正しくありません: {error}")
                        }
                        BookFileError::Download(error) => describe_remote(error),
                    }
                });
                // A server that cannot say where the book was left does not
                // keep it from being read.
                let server_epub = opening.sync.as_ref().and_then(|sync| {
                    let progress = sync.pull().inspect_err(|error| {
                        tracing::warn!(
                            error = error as &dyn std::error::Error,
                            "cannot ask the server for the progress"
                        );
                    });
                    progress.ok()?.epub
                });
                LibraryCommand::BookFile {
                    opening,
                    outcome: outcome.map(|path| (path, server_epub)),
                }
            });
        } else {
            self.notices.push(format!(
                "「{}」はこのリーダーで開けない形式です",
                book.title
            ));
        }
    }

    /// The connection to the server of `book`, while its catalog is browsed.
    fn catalog_of(&self, book: &RemoteBook) -> Option<Arc<Catalog>> {
        let browsing = self.browsing.as_ref()?;
        (browsing.server.id == book.server)
            .then(|| browsing.catalog.clone())
            .flatten()
    }

    /// Opens the volume that follows `book` in its series, or else the book
    /// that follows it in the feed it is found in.
    fn open_after(&mut self, book: RemoteBook, sender: &ComponentSender<Self>) {
        let series = book.series.clone();
        let (Some(series), Some(catalog)) = (series, self.catalog_of(&book)) else {
            self.open_after_in_feeds(book, sender);
            return;
        };
        sender.spawn_oneshot_command(move || {
            let next = catalog
                .feed(&series)
                .map(|feed| match readable_after(feed.books(), &book.id) {
                    None => VolumeAfter::Unlisted,
                    Some(None) => VolumeAfter::Last,
                    Some(Some(next)) => VolumeAfter::Next(Box::new(next.clone())),
                })
                .map_err(|error| describe_remote(&error));
            LibraryCommand::SeriesNext {
                after: book,
                series,
                next,
            }
        });
    }

    fn series_next(
        &mut self,
        after: RemoteBook,
        series: &url::Url,
        next: Result<VolumeAfter, String>,
        sender: &ComponentSender<Self>,
    ) {
        match next {
            Ok(VolumeAfter::Next(next)) if self.catalog_of(&after).is_some() => {
                self.open_book(series, *next, Some(after), sender);
            }
            Ok(VolumeAfter::Next(_) | VolumeAfter::Last) => {
                // The application outlives its library window.
                let _ = sender.output(LibraryOutput::NoNextBook(after));
            }
            Ok(VolumeAfter::Unlisted) => self.open_after_in_feeds(after, sender),
            Err(reason) => {
                tracing::warn!(reason, %series, "cannot fetch the series of a book");
                self.open_after_in_feeds(after, sender);
            }
        }
    }

    /// Opens the book that follows `book` in the feed it is found in, looking
    /// from the feed on top down to the root.
    fn open_after_in_feeds(&mut self, book: RemoteBook, sender: &ComponentSender<Self>) {
        let next = self.browsing.as_ref().and_then(|browsing| {
            if browsing.server.id != book.server {
                return None;
            }
            browsing.pages.iter().rev().find_map(|page| {
                let entries = page.entries();
                let books = entries.iter().filter_map(|(_, entry)| match entry {
                    Entry::Book(listed) => Some(listed),
                    Entry::Navigation(_) => None,
                });
                let next = readable_after(books, &book.id)??;
                Some((page.url.clone(), next.clone()))
            })
        });
        match next {
            Some((feed_url, next)) => self.open_book(&feed_url, next, Some(book), sender),
            None => {
                // The application outlives its library window.
                let _ = sender.output(LibraryOutput::NoNextBook(book));
            }
        }
    }

    /// The books `books` picks that a server can act on, the numbers in
    /// their ids, how notices name them, the link of the feed on top that
    /// `link` picks, and the connection to act through.
    fn books_action(
        &self,
        books: Books,
        link: impl FnOnce(&FeedLinks) -> Option<&str>,
    ) -> Option<(Vec<i64>, String, url::Url, Arc<Catalog>)> {
        let browsing = self.browsing.as_ref()?;
        let page = browsing.pages.last()?;
        let (picked, base) = match books {
            Books::Selected => (page.selected_books(), &page.url),
            Books::Shown => {
                let (book, base) = page.shown_book()?;
                book.numeric_id()?;
                (vec![book], base)
            }
        };
        let label = match picked.as_slice() {
            [] => return None,
            [book] => format!("「{}」", book.title),
            many => format!("{} 冊", many.len()),
        };
        let ids = picked.iter().filter_map(|book| book.numeric_id()).collect();
        let links = match (books, page.detail()) {
            (Books::Shown, Some(detail)) if base == &detail.source => &detail.links,
            _ => &page.feed()?.links,
        };
        let url = base.join(link(links)?).ok()?;
        let catalog = browsing.catalog.clone()?;
        Some((ids, label, url, catalog))
    }

    fn add_favorites(&mut self, books: Books, sender: &ComponentSender<Self>) {
        let action = self.books_action(books, |links| links.favorites.as_deref());
        let Some((books, label, url, catalog)) = action else {
            return;
        };
        sender.spawn_oneshot_command(move || {
            LibraryCommand::Acted(match catalog.add_favorites(&url, &books) {
                Ok(()) => format!("{label}をお気に入りに追加しました"),
                Err(error) => {
                    let reason = describe_remote(&error);
                    format!("お気に入りに追加できませんでした: {reason}")
                }
            })
        });
    }

    fn pick_collection(&mut self, books: Books, sender: &ComponentSender<Self>) {
        let action = self.books_action(books, |links| links.collections.as_deref());
        let Some((books, title, url, catalog)) = action else {
            return;
        };
        self.dialogs += 1;
        self.picker = Some(CollectionPicker {
            dialog: self.dialogs,
            books,
            title,
            state: PickerState::Loading,
        });
        sender.spawn_oneshot_command(move || {
            LibraryCommand::Collections(fetch_collections(&catalog, &url))
        });
    }

    fn add_to_collection(&mut self, collection: usize, sender: &ComponentSender<Self>) {
        let Some(picker) = self.picker.take() else {
            return;
        };
        let catalog = self
            .browsing
            .as_ref()
            .and_then(|browsing| browsing.catalog.clone());
        let PickerState::Loaded(collections) = picker.state else {
            return;
        };
        let (Some(collection), Some(catalog)) = (collections.into_iter().nth(collection), catalog)
        else {
            return;
        };
        let (books, label) = (picker.books, picker.title);
        sender.spawn_oneshot_command(move || {
            let name = &collection.title;
            LibraryCommand::Acted(match catalog.add_to_collection(&collection.url, &books) {
                Ok(()) => format!("{label}を「{name}」に追加しました"),
                Err(error) => {
                    let reason = describe_remote(&error);
                    format!("「{name}」に追加できませんでした: {reason}")
                }
            })
        });
    }

    /// Opens a page with the details of the entry `entry` of the feed on
    /// top, or of the first one selected, when it is a book.
    fn show_details(&mut self, entry: Option<usize>, sender: &ComponentSender<Self>) {
        let Some(page) = self.top_feed() else {
            return;
        };
        let Some(feed) = page.feed() else {
            return;
        };
        let entry = entry.or_else(|| page.selected.first().copied());
        let Some(Entry::Book(book)) = entry.and_then(|entry| feed.entries.get(entry)) else {
            return;
        };
        let source = page.url.clone();
        let series = (book.series.as_ref()).and_then(|series| source.join(&series.href).ok());
        let detail = Detail {
            book: book.clone(),
            source: source.clone(),
            links: feed.links.clone(),
            series: series.clone(),
        };
        let Some(browsing) = &mut self.browsing else {
            return;
        };
        self.last_page += 1;
        browsing.pages.push(FeedPage {
            id: self.last_page,
            url: series.unwrap_or(source),
            title: detail.book.title.clone(),
            state: FeedState::Loaded(Feed::default()),
            sort: SortOrder::default(),
            filter: String::new(),
            revision: 0,
            selected: Vec::new(),
            detail: Some(Box::new(detail)),
        });
        self.load_top_feed(sender);
    }

    fn open_author(&mut self, author: usize, sender: &ComponentSender<Self>) {
        let link = self.top_feed().and_then(|page| {
            let (book, base) = page.shown_book()?;
            let author = book.authors.get(author)?;
            let url = base.join(author.href.as_deref()?).ok()?;
            Some((url, author.name.clone()))
        });
        if let Some((url, name)) = link {
            self.push_feed(url, name, sender);
        }
    }

    fn open_series(&mut self, sender: &ComponentSender<Self>) {
        let link = self.top_feed().and_then(|page| {
            let (book, base) = page.shown_book()?;
            let series = book.series.as_ref()?;
            let url = base.join(&series.href).ok()?;
            Some((
                url,
                series.name.clone().unwrap_or_else(|| book.title.clone()),
            ))
        });
        if let Some((url, name)) = link {
            self.push_feed(url, name, sender);
        }
    }

    fn read_shown(&mut self, sender: &ComponentSender<Self>) {
        let shown = self.top_feed().and_then(|page| {
            let (book, base) = page.shown_book()?;
            Some((base.clone(), book.clone()))
        });
        if let Some((base, book)) = shown {
            self.open_book(&base, book, None, sender);
        }
    }

    fn open_facet(&mut self, facet: usize, sender: &ComponentSender<Self>) {
        let Some(page) = self.top_feed_mut() else {
            return;
        };
        let facet = page.feed().and_then(|feed| feed.facets.get(facet));
        let Some(url) = facet.and_then(|facet| page.url.join(&facet.href).ok()) else {
            return;
        };
        page.url = url;
        self.load_top_feed(sender);
    }

    /// Goes back from the feed on top; from `page` only while it is on top.
    fn close_feed(&mut self, page: Option<u64>) {
        let Some(browsing) = &mut self.browsing else {
            return;
        };
        let on_top = browsing.pages.last().map(|top| top.id);
        if page.is_none() || page == on_top {
            browsing.pages.pop();
        }
        if browsing.pages.is_empty() {
            self.browsing = None;
        }
    }

    /// Leaves every feed but the root and opens the section at `index` of the sidebar.
    fn open_section(&mut self, index: usize, sender: &ComponentSender<Self>) {
        let Some(section) = self.sections().into_iter().nth(index) else {
            return;
        };
        let Some(browsing) = &mut self.browsing else {
            return;
        };
        if section.kind == SectionKind::Top {
            browsing.pages.truncate(1);
            return;
        }
        let opened = browsing
            .pages
            .get(1)
            .is_some_and(|page| page.url == section.url);
        if opened {
            browsing.pages.truncate(2);
            return;
        }
        browsing.pages.truncate(1);
        self.push_feed(section.url, section.title, sender);
    }

    /// Lists the server's libraries in the sidebar once its root feed, page
    /// `page`, has loaded and leads to them.
    fn fetch_libraries(&self, page: u64, sender: &ComponentSender<Self>) {
        let Some(browsing) = &self.browsing else {
            return;
        };
        let Some(root) = browsing.pages.first().filter(|root| root.id == page) else {
            return;
        };
        let Some(feed) = root.feed() else {
            return;
        };
        let href = feed.entries.iter().find_map(|entry| match entry {
            Entry::Navigation(navigation) if navigation.id == LIBRARIES_ID => {
                Some(navigation.href.as_str())
            }
            Entry::Navigation(_) | Entry::Book(_) => None,
        });
        let Some(url) = href.and_then(|href| root.url.join(href).ok()) else {
            return;
        };
        let server = browsing.server.clone();
        let catalog = browsing.catalog.clone();
        let secrets = Arc::clone(&self.secrets);
        let cache = Arc::clone(&self.cache);
        sender.spawn_oneshot_command(move || {
            let (_, feed) = fetch_feed(&server, catalog, &*secrets, &cache, &url);
            LibraryCommand::LibrariesLoaded {
                server: server.id,
                url,
                feed,
            }
        });
    }

    fn set_sidebar(&mut self, shown: bool) {
        self.sidebar = shown;
        let name = if shown { "shown" } else { "hidden" };
        if let Err(error) = self.store.set_preference(SIDEBAR_PREFERENCE, name) {
            tracing::warn!(%error, "cannot save whether the sidebar is shown");
        }
    }

    fn sync_sidebar(&self, widgets: &mut LibraryWidgets) {
        let sections = self.sections();
        if widgets.listed_sections != sections {
            widgets.sections.remove_all();
            let mut libraries_heading = false;
            for section in &sections {
                let row = section_row(section);
                if section.kind == SectionKind::Library && !libraries_heading {
                    libraries_heading = true;
                    row.set_widget_name(FIRST_LIBRARY);
                }
                widgets.sections.append(&row);
            }
            widgets.listed_sections = sections;
        }
        let current = self.current_section();
        let row = current.and_then(|index| i32::try_from(index).ok());
        let row = row.and_then(|index| widgets.sections.row_at_index(index));
        widgets.sections.select_row(row.as_ref());
        let server = self.browsing.as_ref().map(|b| b.server.profile.name());
        widgets.sidebar_title.set_title(server.unwrap_or_default());
        widgets
            .split
            .set_show_sidebar(self.sidebar && !widgets.listed_sections.is_empty());
        let action = widgets.window.lookup_action("show-sidebar");
        if let Some(action) = action.and_downcast::<gio::SimpleAction>() {
            action.set_state(&self.sidebar.to_variant());
        }
        let action = widgets.window.lookup_action("show-details-pane");
        if let Some(action) = action.and_downcast::<gio::SimpleAction>() {
            action.set_state(&self.details_pane.to_variant());
        }
    }

    fn set_details_pane(&mut self, shown: bool) {
        self.details_pane = shown;
        let name = if shown { "shown" } else { "hidden" };
        if let Err(error) = self.store.set_preference(DETAILS_PANE_PREFERENCE, name) {
            tracing::warn!(%error, "cannot save whether the details pane is shown");
        }
    }

    fn set_layout(&mut self, layout: Layout) {
        self.layout = layout;
        if let Err(error) = self.store.set_preference(LAYOUT_PREFERENCE, layout.name()) {
            tracing::warn!(%error, "cannot save the catalog layout");
        }
    }

    /// Measures the disk cache again: its size, and which books browsed have
    /// their files in it. The cells of books that changed are redrawn.
    fn measure_cache(&mut self, widgets: &LibraryWidgets) {
        self.cache_used = self.cache.size();
        let catalog = self
            .browsing
            .as_ref()
            .and_then(|browsing| browsing.catalog.as_ref());
        let pages = self.browsing.as_ref().map_or(&[][..], Browsing::pages);
        let cached: HashSet<String> = catalog.map_or_else(HashSet::new, |catalog| {
            pages
                .iter()
                .filter_map(FeedPage::feed)
                .flat_map(|feed| feed.books())
                .filter(|book| catalog.keeps_book_file(book))
                .map(|book| book.id.clone())
                .collect()
        });
        let changed: Vec<String> = cached
            .symmetric_difference(&self.cached.borrow())
            .cloned()
            .collect();
        if changed.is_empty() {
            return;
        }
        self.cached.replace(cached);
        for view in &widgets.feed_views {
            view.cache_changed(&changed);
        }
    }

    /// Starts fetching the covers that are waiting, as many as may be
    /// fetched at once, those nearest to what is on screen first.
    fn fetch_covers(&self, widgets: &LibraryWidgets, sender: &ComponentSender<Self>) {
        let catalog = self
            .browsing
            .as_ref()
            .and_then(|browsing| browsing.catalog.clone());
        let Some(catalog) = catalog else {
            return;
        };
        let nearest = |waiting: &[&str]| {
            let view = widgets.feed_views.last();
            view.map_or(0, |view| view.nearest(waiting))
        };
        loop {
            let Some(url) = self.covers.borrow_mut().next(nearest) else {
                break;
            };
            let catalog = Arc::clone(&catalog);
            sender.spawn_oneshot_command(move || {
                let image = fetch_cover(&catalog, &url);
                LibraryCommand::CoverLoaded { url, image }
            });
        }
    }
}

/// What was kept from the last run: the layout, the server to connect to,
/// and whether the sidebar and the details pane are shown.
fn kept_preferences(store: &Store) -> (Layout, Option<ServerId>, bool, bool) {
    let layout = store.preference(LAYOUT_PREFERENCE).ok().flatten();
    let layout = layout
        .and_then(|name| Layout::named(&name))
        .unwrap_or_default();
    let auto_connect = store.auto_connect().unwrap_or_else(|error| {
        tracing::warn!(%error, "cannot read the server to connect to");
        None
    });
    let sidebar = store.preference(SIDEBAR_PREFERENCE).ok().flatten();
    let sidebar = sidebar.is_none_or(|shown| shown != "hidden");
    let details_pane = store.preference(DETAILS_PANE_PREFERENCE).ok().flatten();
    let details_pane = details_pane.is_some_and(|shown| shown == "shown");
    (layout, auto_connect, sidebar, details_pane)
}

/// The page shown while there is no server.
fn empty_page() -> adw::StatusPage {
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
    adw::StatusPage::builder()
        .icon_name("library-symbolic")
        .title("Bookwall")
        .description(
            "OPDS サーバーを追加するか、ローカルのファイルやフォルダを開いて読み始められます",
        )
        .child(&buttons)
        .build()
}

/// The list of the servers, and the page that shows it.
fn server_listing() -> (gtk::ListBox, gtk::ScrolledWindow) {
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
    (servers, scrolled)
}

fn install_actions(
    window: &adw::ApplicationWindow,
    sidebar: bool,
    details_pane: bool,
    sender: &ComponentSender<LibraryWindow>,
) {
    let add_action = gio::ActionEntry::builder("add-server")
        .activate({
            let sender = sender.clone();
            move |_: &adw::ApplicationWindow, _, _| sender.input(LibraryInput::AddServer)
        })
        .build();
    let toggle_layout = gio::ActionEntry::builder("toggle-layout")
        .activate({
            let sender = sender.clone();
            move |_: &adw::ApplicationWindow, _, _| sender.input(LibraryInput::ToggleLayout)
        })
        .build();
    let search = gio::ActionEntry::builder("search")
        .activate({
            let sender = sender.clone();
            move |_: &adw::ApplicationWindow, _, _| sender.input(LibraryInput::Search)
        })
        .build();
    let show_sidebar = gio::ActionEntry::builder("show-sidebar")
        .state(sidebar.to_variant())
        .activate({
            let sender = sender.clone();
            move |_: &adw::ApplicationWindow, _, _| sender.input(LibraryInput::ToggleSidebar)
        })
        .build();
    let show_details_pane = gio::ActionEntry::builder("show-details-pane")
        .state(details_pane.to_variant())
        .activate({
            let sender = sender.clone();
            move |_: &adw::ApplicationWindow, _, _| {
                sender.input(LibraryInput::ToggleDetailsPane);
            }
        })
        .build();
    let show_details = gio::ActionEntry::builder("show-details")
        .activate({
            let sender = sender.clone();
            move |_: &adw::ApplicationWindow, _, _| sender.input(LibraryInput::ShowDetails(None))
        })
        .build();
    window.add_action_entries([
        add_action,
        toggle_layout,
        search,
        show_sidebar,
        show_details_pane,
        show_details,
    ]);
}

/// The header bar of the page that lists the servers, and its label of the cache.
fn servers_header() -> (adw::HeaderBar, gtk::Label) {
    let cache_usage = cache_usage_label();
    let header = adw::HeaderBar::new();
    header.pack_start(&cache_usage);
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
    header.pack_end(&crate::reader::preferences_button());
    header.pack_end(&crate::shortcuts::shortcuts_button());
    header.pack_end(&open_dir);
    header.pack_end(&open);
    (header, cache_usage)
}

/// The pages of the window: `servers` first, and the feeds browsed over it.
fn page_navigation(
    servers: &adw::ToolbarView,
    sender: &ComponentSender<LibraryWindow>,
) -> adw::NavigationView {
    let navigation = adw::NavigationView::new();
    navigation.add(
        &adw::NavigationPage::builder()
            .title("Bookwall")
            .tag("servers")
            .child(servers)
            .build(),
    );
    navigation.connect_popped({
        let sender = sender.clone();
        move |_, page| {
            // Feed pages are tagged with their ids.
            let id = page.tag().and_then(|tag| tag.parse().ok());
            if let Some(id) = id {
                sender.input(LibraryInput::FeedClosed(id));
            }
        }
    });
    navigation
}

/// The list of the sections of a server, its title, and the sidebar that shows them.
fn section_sidebar(
    sender: &ComponentSender<LibraryWindow>,
) -> (gtk::ListBox, adw::WindowTitle, adw::ToolbarView) {
    let sections = gtk::ListBox::builder()
        .css_classes(["navigation-sidebar"])
        .build();
    sections.set_header_func(|row, _| {
        let first = row.widget_name() == FIRST_LIBRARY;
        row.set_header(first.then(|| section_heading("ライブラリ")).as_ref());
    });
    sections.connect_row_activated({
        let sender = sender.clone();
        move |_, row| {
            if let Ok(index) = usize::try_from(row.index()) {
                sender.input(LibraryInput::OpenSection(index));
            }
        }
    });
    let sidebar_title = adw::WindowTitle::new("", "");
    let sidebar_header = adw::HeaderBar::builder()
        .title_widget(&sidebar_title)
        .build();
    let sidebar_view = adw::ToolbarView::new();
    sidebar_view.add_top_bar(&sidebar_header);
    sidebar_view.set_content(Some(
        &gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&sections)
            .build(),
    ));
    (sections, sidebar_title, sidebar_view)
}

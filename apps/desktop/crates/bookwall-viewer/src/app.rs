//! The application object: owns the windows and routes open requests to them.

use std::cell::RefCell;
use std::fmt;
use std::io;
use std::path::Path;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::Duration;

use bookwall_core::book::OpenBook;
use bookwall_core::config::ConfigFile;
use bookwall_core::dirs::{AppDirs, PlatformDirs};
use bookwall_core::disk_cache::DiskCache;
use bookwall_core::epub::EpubSettings;
use bookwall_core::local::{self, LocalTarget, ResolveError};
use bookwall_core::pdf::PdfRenderer;
use bookwall_core::server::{MemorySecrets, SecretStore};
use bookwall_core::source::OpenError;
use bookwall_core::store::{BookKey, Store};
use bookwall_core::sync::{ProgressPusher, SyncActivity};
use clap::Parser;
use relm4::adw::prelude::*;
use relm4::gtk::{gio, glib};
use relm4::{Component, ComponentController, Controller, RelmApp, adw, gtk};

use crate::cli::Cli;
use crate::input_settings::InputSettings;
use crate::library::{LibraryInit, LibraryInput, LibraryOutput, LibraryWindow};
use crate::reader::{
    BookOrigin, Preferences, PreferencesInit, PreferencesInput, PreferencesOutput, ReaderInit,
    ReaderInput, ReaderOutput, ReaderWindow, RemoteOpen,
};
use crate::secrets::platform_secrets;

pub const APP_ID: &str = "net.joker1007.bookwall.Viewer";

const NO_NEXT_BOOK: &str = "次の本はありません";
const DATABASE_FILE: &str = "bookwall.db";
const CONFIG_FILE: &str = "config.toml";
const REMOTE_CACHE_DIR: &str = "remote";
/// How long the application waits at exit for progress on its way to servers.
const SYNC_GRACE: Duration = Duration::from_secs(5);

/// Keyboard shortcuts of the application and window actions.
const DEFAULT_ACCELS: [(&str, &[&str]); 37] = [
    ("app.open-file", &["<Control>o"]),
    ("app.preferences", &["<Control>comma"]),
    ("app.open-folder", &["<Control><Shift>o"]),
    ("app.quit", &["<Control>q"]),
    ("app.show-shortcuts", &["<Control>question"]),
    ("window.close", &["<Control>w"]),
    ("win.add-server", &["<Control>n"]),
    ("win.show-sidebar", &["F9"]),
    ("win.search", &["<Control>f"]),
    ("win.show-details", &["<Alt>Return"]),
    ("win.show-details-pane", &["<Control>i"]),
    ("win.close-reader", &["q"]),
    ("win.toggle-fullscreen", &["F11", "f"]),
    ("win.toggle-menu", &["m"]),
    ("win.next-page", &["space", "Page_Down", "Down"]),
    (
        "win.previous-page",
        &["BackSpace", "<Shift>space", "Page_Up", "Up"],
    ),
    ("win.go-left", &["Left"]),
    ("win.go-right", &["Right"]),
    ("win.go-left-single", &["<Shift>Left"]),
    ("win.go-right-single", &["<Shift>Right"]),
    ("win.go-left-continuous", &["<Control>Left"]),
    ("win.go-right-continuous", &["<Control>Right"]),
    ("win.first-page", &["Home"]),
    ("win.last-page", &["End"]),
    ("win.zoom-in", &["plus", "equal", "KP_Add"]),
    ("win.zoom-out", &["minus", "KP_Subtract"]),
    ("win.zoom-reset", &["0", "KP_0"]),
    ("win.nudge-offset", &["o"]),
    ("win.show-thumbnails", &["g", "<Shift>g"]),
    ("win.show-settings", &["comma"]),
    ("win.show-toc", &["c"]),
    ("win.copy-selection", &["<Control>c"]),
    ("win.cycle-direction", &["d"]),
    ("win.toggle-spread", &["2"]),
    ("win.cycle-spread-mode", &["s"]),
    ("win.cycle-fit-mode", &["w"]),
    ("win.escape", &["Escape"]),
];

/// Dialogs float over their windows with an edge and a shadow, so they stand
/// out from windows of the same colour.
const STYLE: &str = "dialog.floating sheet {
  box-shadow: 0 0 0 2px alpha(@window_fg_color, 0.4), 0 6px 20px 6px alpha(black, 0.8), 0 20px 80px 24px alpha(black, 0.6);
}";

fn install_style(gtk_app: &adw::Application) {
    let apply = || {
        let Some(display) = gtk::gdk::Display::default() else {
            return;
        };
        let provider = gtk::CssProvider::new();
        provider.load_from_string(STYLE);
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    };
    if gtk::gdk::Display::default().is_some() {
        apply();
    } else {
        gtk_app.connect_startup(move |_| apply());
    }
}

/// Whether windows are put on screen. Tests drive hidden windows, which load
/// no web content: an EPUB reader keeps the commands it would have run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presentation {
    Visible,
    Hidden,
}

/// Why a path could not be opened in a reader.
#[derive(Debug, thiserror::Error)]
pub enum OpenFailure {
    #[error(transparent)]
    Resolve(#[from] ResolveError),
    #[error(transparent)]
    Open(#[from] OpenError),
}

/// Runs the viewer until its last window closes.
#[must_use]
pub fn run() -> glib::ExitCode {
    let gtk_app = adw::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();
    let dirs = PlatformDirs::new();
    let config = dirs
        .as_ref()
        .map(|dirs| ConfigFile::new(dirs.config_dir().join(CONFIG_FILE)));
    let input = config
        .clone()
        .map_or_else(InputSettings::default, InputSettings::load);
    // A file that cannot be read is reported when the input settings load it.
    let capacity = config
        .and_then(|file| file.load().ok())
        .unwrap_or_default()
        .cache_capacity();
    let store = open_store(dirs.as_ref());
    let secrets = match store.installation_id() {
        Ok(installation) => platform_secrets(&installation),
        Err(error) => {
            tracing::warn!(%error, "server passwords will not be kept after this run");
            Arc::new(MemorySecrets::new())
        }
    };
    let cache = match open_cache(dirs.as_ref(), capacity) {
        Ok(cache) => cache,
        Err(error) => {
            tracing::error!(%error, "cannot keep what is fetched from servers anywhere");
            return glib::ExitCode::FAILURE;
        }
    };
    let app = App::new(
        &gtk_app,
        Presentation::Visible,
        store,
        input,
        secrets,
        cache,
    );
    gtk_app.connect_command_line({
        let app = app.clone();
        move |_, command_line| app.handle_command_line(command_line)
    });
    let code = gtk_app.run();
    if !app.wait_for_sync(SYNC_GRACE) {
        tracing::warn!("the last reading positions did not reach their servers");
    }
    code
}

/// Opens the user's database, falling back to one that lasts for this run
/// so the viewer still works when the data directory is unusable.
fn open_store(dirs: Option<&PlatformDirs>) -> Store {
    let persistent = dirs.and_then(|dirs| {
        let path = dirs.data_dir().join(DATABASE_FILE);
        Store::open(&path)
            .inspect_err(
                |error| tracing::warn!(%error, path = %path.display(), "cannot open the database"),
            )
            .ok()
    });
    persistent.unwrap_or_else(|| {
        tracing::warn!("reading positions will not be kept after this run");
        Store::in_memory().expect("SQLite can always create an in-memory database")
    })
}

/// Opens the cache of what is fetched from servers, falling back to a
/// temporary directory when the cache directory is unusable.
fn open_cache(dirs: Option<&PlatformDirs>, capacity: u64) -> io::Result<Arc<DiskCache>> {
    let persistent = dirs.and_then(|dirs| {
        let path = dirs.cache_dir().join(REMOTE_CACHE_DIR);
        DiskCache::open(&path, capacity)
            .inspect_err(
                |error| tracing::warn!(%error, path = %path.display(), "cannot open the cache"),
            )
            .ok()
    });
    let cache = match persistent {
        Some(cache) => cache,
        None => DiskCache::temporary(capacity)?,
    };
    Ok(Arc::new(cache))
}

#[cfg(feature = "poppler")]
fn pdf_renderer() -> Option<Box<dyn PdfRenderer>> {
    Some(Box::new(bookwall_pdf_poppler::PopplerRenderer))
}

#[cfg(not(feature = "poppler"))]
fn pdf_renderer() -> Option<Box<dyn PdfRenderer>> {
    None
}

#[derive(Clone)]
pub struct App {
    inner: Rc<Inner>,
}

struct Inner {
    gtk_app: adw::Application,
    presentation: Presentation,
    store: Rc<Store>,
    input: Rc<InputSettings>,
    secrets: Arc<dyn SecretStore>,
    cache: Arc<DiskCache>,
    sync_activity: Arc<SyncActivity>,
    pdf: Option<Box<dyn PdfRenderer>>,
    library: RefCell<Option<Controller<LibraryWindow>>>,
    readers: RefCell<Vec<Controller<ReaderWindow>>>,
    preferences: RefCell<Option<Controller<Preferences>>>,
}

impl fmt::Debug for App {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("App")
            .field("presentation", &self.inner.presentation)
            .field("readers", &self.inner.readers.borrow().len())
            .finish_non_exhaustive()
    }
}

impl App {
    #[must_use]
    pub fn new(
        gtk_app: &adw::Application,
        presentation: Presentation,
        store: Store,
        input: InputSettings,
        secrets: Arc<dyn SecretStore>,
        cache: Arc<DiskCache>,
    ) -> Self {
        // Components look the application up through relm4's global.
        let _: RelmApp<()> = RelmApp::from_app(gtk_app.clone());
        let app = Self {
            inner: Rc::new(Inner {
                gtk_app: gtk_app.clone(),
                presentation,
                store: Rc::new(store),
                input: Rc::new(input),
                secrets,
                cache,
                sync_activity: Arc::default(),
                pdf: pdf_renderer(),
                library: RefCell::new(None),
                readers: RefCell::new(Vec::new()),
                preferences: RefCell::new(None),
            }),
        };
        app.install_actions();
        install_style(gtk_app);
        app
    }

    /// Opens what a command line asks for: its books, or the library when it names none.
    /// Relative paths are resolved against `cwd`, the directory of the invoking process.
    ///
    /// # Errors
    ///
    /// Returns the failures of the paths that could not be opened; the others
    /// are opened regardless.
    pub fn dispatch(&self, cli: &Cli, cwd: &Path) -> Result<(), Vec<OpenFailure>> {
        if cli.paths.is_empty() {
            self.show_library();
            return Ok(());
        }
        let start_page = cli.page.map(|page| page.get() as usize - 1);
        let failures: Vec<OpenFailure> = cli
            .paths
            .iter()
            .filter_map(|path| {
                self.open_reader(&cwd.join(path), start_page, cli.fullscreen)
                    .err()
            })
            .collect();
        if failures.is_empty() {
            Ok(())
        } else {
            Err(failures)
        }
    }

    /// Opens a local file or directory in a reader window.
    ///
    /// # Errors
    ///
    /// Fails when the path is not a book the viewer can read.
    pub fn open_local(&self, path: &Path) -> Result<(), OpenFailure> {
        self.open_reader(path, None, false)
    }

    pub fn show_library(&self) {
        let mut library = self.inner.library.borrow_mut();
        let controller = library.get_or_insert_with(|| {
            let init = LibraryInit {
                store: Rc::clone(&self.inner.store),
                secrets: Arc::clone(&self.inner.secrets),
                cache: Arc::clone(&self.inner.cache),
                sync_activity: Arc::clone(&self.inner.sync_activity),
            };
            let inner = Rc::downgrade(&self.inner);
            let controller =
                LibraryWindow::builder()
                    .launch(init)
                    .connect_receiver(move |_, output| {
                        let Some(inner) = inner.upgrade() else {
                            return;
                        };
                        let app = App { inner };
                        match output {
                            LibraryOutput::OpenBook(open) => app.open_remote(*open),
                            LibraryOutput::NoNextBook(book) => {
                                let key = BookOrigin::Remote(book).key();
                                app.notify_reader(&key, NO_NEXT_BOOK);
                            }
                        }
                    });
            let window = controller.widget();
            window.set_application(Some(&self.inner.gtk_app));
            let inner = Rc::downgrade(&self.inner);
            window.connect_close_request(move |_| {
                Inner::defer(&inner, |inner| drop(inner.library.take()));
                glib::Propagation::Proceed
            });
            controller
        });
        self.present(controller.widget());
    }

    #[must_use]
    pub fn is_library_open(&self) -> bool {
        self.inner.library.borrow().is_some()
    }

    /// Runs `inspect` on the library window, if it is open.
    pub fn with_library<R>(
        &self,
        inspect: impl FnOnce(&Controller<LibraryWindow>) -> R,
    ) -> Option<R> {
        self.inner.library.borrow().as_ref().map(inspect)
    }

    /// Opens the preferences over the active window, moving them there if
    /// they are open elsewhere.
    pub fn show_preferences(&self) {
        let visible = self.inner.presentation == Presentation::Visible;
        let mut preferences = self.inner.preferences.borrow_mut();
        // A dialog on screen cannot be presented again.
        if visible && let Some(open) = preferences.take() {
            open.widget().force_close();
        }
        let controller = preferences.get_or_insert_with(|| {
            let inner = Rc::downgrade(&self.inner);
            let controller = Preferences::builder()
                .launch(PreferencesInit {
                    store: Rc::clone(&self.inner.store),
                })
                .connect_receiver(move |_, output| {
                    let Some(inner) = inner.upgrade() else {
                        return;
                    };
                    match output {
                        PreferencesOutput::EpubChanged(settings) => {
                            App { inner }.share_epub_settings(&settings, None);
                        }
                    }
                });
            let inner = Rc::downgrade(&self.inner);
            controller.widget().connect_closed(move |closed| {
                let closed = closed.clone();
                Inner::defer(&inner, move |inner| {
                    // The dialog may have been replaced since it closed.
                    let mut preferences = inner.preferences.borrow_mut();
                    if preferences
                        .as_ref()
                        .is_some_and(|open| *open.widget() == closed)
                    {
                        drop(preferences.take());
                    }
                });
            });
            controller
        });
        if visible {
            let parent = self.inner.gtk_app.active_window();
            controller.widget().present(parent.as_ref());
        }
    }

    /// Runs `inspect` on the preferences, if they are open.
    pub fn with_preferences<R>(
        &self,
        inspect: impl FnOnce(&Controller<Preferences>) -> R,
    ) -> Option<R> {
        self.inner.preferences.borrow().as_ref().map(inspect)
    }

    /// Tells the open readers but the one of `changed_in`, and the
    /// preferences, that the EPUB settings are now `settings`.
    fn share_epub_settings(&self, settings: &EpubSettings, changed_in: Option<&BookKey>) {
        self.with_readers(|readers| {
            let others = readers.iter().filter(|reader| {
                changed_in.is_none_or(|key| reader.model().origin().key() != *key)
            });
            for reader in others {
                reader.emit(ReaderInput::ApplyEpubSettings(settings.clone()));
            }
        });
        if changed_in.is_some() {
            self.with_preferences(|preferences| {
                preferences.emit(PreferencesInput::EpubChanged(settings.clone()));
            });
        }
    }

    /// Runs `inspect` over the open reader windows, oldest first.
    pub fn with_readers<R>(&self, inspect: impl FnOnce(&[Controller<ReaderWindow>]) -> R) -> R {
        inspect(&self.inner.readers.borrow())
    }

    /// Opens `path` in a reader window, or raises the window already reading it.
    fn open_reader(
        &self,
        path: &Path,
        start_page: Option<usize>,
        fullscreen: bool,
    ) -> Result<(), OpenFailure> {
        let target = LocalTarget::resolve(path)?;
        let origin = BookOrigin::Local(target.clone());
        if self.raise_reader(&origin) {
            return Ok(());
        }
        let book = OpenBook::open_local(&target, self.inner.pdf.as_deref())?;
        self.launch_reader(ReaderInit {
            origin,
            book,
            store: Rc::clone(&self.inner.store),
            input: Rc::clone(&self.inner.input),
            presentation: self.inner.presentation,
            start_page,
            server_page: None,
            server_epub: None,
            sync: None,
            fullscreen,
        });
        Ok(())
    }

    /// Opens a book of a server's catalog in a reader window, or raises the
    /// window already reading it.
    pub fn open_remote(&self, open: RemoteOpen) {
        let origin = BookOrigin::Remote(open.book);
        let replaced = open.replaces.map(|book| BookOrigin::Remote(book).key());
        if self.raise_reader(&origin) {
            return;
        }
        let replaced = replaced.and_then(|key| self.reader_window(&key));
        let activity = &self.inner.sync_activity;
        self.launch_reader(ReaderInit {
            origin,
            book: open.content,
            store: Rc::clone(&self.inner.store),
            input: Rc::clone(&self.inner.input),
            presentation: self.inner.presentation,
            start_page: None,
            server_page: open.server_page,
            server_epub: open.server_epub,
            sync: open
                .sync
                .map(|sync| ProgressPusher::new(sync, Arc::clone(activity))),
            fullscreen: replaced
                .as_ref()
                .is_some_and(|window| window.is_fullscreen()),
        });
        if let Some(window) = replaced {
            close_window(&window);
        }
    }

    /// Waits until the progress on its way to servers has arrived, for
    /// `limit` at most. Returns whether all of it arrived.
    pub fn wait_for_sync(&self, limit: Duration) -> bool {
        self.inner.sync_activity.wait_idle(limit)
    }

    fn reader_window(&self, key: &BookKey) -> Option<adw::ApplicationWindow> {
        self.with_readers(|readers| {
            let reader = readers
                .iter()
                .find(|reader| reader.model().origin().key() == *key);
            reader.map(|reader| reader.widget().clone())
        })
    }

    /// Shows `notice` in the window that reads the book saved under `key`.
    fn notify_reader(&self, key: &BookKey, notice: &str) {
        self.with_readers(|readers| {
            let reader = readers
                .iter()
                .find(|reader| reader.model().origin().key() == *key);
            if let Some(reader) = reader {
                reader.emit(ReaderInput::Notice(notice.to_owned()));
            }
        });
    }

    /// Opens the book that follows the one of `origin` in place of its window.
    fn open_next_book(&self, origin: &BookOrigin) {
        match origin {
            BookOrigin::Local(target) => {
                let key = origin.key();
                let Some(next) = local::next_book(target) else {
                    self.notify_reader(&key, NO_NEXT_BOOK);
                    return;
                };
                let current = self.reader_window(&key);
                let fullscreen = current
                    .as_ref()
                    .is_some_and(|window| window.is_fullscreen());
                match self.open_reader(&next, None, fullscreen) {
                    Ok(()) => {
                        if let Some(window) = current {
                            close_window(&window);
                        }
                    }
                    Err(failure) => {
                        tracing::warn!(%failure, "cannot open the next book");
                        let notice = format!("次の本を開けませんでした: {failure}");
                        self.notify_reader(&key, &notice);
                    }
                }
            }
            BookOrigin::Remote(book) => {
                let asked = self.with_library(|library| {
                    library.emit(LibraryInput::OpenAfter(book.clone()));
                });
                if asked.is_none() {
                    self.notify_reader(&origin.key(), NO_NEXT_BOOK);
                }
            }
        }
    }

    /// Raises the window that reads the book of `origin`, if there is one.
    fn raise_reader(&self, origin: &BookOrigin) -> bool {
        let window = self.reader_window(&origin.key());
        if let Some(window) = &window {
            self.present(window);
        }
        window.is_some()
    }

    fn launch_reader(&self, init: ReaderInit) {
        let origin_kind = init.origin.clone();
        let (origin, inner) = (init.origin.clone(), Rc::downgrade(&self.inner));
        let controller = ReaderWindow::builder()
            .launch(init)
            .connect_receiver(move |_, output| {
                let Some(inner) = inner.upgrade() else {
                    return;
                };
                let app = App { inner };
                match output {
                    ReaderOutput::NextBook => app.open_next_book(&origin),
                    ReaderOutput::EpubSettingsChanged(settings) => {
                        app.share_epub_settings(&settings, Some(&origin.key()));
                    }
                }
            });
        let window = controller.widget().clone();
        window.set_application(Some(&self.inner.gtk_app));
        let inner = Rc::downgrade(&self.inner);
        let remote = matches!(origin_kind, BookOrigin::Remote(_));
        window.connect_close_request(move |window| {
            let window = window.clone();
            Inner::defer(&inner, move |inner| {
                inner
                    .readers
                    .borrow_mut()
                    .retain(|reader| *reader.widget() != window);
                if remote && let Some(library) = inner.library.borrow().as_ref() {
                    library.emit(LibraryInput::RefreshProgress);
                }
            });
            glib::Propagation::Proceed
        });
        self.inner.readers.borrow_mut().push(controller);
        self.present(&window);
    }

    fn present(&self, window: &adw::ApplicationWindow) {
        if self.inner.presentation == Presentation::Visible {
            window.present();
        }
    }

    fn handle_command_line(&self, command_line: &gio::ApplicationCommandLine) -> glib::ExitCode {
        let cli = match Cli::try_parse_from(command_line.arguments()) {
            Ok(cli) => cli,
            Err(error) => {
                command_line.printerr_literal(&error.to_string());
                return glib::ExitCode::FAILURE;
            }
        };
        let cwd = command_line.cwd().unwrap_or_default();
        match self.dispatch(&cli, &cwd) {
            Ok(()) => glib::ExitCode::SUCCESS,
            Err(failures) => {
                for failure in failures {
                    command_line.printerr_literal(&format!("bookwall-viewer: {failure}\n"));
                }
                glib::ExitCode::FAILURE
            }
        }
    }

    fn install_actions(&self) {
        let gtk_app = &self.inner.gtk_app;
        let open_file = self.chooser_action("open-file", |dialog, parent, done| {
            dialog.open(parent, gio::Cancellable::NONE, done);
        });
        let open_folder = self.chooser_action("open-folder", |dialog, parent, done| {
            dialog.select_folder(parent, gio::Cancellable::NONE, done);
        });
        let show_library = gio::ActionEntry::builder("show-library")
            .activate({
                let inner = Rc::downgrade(&self.inner);
                move |_: &adw::Application, _, _| {
                    if let Some(inner) = inner.upgrade() {
                        App { inner }.show_library();
                    }
                }
            })
            .build();
        let show_shortcuts = gio::ActionEntry::builder("show-shortcuts")
            .activate(|gtk_app: &adw::Application, _, _| {
                if let Some(window) = gtk_app.active_window() {
                    crate::shortcuts::present(gtk_app, &window);
                }
            })
            .build();
        let quit = gio::ActionEntry::builder("quit")
            .activate(|gtk_app: &adw::Application, _, _| {
                // Closing lets each window save its state first.
                for window in gtk_app.windows() {
                    window.close();
                }
                // A window with a dialog open closes the dialog instead.
                if !gtk_app.windows().is_empty() {
                    gtk_app.quit();
                }
            })
            .build();
        let preferences = gio::ActionEntry::builder("preferences")
            .activate({
                let inner = Rc::downgrade(&self.inner);
                move |_: &adw::Application, _, _| {
                    if let Some(inner) = inner.upgrade() {
                        App { inner }.show_preferences();
                    }
                }
            })
            .build();
        gtk_app.add_action_entries([
            open_file,
            open_folder,
            show_library,
            show_shortcuts,
            preferences,
            quit,
        ]);

        self.install_accels();
    }

    /// Gives the actions their shortcuts: the user's where configured, the
    /// defaults elsewhere. Actions are configured by their name without the
    /// `app.` or `win.` scope.
    fn install_accels(&self) {
        let input = &self.inner.input;
        let name_of =
            |action: &'static str| action.split_once('.').map_or(action, |(_, name)| name);
        for (action, defaults) in DEFAULT_ACCELS {
            let keys: Vec<&str> = match input.keys_for(name_of(action)) {
                None => defaults.to_vec(),
                Some(keys) => keys
                    .iter()
                    .map(String::as_str)
                    .filter(|key| {
                        let valid = gtk::accelerator_parse(*key).is_some();
                        if !valid {
                            tracing::warn!(action = name_of(action), key, "not a key name");
                        }
                        valid
                    })
                    .collect(),
            };
            self.inner.gtk_app.set_accels_for_action(action, &keys);
        }
        for name in input.configured_actions() {
            if !DEFAULT_ACCELS
                .iter()
                .any(|(action, _)| name_of(action) == name)
            {
                tracing::warn!(action = name, "no action of this name takes a shortcut");
            }
        }
    }

    /// An action that asks for a path with a file chooser and opens it in a reader.
    fn chooser_action(
        &self,
        name: &'static str,
        choose: impl Fn(&gtk::FileDialog, Option<&gtk::Window>, ChooserCallback) + 'static,
    ) -> gio::ActionEntry<adw::Application> {
        let inner = Rc::downgrade(&self.inner);
        gio::ActionEntry::builder(name)
            .activate(move |gtk_app: &adw::Application, _, _| {
                let parent = gtk_app.active_window();
                let inner = inner.clone();
                let done: ChooserCallback = Box::new(move |chosen| {
                    let (Some(inner), Some(path)) =
                        (inner.upgrade(), chosen.ok().and_then(|file| file.path()))
                    else {
                        return;
                    };
                    let app = App { inner };
                    if let Err(failure) = app.open_local(&path) {
                        app.report_open_failure(&failure);
                    }
                });
                choose(&gtk::FileDialog::new(), parent.as_ref(), done);
            })
            .build()
    }

    fn report_open_failure(&self, failure: &OpenFailure) {
        tracing::warn!(%failure, "cannot open the chosen path");
        let dialog = adw::AlertDialog::new(Some("開けませんでした"), Some(&failure.to_string()));
        dialog.add_response("close", "閉じる");
        dialog.present(self.inner.gtk_app.active_window().as_ref());
    }
}

/// Closes a window as its close button would. `gtk::Window::close` ignores
/// a window that was never put on screen.
pub(crate) fn close_window(window: &adw::ApplicationWindow) {
    if window.is_realized() {
        window.close();
        return;
    }
    let handled: bool = window.emit_by_name("close-request", &[]);
    if !handled {
        window.destroy();
    }
}

type ChooserCallback = Box<dyn FnOnce(Result<gio::File, glib::Error>)>;

impl Inner {
    /// Runs `action` once the current signal emission has returned, so a window's
    /// controller is not dropped from inside that window's own handler.
    fn defer(inner: &Weak<Self>, action: impl FnOnce(&Self) + 'static) {
        let inner = inner.clone();
        glib::idle_add_local_once(move || {
            if let Some(inner) = inner.upgrade() {
                action(&inner);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::DEFAULT_ACCELS;
    use crate::shortcuts::title_of;

    #[test]
    fn every_action_with_keys_is_in_the_list_of_shortcuts() {
        for (action, _) in DEFAULT_ACCELS {
            assert!(title_of(action).is_some(), "{action} is not listed");
        }
    }
}

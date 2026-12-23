//! Robots that drive the application the way a user would, without putting windows on screen.
#![allow(dead_code, reason = "each test binary uses its own subset")]

use std::panic::UnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use bookwall_core::config::ConfigFile;
use bookwall_core::disk_cache::DiskCache;
use bookwall_core::epub::{EpubCommand, EpubSettings};
use bookwall_core::local::LocalKind;
use bookwall_core::opds::Entry;
use bookwall_core::reader::{BookSettings, ReaderSession, Shown};
use bookwall_core::server::{MemorySecrets, SecretStore, Server, ServerId};
use bookwall_core::store::Store;
use bookwall_viewer::app::{App, Presentation};
use bookwall_viewer::cli::Cli;
use bookwall_viewer::input_settings::InputSettings;
use bookwall_viewer::library::{
    Connection, Editor, FeedState, Layout, LibraryInput, LibraryWindow, PickerState, ServerForm,
};
use bookwall_viewer::reader::{
    BookOrigin, Preferences, PreferencesInput, ReaderInput, ReaderWindow, SettingChange,
};
use clap::Parser;
use relm4::adw::prelude::*;
use relm4::gtk::{gio, glib};
use relm4::{ComponentController, adw, gtk};

/// How long an asynchronous result, such as a decoded page, may take to arrive.
const WAIT_LIMIT: Duration = Duration::from_secs(10);

pub struct AppRobot {
    app: App,
    gtk_app: adw::Application,
    secrets: Arc<MemorySecrets>,
    /// Holds what is fetched from servers for as long as the application runs.
    cache_dir: tempfile::TempDir,
}

impl AppRobot {
    /// Runs `scenario` against a fresh application that forgets its state afterwards.
    pub fn run(scenario: impl FnOnce(&AppRobot) + Send + UnwindSafe + 'static) {
        Self::launch_app(None, None, scenario);
    }

    /// Runs `scenario` against a fresh application configured by the file at `config`.
    pub fn run_with_config(
        config: &Path,
        scenario: impl FnOnce(&AppRobot) + Send + UnwindSafe + 'static,
    ) {
        Self::launch_app(None, Some(config.to_owned()), scenario);
    }

    /// Runs `scenario` against a fresh application that keeps its state in `database`.
    pub fn run_with_database(
        database: &Path,
        scenario: impl FnOnce(&AppRobot) + Send + UnwindSafe + 'static,
    ) {
        Self::launch_app(Some(database.to_owned()), None, scenario);
    }

    fn launch_app(
        database: Option<PathBuf>,
        config: Option<PathBuf>,
        scenario: impl FnOnce(&AppRobot) + Send + UnwindSafe + 'static,
    ) {
        static NEXT_ID: AtomicU32 = AtomicU32::new(0);
        gtk::test_synced(move || {
            adw::init().expect("libadwaita initializes once GTK has a display");
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            let gtk_app = adw::Application::builder()
                .application_id(format!("net.joker1007.bookwall.ViewerTest{id}"))
                .flags(gio::ApplicationFlags::NON_UNIQUE)
                .build();
            gtk_app
                .register(gio::Cancellable::NONE)
                .expect("a non-unique application registers without a session bus name");
            let store = match &database {
                Some(path) => Store::open(path).expect("the test database opens"),
                None => Store::in_memory().expect("an in-memory database opens"),
            };
            let input = config.map_or_else(InputSettings::default, |path| {
                InputSettings::load(ConfigFile::new(path))
            });
            let secrets = Arc::new(MemorySecrets::new());
            let shared: Arc<dyn SecretStore> = secrets.clone();
            let cache_dir = tempfile::TempDir::new().expect("tempdir");
            let cache = DiskCache::open(cache_dir.path(), 64 << 20).expect("a cache opens");
            let app = App::new(
                &gtk_app,
                Presentation::Hidden,
                store,
                input,
                shared,
                Arc::new(cache),
            );
            let robot = AppRobot {
                app,
                gtk_app,
                secrets,
                cache_dir,
            };
            scenario(&robot);
            for window in robot.gtk_app.windows() {
                close(&window);
            }
        });
    }

    /// Launches with `args`, as `bookwall-viewer <args>` run from `cwd` would.
    pub fn launch(&self, cwd: &Path, args: &[&str]) -> &Self {
        let result = self.try_launch(cwd, args);
        assert!(result.is_ok(), "launch {args:?} failed: {result:?}");
        self
    }

    /// Like [`Self::launch`], returning the messages of the paths that failed to open.
    pub fn try_launch(&self, cwd: &Path, args: &[&str]) -> Result<(), Vec<String>> {
        let cli = Cli::try_parse_from(std::iter::once(&"bookwall-viewer").chain(args))
            .unwrap_or_else(|error| panic!("arguments {args:?} should parse: {error}"));
        let result = self.app.dispatch(&cli, cwd);
        settle();
        result.map_err(|failures| failures.iter().map(ToString::to_string).collect())
    }

    /// The library window, which must be open.
    pub fn library(&self) -> LibraryRobot<'_> {
        assert!(self.app.is_library_open(), "the library window is open");
        LibraryRobot { app: self }
    }

    /// Waits until the password or token kept for `server` is `secret`;
    /// secrets are stored off the main thread.
    pub fn await_secret(&self, server: ServerId, secret: Option<&str>) -> &Self {
        wait_until(
            &format!("the secret of server {server} is {secret:?}"),
            || {
                let kept = self
                    .secrets
                    .secret(server)
                    .expect("memory secrets do not fail");
                kept.as_deref() == secret
            },
        );
        self
    }

    pub fn activate(&self, action: &str) -> &Self {
        self.gtk_app.activate_action(action, None);
        settle();
        self
    }

    /// Asserts the keyboard shortcuts of an action, named with its scope.
    /// The keys the list of shortcuts shows for `action`.
    pub fn listed_keys(&self, action: &str) -> Vec<String> {
        let groups = bookwall_viewer::shortcuts::current(&self.gtk_app);
        let mut shortcuts = groups.into_iter().flat_map(|group| group.shortcuts);
        let shortcut = shortcuts.find(|shortcut| shortcut.action == action);
        shortcut
            .unwrap_or_else(|| panic!("{action} is not listed"))
            .keys
    }

    pub fn assert_shortcuts(&self, action: &str, keys: &[&str]) -> &Self {
        let actual = self.gtk_app.accels_for_action(action);
        assert_eq!(actual, keys, "shortcuts of {action}");
        self
    }

    pub fn assert_library_open(&self, open: bool) -> &Self {
        assert_eq!(self.app.is_library_open(), open, "library window open");
        self
    }

    /// Waits until `count` reader windows are open.
    pub fn await_reader_count(&self, count: usize) -> &Self {
        wait_until(&format!("{count} reader windows are open"), || {
            self.app.with_readers(<[_]>::len) == count
        });
        self
    }

    /// Waits until the only reader window open reads the book called
    /// `title`: the file name of a local book.
    pub fn await_reading(&self, title: &str) -> ReaderRobot {
        wait_until(&format!("the only reader open reads {title}"), || {
            self.app.with_readers(|readers| match readers {
                [reader] => reader.model().origin().title() == title,
                _ => false,
            })
        });
        self.reader(0)
    }

    /// Waits until the progress on its way to servers has arrived.
    pub fn await_sync(&self) -> &Self {
        assert!(
            self.app.wait_for_sync(WAIT_LIMIT),
            "progress is still on its way to a server"
        );
        self
    }

    pub fn assert_reader_count(&self, count: usize) -> &Self {
        let actual = self.app.with_readers(<[_]>::len);
        assert_eq!(actual, count, "open reader windows");
        self
    }

    /// Opens the preferences, as their action does.
    pub fn preferences(&self) -> PreferencesRobot {
        self.activate("preferences");
        assert!(
            self.app.with_preferences(|_| ()).is_some(),
            "the preferences are open"
        );
        PreferencesRobot {
            app: self.app.clone(),
        }
    }

    pub fn reader(&self, index: usize) -> ReaderRobot {
        let window = self.app.with_readers(|readers| {
            let reader = readers
                .get(index)
                .unwrap_or_else(|| panic!("no reader window {index} among {}", readers.len()));
            reader.widget().clone()
        });
        ReaderRobot {
            app: self.app.clone(),
            window,
        }
    }
}

/// Drives the preferences dialog.
pub struct PreferencesRobot {
    app: App,
}

impl PreferencesRobot {
    pub fn send(&self, input: PreferencesInput) -> &Self {
        self.app
            .with_preferences(|preferences| preferences.emit(input))
            .expect("the preferences are open");
        settle();
        self
    }

    fn inspect<R>(&self, inspect: impl FnOnce(&Preferences) -> R) -> R {
        self.app
            .with_preferences(|preferences| inspect(&preferences.model()))
            .expect("the preferences are open")
    }

    pub fn book_defaults(&self) -> BookSettings {
        self.inspect(Preferences::book_defaults)
    }

    /// What the row that picks the font of EPUB text shows as picked.
    pub fn font_label(&self) -> String {
        self.app
            .with_preferences(|preferences| preferences.widgets().font_label())
            .expect("the preferences are open")
            .expect("a font is picked")
    }

    pub fn epub(&self) -> EpubSettings {
        self.inspect(|preferences| preferences.epub().clone())
    }
}

pub struct ReaderRobot {
    app: App,
    window: adw::ApplicationWindow,
}

impl ReaderRobot {
    /// Activates a window action, as its keyboard shortcut would.
    pub fn activate(&self, action: &str) -> &Self {
        ActionGroupExt::activate_action(&self.window, action, None);
        settle();
        self
    }

    pub fn change_setting(&self, change: SettingChange) -> &Self {
        self.send(ReaderInput::ChangeSetting(change))
    }

    /// Jumps to a page, counted from 0.
    pub fn go_to(&self, page: usize) -> &Self {
        self.send(ReaderInput::GoTo(page))
    }

    /// Gives the page area a size, which a window that is not on screen never gets.
    pub fn resize(&self, width: i32, height: i32) -> &Self {
        self.send(ReaderInput::ViewportResized(width, height))
    }

    /// Lays out the bars and the page in a window of the given size, and
    /// returns the height left to the page and that of the bars shown.
    pub fn lay_out(&self, width: i32, height: i32) -> (i32, i32) {
        let toolbar: adw::ToolbarView =
            find_widget(self.window.upcast_ref()).expect("the reader has bars");
        toolbar.measure(gtk::Orientation::Vertical, width);
        toolbar.allocate(width, height, -1, None);
        settle();
        let viewport = self.session(ReaderSession::viewport);
        let bars = toolbar.top_bar_height() + toolbar.bottom_bar_height();
        (viewport.height as i32, bars)
    }

    /// Sends the reader an input, as a pointer gesture or a widget would.
    pub fn send(&self, input: ReaderInput) -> &Self {
        self.app.with_readers(|readers| {
            let reader = readers
                .iter()
                .find(|reader| *reader.widget() == self.window)
                .expect("the reader window is still open");
            reader.sender().emit(input);
        });
        settle();
        self
    }

    pub fn close(&self) {
        close(&self.window);
    }

    /// Closes the window and returns its widgets.
    pub fn close_for_good(self) -> Vec<glib::WeakRef<gtk::Widget>> {
        let tree = widget_tree(&self.window);
        close(&self.window);
        tree
    }

    pub fn assert_book(&self, kind: LocalKind, path: &Path) -> &Self {
        let (actual_kind, actual_path) = self.inspect(|reader| match reader.origin() {
            BookOrigin::Local(target) => (target.kind, target.path.clone()),
            BookOrigin::Remote(book) => panic!("the book is {book:?}, not a local one"),
        });
        assert_eq!(actual_kind, kind, "kind of {}", path.display());
        let expected = path.canonicalize().expect("expected path exists");
        assert_eq!(actual_path, expected);
        self
    }

    /// Asserts that the book is the one a server's catalog calls `id`.
    pub fn assert_remote_book(&self, id: &str, title: &str) -> &Self {
        let actual = self.inspect(|reader| match reader.origin() {
            BookOrigin::Remote(book) => (book.id.clone(), book.title.clone()),
            BookOrigin::Local(target) => panic!("the book is {target:?}, not a remote one"),
        });
        assert_eq!(actual, (id.to_owned(), title.to_owned()));
        self
    }

    /// The messages shown to the user so far, oldest first.
    pub fn notices(&self) -> Vec<String> {
        self.inspect(|reader| reader.notices().to_vec())
    }

    /// Waits until `count` messages have been shown to the user and returns them.
    pub fn await_notices(&self, count: usize) -> Vec<String> {
        wait_until(&format!("{count} notices are shown"), || {
            self.notices().len() >= count
        });
        self.notices()
    }

    /// Asserts the current page, counted from 0, and the number of pages.
    pub fn assert_page(&self, page: usize, count: usize) -> &Self {
        let actual = self.session(|session| (session.current_page(), session.page_count()));
        assert_eq!(actual, (page, count), "(page, page count)");
        self
    }

    /// Asserts the book is not one that is read page by page.
    pub fn assert_no_pages(&self) -> &Self {
        assert!(
            self.inspect(|reader| reader.session().is_none()),
            "no pages"
        );
        self
    }

    pub fn assert_shown(&self, shown: Shown) -> &Self {
        assert_eq!(self.session(ReaderSession::shown), shown, "shown");
        self
    }

    pub fn assert_settings(&self, settings: BookSettings) -> &Self {
        assert_eq!(self.session(ReaderSession::settings), settings, "settings");
        self
    }

    pub fn assert_zoomed(&self, zoomed: bool) -> &Self {
        assert_eq!(self.session(ReaderSession::is_zoomed), zoomed, "zoomed");
        self
    }

    pub fn assert_menu_visible(&self, visible: bool) -> &Self {
        let actual = self.inspect(ReaderWindow::is_menu_visible);
        assert_eq!(actual, visible, "menu visible");
        self
    }

    /// Waits until the current page is loaded and its image is `width` pixels wide.
    pub fn await_displayed_width(&self, width: i32) -> &Self {
        let shown = || {
            self.inspect(|reader| {
                let page = reader.session()?.current_page();
                reader.page_size(page).map(|(width, _)| width)
            })
        };
        wait_until(&format!("a page {width} px wide is displayed"), || {
            shown() == Some(width)
        });
        self
    }

    /// Waits until exactly `pages` are drawn, in any order.
    pub fn await_drawn_pages(&self, pages: &[usize]) -> &Self {
        let drawn = || {
            let mut drawn: Vec<usize> = self
                .inspect(ReaderWindow::displayed)
                .iter()
                .map(|placement| placement.page)
                .collect();
            drawn.sort_unstable();
            drawn
        };
        wait_until(&format!("pages {pages:?} are drawn"), || drawn() == pages);
        self
    }

    /// The commands an EPUB reader has sent to its page so far.
    pub fn epub_commands(&self) -> Vec<EpubCommand> {
        self.inspect(|reader| reader.epub().expect("the book is an EPUB").sent_commands())
    }

    /// Asserts how far through an EPUB the reader is, in percent.
    pub fn assert_epub_percent(&self, percent: u32) -> &Self {
        let fraction = self.inspect(|reader| {
            let epub = reader.epub().expect("the book is an EPUB");
            epub.session().fraction()
        });
        assert_eq!((fraction * 100.0).round() as u32, percent, "percent read");
        self
    }

    pub fn assert_epub_settings(&self, settings: EpubSettings) -> &Self {
        let actual = self.inspect(|reader| {
            let epub = reader.epub().expect("the book is an EPUB");
            epub.session().settings().clone()
        });
        assert_eq!(actual, settings, "EPUB settings");
        self
    }

    /// Asserts the titles of the table of contents, each with its nesting depth.
    /// Waits until the text selected in the book is as `expected` says.
    pub fn await_selected_text(&self, expected: impl Fn(Option<&str>) -> bool) -> &Self {
        wait_until("the expected text is selected", || {
            self.inspect(|reader| expected(reader.selected_text()))
        });
        self
    }

    pub fn assert_toc_visible(&self, visible: bool) -> &Self {
        let actual = self.inspect(ReaderWindow::is_toc_visible);
        assert_eq!(actual, visible, "table of contents shown");
        self
    }

    pub fn assert_toc(&self, entries: &[(&str, usize)]) -> &Self {
        let actual: Vec<(String, usize)> = self.inspect(|reader| {
            let toc = reader.toc().iter();
            toc.map(|entry| (entry.title.clone(), entry.depth))
                .collect()
        });
        let actual: Vec<(&str, usize)> = actual
            .iter()
            .map(|(title, depth)| (title.as_str(), *depth))
            .collect();
        assert_eq!(actual, entries, "table of contents");
        self
    }

    /// Waits until the current page is loaded and returns its pixel size.
    pub fn await_page_size(&self) -> (i32, i32) {
        let size = || {
            self.inspect(|reader| {
                let page = reader.session()?.current_page();
                reader.page_size(page)
            })
        };
        wait_until("the current page is loaded", || size().is_some());
        size().expect("the page was just loaded")
    }

    pub fn assert_thumbnail_grid_visible(&self, visible: bool) -> &Self {
        let actual = self.inspect(ReaderWindow::is_thumbnail_grid_visible);
        assert_eq!(actual, visible, "thumbnail grid visible");
        self
    }

    /// Asserts which page the slider's preview shows, counted from 0.
    pub fn assert_scrub_preview(&self, page: Option<usize>) -> &Self {
        let actual = self.inspect(ReaderWindow::scrub_preview);
        assert_eq!(actual, page, "scrub preview");
        self
    }

    /// Waits until the slider's preview has gone away.
    pub fn await_scrub_preview_hidden(&self) -> &Self {
        wait_until("the scrub preview is hidden", || {
            self.inspect(|reader| reader.scrub_preview().is_none())
        });
        self
    }

    /// Waits for the thumbnail of a page and returns its pixel size.
    pub fn await_thumbnail(&self, page: usize) -> (i32, i32) {
        wait_until(&format!("the thumbnail of page {page} is loaded"), || {
            self.inspect(|reader| reader.thumbnail_size(page).is_some())
        });
        self.inspect(|reader| reader.thumbnail_size(page))
            .expect("the thumbnail was just loaded")
    }

    /// Waits until the current page is reported as unloadable.
    pub fn await_page_error(&self) -> &Self {
        wait_until("the page error is shown", || {
            self.inspect(|reader| reader.page_error().is_some())
        });
        self
    }

    pub fn assert_fullscreen(&self, fullscreen: bool) -> &Self {
        let actual = self.inspect(ReaderWindow::is_fullscreen);
        assert_eq!(actual, fullscreen, "fullscreen");
        self
    }

    fn session<R>(&self, read: impl FnOnce(&ReaderSession) -> R) -> R {
        self.inspect(|reader| read(reader.session().expect("the book has pages")))
    }

    fn inspect<R>(&self, read: impl FnOnce(&ReaderWindow) -> R) -> R {
        self.app.with_readers(|readers| {
            let reader = readers
                .iter()
                .find(|reader| *reader.widget() == self.window)
                .expect("the reader window is still open");
            read(&reader.model())
        })
    }
}

/// Closes a window as its close button would. `gtk::Window::close` ignores
/// windows that were never realized, which hidden windows are not.
fn close(window: &impl IsA<gtk::Window>) {
    let handled: bool = window.emit_by_name("close-request", &[]);
    if !handled {
        window.destroy();
    }
    settle();
}

/// Lets queued messages, idle callbacks and view updates run to completion.
fn settle() {
    let context = glib::MainContext::default();
    while context.iteration(false) {}
}

/// Keeps the main loop running until `condition` holds.
fn wait_until(what: &str, condition: impl Fn() -> bool) {
    let deadline = Instant::now() + WAIT_LIMIT;
    let context = glib::MainContext::default();
    while !condition() {
        assert!(Instant::now() < deadline, "timed out waiting until {what}");
        if !context.iteration(false) {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

/// Drives the library window.
pub struct LibraryRobot<'a> {
    app: &'a AppRobot,
}

/// The first widget of type `W` in the tree under `widget`, `widget` included.
fn find_named<W: IsA<gtk::Widget>>(widget: &gtk::Widget, name: &str) -> Option<W> {
    if widget.widget_name() == name
        && let Ok(found) = widget.clone().downcast::<W>()
    {
        return Some(found);
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        if let Some(found) = find_named(&current, name) {
            return Some(found);
        }
        child = current.next_sibling();
    }
    None
}

fn find_widget<W: IsA<gtk::Widget>>(widget: &gtk::Widget) -> Option<W> {
    if let Some(found) = widget.downcast_ref::<W>() {
        return Some(found.clone());
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        if let Some(found) = find_widget(&current) {
            return Some(found);
        }
        child = current.next_sibling();
    }
    None
}

/// Weak references to `root` and every widget under it, popovers included.
pub fn widget_tree(root: &impl IsA<gtk::Widget>) -> Vec<glib::WeakRef<gtk::Widget>> {
    let mut tree = Vec::new();
    let mut pending = vec![root.clone().upcast::<gtk::Widget>()];
    while let Some(widget) = pending.pop() {
        let mut child = widget.first_child();
        while let Some(current) = child {
            child = current.next_sibling();
            pending.push(current);
        }
        tree.push(widget.downgrade());
    }
    tree
}

/// Waits until none of `tree` is alive, naming the types of those that stay.
pub fn await_released(tree: &[glib::WeakRef<gtk::Widget>]) {
    let deadline = Instant::now() + WAIT_LIMIT;
    let context = glib::MainContext::default();
    loop {
        let alive: Vec<gtk::Widget> = tree.iter().filter_map(glib::WeakRef::upgrade).collect();
        if alive.is_empty() {
            return;
        }
        if Instant::now() >= deadline {
            let mut types = std::collections::BTreeMap::<String, usize>::new();
            for widget in &alive {
                *types.entry(widget.type_().name().to_owned()).or_default() += 1;
            }
            panic!(
                "{} of {} widgets are still alive: {types:?}",
                alive.len(),
                tree.len()
            );
        }
        drop(alive);
        if !context.iteration(false) {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

impl LibraryRobot<'_> {
    pub fn send(&self, input: LibraryInput) -> &Self {
        self.app
            .app
            .with_library(|library| library.sender().emit(input))
            .expect("the library window is still open");
        settle();
        self
    }

    fn inspect<R>(&self, inspect: impl FnOnce(&LibraryWindow) -> R) -> R {
        self.app
            .app
            .with_library(|library| inspect(&library.model()))
            .expect("the library window is still open")
    }

    pub fn servers(&self) -> Vec<Server> {
        self.inspect(|library| library.servers().to_vec())
    }

    /// The only registered server.
    pub fn server(&self) -> Server {
        let servers = self.servers();
        assert_eq!(servers.len(), 1, "registered servers: {servers:?}");
        servers.into_iter().next().expect("one server")
    }

    /// Fills the editor in and saves it.
    pub fn save(&self, form: ServerForm) -> &Self {
        self.send(LibraryInput::SubmitServer(form))
    }

    pub fn editor_dialog(&self) -> u64 {
        let dialog = self.inspect(|library| library.editor().map(Editor::dialog));
        dialog.expect("the server editor is open")
    }

    pub fn assert_editor_open(&self, open: bool) -> &Self {
        let actual = self.inspect(|library| library.editor().is_some());
        assert_eq!(actual, open, "whether the server editor is open");
        self
    }

    /// Asserts why the editor refused to save.
    pub fn assert_editor_error(&self, error: &str) -> &Self {
        let actual = self.inspect(|library| {
            let editor = library.editor().expect("the server editor is open");
            editor.error().map(str::to_owned)
        });
        assert_eq!(actual.as_deref(), Some(error));
        self
    }

    /// Tests the connection of `form` and returns how it ended.
    pub fn test_connection(&self, form: ServerForm) -> Connection {
        self.send(LibraryInput::TestConnection(form));
        let connection = || {
            self.inspect(|library| {
                let editor = library.editor().expect("the server editor is open");
                editor.connection().clone()
            })
        };
        wait_until("the connection test ends", || {
            connection() != Connection::Testing
        });
        connection()
    }

    pub fn notices(&self) -> Vec<String> {
        self.inspect(|library| library.notices().to_vec())
    }

    /// The server whose catalog opens when the library starts.
    pub fn auto_connect(&self) -> Option<ServerId> {
        self.inspect(LibraryWindow::auto_connect)
    }

    /// How the disk cache's use is shown in the header bars.
    pub fn cache_usage(&self) -> String {
        self.inspect(LibraryWindow::cache_usage)
    }

    pub fn is_book_cached(&self, id: &str) -> bool {
        self.inspect(|library| library.is_book_cached(id))
    }

    /// Waits until the book with `id` is shown as kept in the cache.
    pub fn await_book_cached(&self, id: &str) -> &Self {
        wait_until(&format!("{id} is shown as cached"), || {
            self.is_book_cached(id)
        });
        self
    }

    /// The titles of the sections the sidebar lists.
    pub fn section_titles(&self) -> Vec<String> {
        self.inspect(|library| {
            let sections = library.sections();
            sections.into_iter().map(|section| section.title).collect()
        })
    }

    /// Waits until the sidebar lists `count` sections.
    pub fn await_sections(&self, count: usize) -> &Self {
        wait_until(&format!("the sidebar lists {count} sections"), || {
            self.inspect(|library| library.sections().len()) == count
        });
        self
    }

    /// Opens the section of the sidebar called `title`.
    pub fn open_section(&self, title: &str) -> &Self {
        let titles = self.section_titles();
        let index = titles.iter().position(|known| known == title);
        let index = index.unwrap_or_else(|| panic!("no section called {title} in {titles:?}"));
        self.send(LibraryInput::OpenSection(index))
    }

    /// The title of the section being browsed.
    pub fn current_section(&self) -> Option<String> {
        self.inspect(|library| {
            let index = library.current_section()?;
            library.sections().into_iter().nth(index).map(|s| s.title)
        })
    }

    pub fn sidebar(&self) -> bool {
        self.inspect(LibraryWindow::sidebar)
    }

    /// Opens the catalog of the only server and waits for its root feed.
    pub fn browse(&self) -> &Self {
        let server = self.server().id;
        self.send(LibraryInput::OpenServer(server)).await_feed()
    }

    /// Waits until the feed on top has arrived or failed.
    pub fn await_feed(&self) -> &Self {
        wait_until("the feed on top is no longer loading", || {
            self.inspect(|library| {
                let top = library
                    .browsing()
                    .and_then(|browsing| browsing.pages().last());
                top.is_some_and(|page| *page.state() != FeedState::Loading)
            })
        });
        self
    }

    /// Opens the entry called `title` of the feed on top.
    pub fn open(&self, title: &str) -> &Self {
        let entry = self.inspect(|library| {
            let browsing = library.browsing().expect("a catalog is open");
            let page = browsing.pages().last().expect("a feed is open");
            let entries = page.entries();
            let found = entries.iter().find(|(_, entry)| entry.title() == title);
            found.unwrap_or_else(|| panic!("no entry called {title}")).0
        });
        self.send(LibraryInput::OpenEntry(entry))
    }

    /// Waits until the book called `title` in the feed on top shows
    /// `last_read` as the page the server knows was read last.
    pub fn await_last_read(&self, title: &str, last_read: Option<usize>) -> &Self {
        wait_until(&format!("{title} was last read at {last_read:?}"), || {
            self.inspect(|library| {
                let top = library
                    .browsing()
                    .and_then(|browsing| browsing.pages().last());
                let book = top
                    .and_then(|page| page.feed())
                    .and_then(|feed| feed.books().find(|book| book.title == title).cloned());
                book.and_then(|book| book.pages)
                    .map(|pages| pages.last_read)
                    == Some(last_read)
            })
        });
        self
    }

    /// The titles of the feeds opened, the root first.
    pub fn feed_titles(&self) -> Vec<String> {
        self.inspect(|library| {
            let pages = library
                .browsing()
                .map_or(&[][..], |browsing| browsing.pages());
            pages.iter().map(|page| page.title().to_owned()).collect()
        })
    }

    /// Narrows the feed on top down to the entries holding every word of `query`.
    pub fn filter(&self, query: &str) -> &Self {
        let page = self.inspect(|library| {
            let browsing = library.browsing().expect("a catalog is open");
            browsing.pages().last().expect("a feed is open").id()
        });
        self.send(LibraryInput::SetFilter {
            page,
            query: query.to_owned(),
        })
    }

    /// Asserts the feed on top lets through the entries called `titles`, in
    /// this order, and that its grid shows as many.
    pub fn assert_shown(&self, titles: &[&str]) -> &Self {
        assert_eq!(self.matching_titles(), titles);
        assert_eq!(
            self.shown_entry_count(),
            titles.len(),
            "the cells the grid shows"
        );
        self
    }

    /// The grid of the feed on screen.
    fn grid(&self) -> gtk::GridView {
        self.app
            .app
            .with_library(|library| {
                let root = library.widget().clone().upcast::<gtk::Widget>();
                let navigation = find_widget::<adw::NavigationView>(&root)
                    .expect("the library has a navigation view");
                let page = navigation.visible_page().expect("a feed is shown");
                find_widget::<gtk::GridView>(page.upcast_ref()).expect("the feed has a grid")
            })
            .expect("the library window is still open")
    }

    /// The position in the grid on screen of the entry called `title`.
    fn grid_position(&self, title: &str) -> u32 {
        let titles = self.matching_titles();
        let position = titles.iter().position(|shown| shown == title);
        let position = position.unwrap_or_else(|| panic!("no entry called {title} in {titles:?}"));
        u32::try_from(position).expect("a grid position")
    }

    /// Selects the entries called `titles` in the grid on screen, and only them.
    pub fn select(&self, titles: &[&str]) -> &Self {
        let positions: Vec<u32> = titles
            .iter()
            .map(|title| self.grid_position(title))
            .collect();
        let selection = self
            .grid()
            .model()
            .and_downcast::<gtk::MultiSelection>()
            .expect("the grid selects many entries");
        selection.unselect_all();
        for position in positions {
            selection.select_item(position, false);
        }
        settle();
        self
    }

    /// Whether the details of the book selected are shown beside the feeds.
    pub fn details_pane(&self) -> bool {
        self.inspect(LibraryWindow::details_pane)
    }

    /// The details pane of the page on screen, while it is shown.
    fn shown_pane(&self) -> Option<(gtk::Stack, gtk::Label)> {
        self.app
            .app
            .with_library(|library| {
                let root = library.widget().clone().upcast::<gtk::Widget>();
                let navigation = find_widget::<adw::NavigationView>(&root)
                    .expect("the library has a navigation view");
                let page = navigation.visible_page().expect("a feed is shown");
                let title = find_named::<gtk::Label>(page.upcast_ref(), "book-title")?;
                let pane = title
                    .ancestor(gtk::Stack::static_type())
                    .and_downcast::<gtk::Stack>()?;
                let split = pane
                    .ancestor(adw::OverlaySplitView::static_type())
                    .and_downcast::<adw::OverlaySplitView>();
                if split.is_some_and(|split| !split.shows_sidebar()) {
                    return None;
                }
                Some((pane, title))
            })
            .expect("the library window is still open")
    }

    /// What the details pane of the page on screen shows: `empty`, `many` or
    /// `book`, or `None` while it is hidden.
    pub fn pane_state(&self) -> Option<String> {
        let (pane, _) = self.shown_pane()?;
        pane.visible_child_name().map(|name| name.to_string())
    }

    /// The title of the book whose details the page on screen shows, if any.
    pub fn pane_title(&self) -> Option<String> {
        let (pane, title) = self.shown_pane()?;
        (pane.visible_child_name().as_deref() == Some("book")).then(|| title.label().to_string())
    }

    /// The id of the book the page on top details, if it details one.
    pub fn detailed_book(&self) -> Option<String> {
        self.inspect(|library| {
            let page = library.browsing()?.pages().last()?;
            page.detail().map(|detail| detail.book.id.clone())
        })
    }

    /// The titles of the entries selected in the feed on top.
    pub fn selected_titles(&self) -> Vec<String> {
        self.inspect(|library| {
            let browsing = library.browsing().expect("a catalog is open");
            let page = browsing.pages().last().expect("a feed is open");
            let feed = page.feed().expect("a feed is loaded");
            let selected = page.selected().iter();
            selected
                .map(|&entry| feed.entries[entry].title().to_owned())
                .collect()
        })
    }

    /// Activates the entry called `title` in the grid on screen, as a double
    /// click or Enter does.
    pub fn activate(&self, title: &str) -> &Self {
        let position = self.grid_position(title);
        self.grid().emit_by_name::<()>("activate", &[&position]);
        settle();
        self
    }

    /// How many cells the grid of the feed on screen shows.
    pub fn shown_entry_count(&self) -> usize {
        self.app
            .app
            .with_library(|library| {
                let root = library.widget().clone().upcast::<gtk::Widget>();
                let navigation = find_widget::<adw::NavigationView>(&root)
                    .expect("the library has a navigation view");
                let page = navigation.visible_page().expect("a feed is shown");
                let grid =
                    find_widget::<gtk::GridView>(page.upcast_ref()).expect("the feed has a grid");
                grid.model().map_or(0, |model| model.n_items() as usize)
            })
            .expect("the library window is still open")
    }

    /// The widgets of the feed on screen, once its grid has cells.
    pub fn await_feed_tree(&self) -> Vec<glib::WeakRef<gtk::Widget>> {
        let page = || {
            self.app
                .app
                .with_library(|library| {
                    let root = library.widget().clone().upcast::<gtk::Widget>();
                    let navigation = find_widget::<adw::NavigationView>(&root)
                        .expect("the library has a navigation view");
                    navigation.visible_page().expect("a feed is shown")
                })
                .expect("the library window is still open")
        };
        wait_until("the feed on screen has cells", || {
            let grid = find_widget::<gtk::GridView>(page().upcast_ref());
            grid.and_then(|grid| grid.first_child()).is_some()
        });
        widget_tree(&page())
    }

    /// Closes the dialog over the library as its own buttons would, and
    /// returns its widgets.
    pub fn close_dialog(&self) -> Vec<glib::WeakRef<gtk::Widget>> {
        let dialog = self
            .app
            .app
            .with_library(|library| {
                let root = library.widget().clone().upcast::<gtk::Widget>();
                find_widget::<adw::Dialog>(&root)
            })
            .expect("the library window is still open")
            .or_else(|| {
                gtk::Window::list_toplevels()
                    .iter()
                    .find_map(find_widget::<adw::Dialog>)
            })
            .expect("a dialog is open");
        let tree = widget_tree(&dialog);
        dialog.close();
        settle();
        tree
    }

    /// The titles of the entries of the feed on top the filter lets through.
    pub fn matching_titles(&self) -> Vec<String> {
        self.inspect(|library| {
            let browsing = library.browsing().expect("a catalog is open");
            let page = browsing.pages().last().expect("a feed is open");
            let entries = page.matching_entries();
            entries
                .iter()
                .map(|(_, entry)| entry.title().to_owned())
                .collect()
        })
    }

    /// The titles of the entries of the feed on top, in the order shown.
    pub fn entry_titles(&self) -> Vec<String> {
        self.inspect(|library| {
            let browsing = library.browsing().expect("a catalog is open");
            let page = browsing.pages().last().expect("a feed is open");
            let entries = page.entries();
            entries
                .iter()
                .map(|(_, entry)| entry.title().to_owned())
                .collect()
        })
    }

    /// Why the feed on top could not be loaded.
    pub fn feed_failure(&self) -> Option<String> {
        self.inspect(|library| {
            let top = library
                .browsing()
                .and_then(|browsing| browsing.pages().last());
            match top.map(|page| page.state()) {
                Some(FeedState::Failed(reason)) => Some(reason.clone()),
                _ => None,
            }
        })
    }

    /// Waits for the collections a book can be added to and returns their names.
    pub fn await_collections(&self) -> Vec<String> {
        let loaded = || {
            self.inspect(|library| match library.picker()?.state() {
                PickerState::Loaded(collections) => {
                    let titles = collections
                        .iter()
                        .map(|collection| collection.title.clone());
                    Some(titles.collect::<Vec<_>>())
                }
                PickerState::Loading | PickerState::Failed(_) => None,
            })
        };
        wait_until("the collections are listed", || loaded().is_some());
        loaded().unwrap_or_default()
    }

    /// The position in its feed of the entry called `title` of the feed on top.
    pub fn entry(&self, title: &str) -> usize {
        self.inspect(|library| {
            let browsing = library.browsing().expect("a catalog is open");
            let page = browsing.pages().last().expect("a feed is open");
            let entries = page.entries();
            let found = entries.iter().find(|(_, entry)| entry.title() == title);
            found.unwrap_or_else(|| panic!("no entry called {title}")).0
        })
    }

    pub fn book_id(&self, title: &str) -> String {
        let entry = self.entry(title);
        self.inspect(|library| {
            let page = library
                .browsing()
                .and_then(|browsing| browsing.pages().last());
            let feed = page.and_then(|page| page.feed()).expect("a feed is loaded");
            match &feed.entries[entry] {
                Entry::Book(book) => book.id.clone(),
                Entry::Navigation(_) => panic!("{title} is not a book"),
            }
        })
    }

    pub fn assert_layout(&self, layout: Layout) -> &Self {
        assert_eq!(
            self.inspect(LibraryWindow::layout),
            layout,
            "catalog layout"
        );
        self
    }

    /// Asks for the cover at `url`, as a cell coming into view does, and waits for it.
    pub fn await_cover(&self, url: &str) -> &Self {
        self.send(LibraryInput::NeedCover(url.to_owned()));
        wait_until(&format!("the cover at {url} is loaded"), || {
            self.inspect(|library| library.has_cover(url))
        });
        self
    }

    /// Waits until `count` messages have been shown to the user and returns them.
    pub fn await_notices(&self, count: usize) -> Vec<String> {
        wait_until(&format!("{count} notices are shown"), || {
            self.notices().len() >= count
        });
        self.notices()
    }
}

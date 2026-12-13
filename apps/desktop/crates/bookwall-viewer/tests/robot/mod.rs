//! Robots that drive the application the way a user would, without putting windows on screen.
#![allow(dead_code, reason = "each test binary uses its own subset")]

use std::panic::UnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use bookwall_core::local::LocalKind;
use bookwall_core::reader::ReadingDirection;
use bookwall_core::store::Store;
use bookwall_viewer::app::{App, Presentation};
use bookwall_viewer::cli::Cli;
use bookwall_viewer::reader::{ReaderInput, ReaderWindow};
use clap::Parser;
use relm4::adw::prelude::*;
use relm4::gtk::{gio, glib};
use relm4::{ComponentController, adw, gtk};

/// How long an asynchronous result, such as a decoded page, may take to arrive.
const WAIT_LIMIT: Duration = Duration::from_secs(10);

pub struct AppRobot {
    app: App,
    gtk_app: adw::Application,
}

impl AppRobot {
    /// Runs `scenario` against a fresh application that forgets its state afterwards.
    pub fn run(scenario: impl FnOnce(&AppRobot) + Send + UnwindSafe + 'static) {
        Self::launch_app(None, scenario);
    }

    /// Runs `scenario` against a fresh application that keeps its state in `database`.
    pub fn run_with_database(
        database: &Path,
        scenario: impl FnOnce(&AppRobot) + Send + UnwindSafe + 'static,
    ) {
        Self::launch_app(Some(database.to_owned()), scenario);
    }

    fn launch_app(
        database: Option<PathBuf>,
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
            let robot = AppRobot {
                app: App::new(&gtk_app, Presentation::Hidden, store),
                gtk_app,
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

    pub fn activate(&self, action: &str) -> &Self {
        self.gtk_app.activate_action(action, None);
        settle();
        self
    }

    pub fn assert_library_open(&self, open: bool) -> &Self {
        assert_eq!(self.app.is_library_open(), open, "library window open");
        self
    }

    pub fn assert_reader_count(&self, count: usize) -> &Self {
        let actual = self.app.with_readers(<[_]>::len);
        assert_eq!(actual, count, "open reader windows");
        self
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

    pub fn choose_direction(&self, direction: ReadingDirection) -> &Self {
        let target = direction.as_str().to_variant();
        ActionGroupExt::activate_action(&self.window, "direction", Some(&target));
        settle();
        self
    }

    /// Jumps to a page, counted from 0.
    pub fn go_to(&self, page: usize) -> &Self {
        self.app.with_readers(|readers| {
            let reader = readers
                .iter()
                .find(|reader| *reader.widget() == self.window)
                .expect("the reader window is still open");
            reader.sender().emit(ReaderInput::GoTo(page));
        });
        settle();
        self
    }

    pub fn close(&self) {
        close(&self.window);
    }

    pub fn assert_book(&self, kind: LocalKind, path: &Path) -> &Self {
        let (actual_kind, actual_path) =
            self.inspect(|reader| (reader.target().kind, reader.target().path.clone()));
        assert_eq!(actual_kind, kind, "kind of {}", path.display());
        let expected = path.canonicalize().expect("expected path exists");
        assert_eq!(actual_path, expected);
        self
    }

    /// Asserts the current page, counted from 0, and the number of pages.
    pub fn assert_page(&self, page: usize, count: usize) -> &Self {
        let actual = self.inspect(|reader| (reader.current_page(), reader.page_count()));
        assert_eq!(actual, (Some(page), Some(count)), "(page, page count)");
        self
    }

    /// Asserts the book is not one that is read page by page.
    pub fn assert_no_pages(&self) -> &Self {
        assert_eq!(self.inspect(ReaderWindow::page_count), None, "page count");
        self
    }

    /// Waits until the page on screen is the image `width` pixels wide.
    pub fn await_displayed_width(&self, width: i32) -> &Self {
        let shown = || self.inspect(|reader| reader.displayed_size().map(|(width, _)| width));
        wait_until(&format!("a page {width} px wide is displayed"), || {
            shown() == Some(width)
        });
        self
    }

    /// Waits until the current page is reported as unloadable.
    pub fn await_page_error(&self) -> &Self {
        wait_until("the page error is shown", || {
            self.inspect(|reader| reader.page_error().is_some())
        });
        self
    }

    pub fn assert_direction(&self, direction: ReadingDirection) -> &Self {
        let actual = self.inspect(|reader| reader.settings().map(|settings| settings.direction));
        assert_eq!(actual, Some(direction), "reading direction");
        self
    }

    pub fn assert_fullscreen(&self, fullscreen: bool) -> &Self {
        let actual = self.inspect(ReaderWindow::is_fullscreen);
        assert_eq!(actual, fullscreen, "fullscreen");
        self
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

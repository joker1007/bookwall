//! Robots that drive the application the way a user would, without putting windows on screen.

use std::panic::UnwindSafe;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};

use bookwall_core::local::LocalKind;
use bookwall_viewer::app::{App, Presentation};
use bookwall_viewer::cli::Cli;
use clap::Parser;
use relm4::adw::prelude::*;
use relm4::gtk::{gio, glib};
use relm4::{ComponentController, adw, gtk};

pub struct AppRobot {
    app: App,
    gtk_app: adw::Application,
}

impl AppRobot {
    /// Runs `scenario` against a fresh application on the GTK test thread.
    pub fn run(scenario: impl FnOnce(&AppRobot) + Send + UnwindSafe + 'static) {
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
            let robot = AppRobot {
                app: App::new(&gtk_app, Presentation::Hidden),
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
        result.map_err(|errors| errors.iter().map(ToString::to_string).collect())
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
    pub fn activate(&self, action: &str) -> &Self {
        ActionGroupExt::activate_action(&self.window, action, None);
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

    pub fn assert_start_entry(&self, name: Option<&str>) -> &Self {
        let actual = self.inspect(|reader| reader.target().start_entry.clone());
        assert_eq!(actual.as_deref(), name.map(AsRef::as_ref), "start entry");
        self
    }

    pub fn assert_start_page(&self, page: Option<u32>) -> &Self {
        let actual = self.inspect(|reader| reader.start_page().map(u32::from));
        assert_eq!(actual, page, "start page");
        self
    }

    pub fn assert_fullscreen(&self, fullscreen: bool) -> &Self {
        let actual = self.inspect(bookwall_viewer::reader::ReaderWindow::is_fullscreen);
        assert_eq!(actual, fullscreen, "fullscreen");
        self
    }

    fn inspect<R>(&self, read: impl FnOnce(&bookwall_viewer::reader::ReaderWindow) -> R) -> R {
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

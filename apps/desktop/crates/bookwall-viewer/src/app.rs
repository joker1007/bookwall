//! The application object: owns the windows and routes open requests to them.

use std::cell::RefCell;
use std::fmt;
use std::path::Path;
use std::rc::{Rc, Weak};

use bookwall_core::dirs::{AppDirs, PlatformDirs};
use bookwall_core::local::{LocalBook, LocalTarget, ResolveError};
use bookwall_core::source::OpenError;
use bookwall_core::store::Store;
use clap::Parser;
use relm4::adw::prelude::*;
use relm4::gtk::{gio, glib};
use relm4::{Component, ComponentController, Controller, RelmApp, adw, gtk};

use crate::cli::Cli;
use crate::library::LibraryWindow;
use crate::reader::{ReaderInit, ReaderWindow};

pub const APP_ID: &str = "net.joker1007.bookwall.Viewer";

const DATABASE_FILE: &str = "bookwall.db";

/// Whether windows are put on screen. Tests drive hidden windows.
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
    let app = App::new(&gtk_app, Presentation::Visible, open_store());
    gtk_app.connect_command_line(move |_, command_line| app.handle_command_line(command_line));
    gtk_app.run()
}

/// Opens the user's database, falling back to one that lasts for this run
/// so the viewer still works when the data directory is unusable.
fn open_store() -> Store {
    let persistent = PlatformDirs::new().and_then(|dirs| {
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

#[derive(Clone)]
pub struct App {
    inner: Rc<Inner>,
}

struct Inner {
    gtk_app: adw::Application,
    presentation: Presentation,
    store: Rc<Store>,
    library: RefCell<Option<Controller<LibraryWindow>>>,
    readers: RefCell<Vec<Controller<ReaderWindow>>>,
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
    pub fn new(gtk_app: &adw::Application, presentation: Presentation, store: Store) -> Self {
        // Components look the application up through relm4's global.
        let _: RelmApp<()> = RelmApp::from_app(gtk_app.clone());
        let app = Self {
            inner: Rc::new(Inner {
                gtk_app: gtk_app.clone(),
                presentation,
                store: Rc::new(store),
                library: RefCell::new(None),
                readers: RefCell::new(Vec::new()),
            }),
        };
        app.install_actions();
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
            let controller = LibraryWindow::builder().launch(()).detach();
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
        let already_open = self.with_readers(|readers| {
            readers
                .iter()
                .find(|reader| reader.model().target().path == target.path)
                .map(|reader| reader.widget().clone())
        });
        if let Some(window) = already_open {
            self.present(&window);
            return Ok(());
        }

        let book = LocalBook::open(&target)?;
        let init = ReaderInit {
            target,
            book,
            store: Rc::clone(&self.inner.store),
            start_page,
            fullscreen,
        };
        let controller = ReaderWindow::builder().launch(init).detach();
        let window = controller.widget().clone();
        window.set_application(Some(&self.inner.gtk_app));
        let inner = Rc::downgrade(&self.inner);
        window.connect_close_request(move |window| {
            let window = window.clone();
            Inner::defer(&inner, move |inner| {
                inner
                    .readers
                    .borrow_mut()
                    .retain(|reader| *reader.widget() != window);
            });
            glib::Propagation::Proceed
        });
        self.inner.readers.borrow_mut().push(controller);
        self.present(&window);
        Ok(())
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
        let quit = gio::ActionEntry::builder("quit")
            .activate(|gtk_app: &adw::Application, _, _| {
                for window in gtk_app.windows() {
                    window.close();
                }
            })
            .build();
        gtk_app.add_action_entries([open_file, open_folder, show_library, quit]);

        let accels: [(&str, &[&str]); 11] = [
            ("app.open-file", &["<Control>o"]),
            ("app.open-folder", &["<Control><Shift>o"]),
            ("app.quit", &["<Control>q"]),
            ("window.close", &["<Control>w"]),
            ("win.toggle-fullscreen", &["F11", "f"]),
            ("win.next-page", &["space", "Page_Down", "Down"]),
            ("win.previous-page", &["BackSpace", "Page_Up", "Up"]),
            ("win.go-left", &["Left"]),
            ("win.go-right", &["Right"]),
            ("win.first-page", &["Home"]),
            ("win.last-page", &["End"]),
        ];
        for (action, keys) in accels {
            gtk_app.set_accels_for_action(action, keys);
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

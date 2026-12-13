use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bookwall_core::cache::PageCache;
use bookwall_core::local::{LocalBook, LocalKind, LocalTarget};
use bookwall_core::page::{PageImage, PixelFormat};
use bookwall_core::reader::{
    BookSettings, NavAction, ReaderSession, ReadingDirection, Side, prefetch_order,
};
use bookwall_core::source::PageSource;
use bookwall_core::store::{BookKey, SavedReaderState, Store};
use relm4::adw::prelude::*;
use relm4::gtk::{self, gdk, gio, glib};
use relm4::{Component, ComponentParts, ComponentSender, adw};

use super::page_view::PageView;
use super::progress::ProgressSaver;

/// Pages decoded ahead of and behind the current one.
const PREFETCH_AHEAD: usize = 4;
const PREFETCH_BEHIND: usize = 1;
/// Memory spent on decoded pages per reader window, in bytes. A page costs
/// width x height x 3 or 4, so this holds the prefetch window of ordinary scans.
const PAGE_CACHE_BUDGET: usize = 512 * 1024 * 1024;

/// What a reader window is opened with.
#[derive(Debug)]
pub struct ReaderInit {
    pub target: LocalTarget,
    pub book: LocalBook,
    pub store: Rc<Store>,
    /// Page to start on, counted from 0; overrides the saved position.
    pub start_page: Option<usize>,
    pub fullscreen: bool,
}

#[derive(Debug)]
pub struct ReaderWindow {
    target: LocalTarget,
    fullscreen: bool,
    pages: Option<Pages>,
}

/// The state of an image-based book being read.
struct Pages {
    source: Arc<dyn PageSource>,
    session: ReaderSession,
    cache: PageCache<usize, gdk::Texture>,
    /// Pages being loaded by a worker.
    pending: HashSet<usize>,
    /// Pages that could not be loaded, with the reason.
    failed: HashMap<usize, String>,
    /// The current page, shared with workers so they can skip stale requests.
    focus: Arc<AtomicUsize>,
    /// The texture of the current page, once it is loaded.
    displayed: Option<gdk::Texture>,
    saver: Rc<ProgressSaver>,
}

impl std::fmt::Debug for Pages {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pages")
            .field("session", &self.session)
            .field("pending", &self.pending)
            .finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub enum ReaderInput {
    Navigate(NavAction),
    /// An arrow key or a click on one side of the page.
    Side(Side),
    /// Jump to a page, counted from 0.
    GoTo(usize),
    SetDirection(ReadingDirection),
    ToggleFullscreen,
    /// The window manager changed the fullscreen state.
    FullscreenChanged(bool),
}

/// The result of loading a page on a worker thread.
#[derive(Debug)]
pub struct PageLoaded {
    index: usize,
    outcome: LoadOutcome,
}

#[derive(Debug)]
enum LoadOutcome {
    Loaded(PageImage),
    Failed(String),
    /// The reader had moved away before the page was decoded.
    Skipped,
}

#[derive(Debug)]
pub struct ReaderWidgets {
    window: adw::ApplicationWindow,
    toolbar: adw::ToolbarView,
    title: adw::WindowTitle,
    page_view: Option<PageView>,
    error: gtk::Label,
}

impl ReaderWindow {
    #[must_use]
    pub fn target(&self) -> &LocalTarget {
        &self.target
    }

    #[must_use]
    pub fn is_fullscreen(&self) -> bool {
        self.fullscreen
    }

    /// The current page counted from 0, for a book that is read page by page.
    #[must_use]
    pub fn current_page(&self) -> Option<usize> {
        self.pages
            .as_ref()
            .map(|pages| pages.session.current_page())
    }

    #[must_use]
    pub fn page_count(&self) -> Option<usize> {
        self.pages.as_ref().map(|pages| pages.session.page_count())
    }

    #[must_use]
    pub fn settings(&self) -> Option<BookSettings> {
        self.pages.as_ref().map(|pages| pages.session.settings())
    }

    /// Pixel size of the page on screen, once it is loaded.
    #[must_use]
    pub fn displayed_size(&self) -> Option<(i32, i32)> {
        let texture = self.pages.as_ref()?.displayed.as_ref()?;
        Some((texture.width(), texture.height()))
    }

    /// Why the current page cannot be shown, if loading it failed.
    #[must_use]
    pub fn page_error(&self) -> Option<&str> {
        let pages = self.pages.as_ref()?;
        pages
            .failed
            .get(&pages.session.current_page())
            .map(String::as_str)
    }
}

impl Component for ReaderWindow {
    type CommandOutput = PageLoaded;
    type Init = ReaderInit;
    type Input = ReaderInput;
    type Output = ();
    type Root = adw::ApplicationWindow;
    type Widgets = ReaderWidgets;

    fn init_root() -> Self::Root {
        adw::ApplicationWindow::builder()
            .default_width(1000)
            .default_height(800)
            .build()
    }

    fn init(
        init: Self::Init,
        window: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let name = init
            .target
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        window.set_title(Some(&name));
        let title = adw::WindowTitle::new(&name, "");
        let header = adw::HeaderBar::builder().title_widget(&title).build();
        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&header);
        window.set_content(Some(&toolbar));

        let error = gtk::Label::builder()
            .visible(false)
            .wrap(true)
            .css_classes(["title-3", "osd"])
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .build();

        let (pages, page_view) = match init.book {
            LocalBook::Pages { source, start_page } => {
                let key = BookKey::local(&init.target.path);
                let saved = init.store.reader_state(&key).unwrap_or_else(|error| {
                    tracing::warn!(%error, "cannot read the saved reader state");
                    None
                });
                let start = init
                    .start_page
                    .or(start_page)
                    .or(saved.map(|saved| saved.current_page))
                    .unwrap_or(0);
                let settings = saved.map(|saved| saved.settings).unwrap_or_default();
                let session = ReaderSession::new(source.page_count(), start, settings);
                let saver = ProgressSaver::new(init.store, key);
                window.connect_close_request({
                    let saver = saver.clone();
                    move |_| {
                        saver.flush();
                        glib::Propagation::Proceed
                    }
                });

                let page_view = PageView::default();
                install_pointer_input(&page_view, &sender);
                let overlay = gtk::Overlay::builder().child(&page_view).build();
                overlay.add_overlay(&error);
                toolbar.set_content(Some(&overlay));
                header.pack_end(&settings_menu());

                let pages = Pages {
                    focus: Arc::new(AtomicUsize::new(session.current_page())),
                    source,
                    session,
                    cache: PageCache::new(PAGE_CACHE_BUDGET),
                    pending: HashSet::new(),
                    failed: HashMap::new(),
                    displayed: None,
                    saver,
                };
                (Some(pages), Some(page_view))
            }
            LocalBook::Pdf(_) | LocalBook::Epub(_) => {
                let placeholder = adw::StatusPage::builder()
                    .title(&name)
                    .description(format!(
                        "{} にはまだ対応していません",
                        kind_label(init.target.kind)
                    ))
                    .build();
                toolbar.set_content(Some(&placeholder));
                (None, None)
            }
        };

        install_actions(&window, &sender, pages.as_ref());
        window.connect_fullscreened_notify({
            let sender = sender.clone();
            move |window| sender.input(ReaderInput::FullscreenChanged(window.is_fullscreen()))
        });

        let mut model = Self {
            target: init.target,
            fullscreen: init.fullscreen,
            pages,
        };
        if let Some(pages) = &mut model.pages {
            pages.request_pages(&sender);
        }
        let mut widgets = ReaderWidgets {
            window,
            toolbar,
            title,
            page_view,
            error,
        };
        model.update_view(&mut widgets, sender);
        ComponentParts { model, widgets }
    }

    fn update(&mut self, input: Self::Input, sender: ComponentSender<Self>, _root: &Self::Root) {
        match input {
            ReaderInput::ToggleFullscreen => self.fullscreen = !self.fullscreen,
            ReaderInput::FullscreenChanged(fullscreen) => self.fullscreen = fullscreen,
            ReaderInput::Navigate(action) => {
                self.navigate(&sender, |session| session.navigate(action))
            }
            ReaderInput::Side(side) => self.navigate(&sender, |session| {
                session.navigate(side.action(session.settings().direction))
            }),
            ReaderInput::GoTo(page) => self.navigate(&sender, |session| session.go_to(page)),
            ReaderInput::SetDirection(direction) => {
                if let Some(pages) = &mut self.pages {
                    let mut settings = pages.session.settings();
                    if settings.direction != direction {
                        settings.direction = direction;
                        pages.session.set_settings(settings);
                        pages.save();
                    }
                }
            }
        }
    }

    fn update_cmd(
        &mut self,
        loaded: Self::CommandOutput,
        sender: ComponentSender<Self>,
        _root: &Self::Root,
    ) {
        if let Some(pages) = &mut self.pages {
            pages.finish_load(loaded);
            // A page skipped while the reader was elsewhere may be wanted again.
            pages.request_pages(&sender);
        }
    }

    fn update_view(&self, widgets: &mut Self::Widgets, _sender: ComponentSender<Self>) {
        if widgets.window.is_fullscreen() != self.fullscreen {
            widgets.window.set_fullscreened(self.fullscreen);
        }
        widgets.toolbar.set_reveal_top_bars(!self.fullscreen);

        let Some(pages) = &self.pages else {
            return;
        };
        let session = &pages.session;
        widgets.title.set_subtitle(&format!(
            "{} / {}",
            session.current_page() + 1,
            session.page_count()
        ));
        if let Some(page_view) = &widgets.page_view {
            page_view.set_texture(pages.displayed.as_ref());
        }
        let error = self.page_error();
        widgets.error.set_visible(error.is_some());
        widgets.error.set_label(error.unwrap_or_default());
        widgets.window.change_action_state(
            "direction",
            &session.settings().direction.as_str().to_variant(),
        );
    }
}

impl ReaderWindow {
    fn navigate(
        &mut self,
        sender: &ComponentSender<Self>,
        movement: impl FnOnce(&mut ReaderSession) -> bool,
    ) {
        let Some(pages) = &mut self.pages else {
            return;
        };
        if movement(&mut pages.session) {
            pages
                .focus
                .store(pages.session.current_page(), Ordering::Relaxed);
            pages.save();
            pages.request_pages(sender);
        }
    }
}

impl Pages {
    /// Starts loading the pages around the current one that are not loaded
    /// yet, and shows the current one if it is.
    fn request_pages(&mut self, sender: &ComponentSender<ReaderWindow>) {
        let current = self.session.current_page();
        self.displayed = self.cache.get(&current).cloned();

        let wanted = prefetch_order(
            current,
            self.session.page_count(),
            PREFETCH_AHEAD,
            PREFETCH_BEHIND,
        );
        for index in wanted {
            let known = self.cache.contains(&index)
                || self.pending.contains(&index)
                || self.failed.contains_key(&index);
            if known {
                continue;
            }
            self.pending.insert(index);
            let source = Arc::clone(&self.source);
            let focus = Arc::clone(&self.focus);
            sender.spawn_oneshot_command(move || {
                let focus = focus.load(Ordering::Relaxed);
                let outcome = if index.abs_diff(focus) > PREFETCH_AHEAD {
                    LoadOutcome::Skipped
                } else {
                    match source.load_page(index) {
                        Ok(image) => LoadOutcome::Loaded(image),
                        Err(error) => LoadOutcome::Failed(describe(&error)),
                    }
                };
                PageLoaded { index, outcome }
            });
        }
    }

    fn finish_load(&mut self, loaded: PageLoaded) {
        let index = loaded.index;
        self.pending.remove(&index);
        match loaded.outcome {
            LoadOutcome::Loaded(image) => match texture_from(image) {
                Ok((texture, cost)) => self.cache.insert(index, texture, cost),
                Err(reason) => {
                    self.failed.insert(index, reason);
                }
            },
            LoadOutcome::Failed(reason) => {
                tracing::warn!(page = index, reason, "cannot load a page");
                self.failed.insert(index, reason);
            }
            LoadOutcome::Skipped => {}
        }
    }

    fn save(&self) {
        self.saver.schedule(SavedReaderState {
            current_page: self.session.current_page(),
            settings: self.session.settings(),
        });
    }
}

/// Wraps decoded pixels in a texture without copying them. Returns the
/// texture and the bytes it holds.
fn texture_from(image: PageImage) -> Result<(gdk::Texture, usize), String> {
    let format = match image.format {
        PixelFormat::Rgb8 => gdk::MemoryFormat::R8g8b8,
        PixelFormat::Rgba8 => gdk::MemoryFormat::R8g8b8a8,
    };
    let stride = image.stride();
    let (Ok(width), Ok(height)) = (i32::try_from(image.width), i32::try_from(image.height)) else {
        return Err(format!(
            "page is too large: {}x{}",
            image.width, image.height
        ));
    };
    let cost = image.pixels.len();
    let bytes = glib::Bytes::from_owned(image.pixels);
    let texture = gdk::MemoryTexture::new(width, height, format, &bytes, stride);
    Ok((texture.upcast(), cost))
}

/// An error and its causes on one line.
fn describe(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}

fn install_actions(
    window: &adw::ApplicationWindow,
    sender: &ComponentSender<ReaderWindow>,
    pages: Option<&Pages>,
) {
    let input_action = |name: &'static str, input: fn() -> ReaderInput| {
        let sender = sender.clone();
        gio::ActionEntry::builder(name)
            .activate(move |_: &adw::ApplicationWindow, _, _| sender.input(input()))
            .build()
    };
    window.add_action_entries([input_action("toggle-fullscreen", || {
        ReaderInput::ToggleFullscreen
    })]);
    let Some(pages) = pages else {
        return;
    };
    let direction = gio::ActionEntry::builder("direction")
        .parameter_type(Some(glib::VariantTy::STRING))
        .state(pages.session.settings().direction.as_str().to_variant())
        .activate({
            let sender = sender.clone();
            move |_: &adw::ApplicationWindow, _, parameter| {
                let direction = parameter
                    .and_then(glib::Variant::str)
                    .and_then(|name| name.parse().ok());
                if let Some(direction) = direction {
                    sender.input(ReaderInput::SetDirection(direction));
                }
            }
        })
        .build();
    window.add_action_entries([
        input_action("next-page", || ReaderInput::Navigate(NavAction::Next)),
        input_action("previous-page", || {
            ReaderInput::Navigate(NavAction::Previous)
        }),
        input_action("first-page", || ReaderInput::Navigate(NavAction::First)),
        input_action("last-page", || ReaderInput::Navigate(NavAction::Last)),
        input_action("go-left", || ReaderInput::Side(Side::Left)),
        input_action("go-right", || ReaderInput::Side(Side::Right)),
        direction,
    ]);
}

/// Clicks on the outer thirds of the page and the scroll wheel turn pages.
fn install_pointer_input(page_view: &PageView, sender: &ComponentSender<ReaderWindow>) {
    let click = gtk::GestureClick::new();
    click.connect_released({
        let sender = sender.clone();
        move |gesture, _, x, _| {
            let Some(width) = gesture.widget().map(|widget| f64::from(widget.width())) else {
                return;
            };
            if x < width / 3.0 {
                sender.input(ReaderInput::Side(Side::Left));
            } else if x > width * 2.0 / 3.0 {
                sender.input(ReaderInput::Side(Side::Right));
            }
        }
    });
    page_view.add_controller(click);

    let scroll = gtk::EventControllerScroll::new(
        gtk::EventControllerScrollFlags::VERTICAL | gtk::EventControllerScrollFlags::DISCRETE,
    );
    scroll.connect_scroll({
        let sender = sender.clone();
        move |_, _, dy| {
            let action = if dy > 0.0 {
                NavAction::Next
            } else {
                NavAction::Previous
            };
            sender.input(ReaderInput::Navigate(action));
            glib::Propagation::Stop
        }
    });
    page_view.add_controller(scroll);
}

fn settings_menu() -> gtk::MenuButton {
    let direction = gio::Menu::new();
    direction.append(Some("右から左"), Some("win.direction::RTL"));
    direction.append(Some("左から右"), Some("win.direction::LTR"));
    let menu = gio::Menu::new();
    menu.append_section(Some("読む方向"), &direction);
    gtk::MenuButton::builder()
        .icon_name("view-more-symbolic")
        .tooltip_text("リーダー設定")
        .menu_model(&menu)
        .build()
}

fn kind_label(kind: LocalKind) -> &'static str {
    match kind {
        LocalKind::ImageDir => "画像フォルダ",
        LocalKind::ImageArchive => "画像アーカイブ",
        LocalKind::Pdf => "PDF",
        LocalKind::Epub => "EPUB",
    }
}

use std::rc::Rc;
use std::time::Duration;

use bookwall_core::book::OpenBook;
use bookwall_core::epub::{EpubEvent, EpubPosition, EpubSettings};
use bookwall_core::pdf::TocEntry;
use bookwall_core::reader::{
    BookSettings, ClickZone, ClickZoneConfig, FitMode, Outcome, Placement, ReaderAction,
    ReaderSession, ReadingDirection, Side, Size, SpreadMode, StepSize,
};
use bookwall_core::store::{BookKey, Store};
use bookwall_core::sync::ProgressPusher;
use relm4::adw::prelude::*;
use relm4::gtk::{self, gdk, gio, glib};
use relm4::{Component, ComponentParts, ComponentSender, adw};

use crate::app::Presentation;
use crate::input_settings::InputSettings;

use super::epub::{EpubBook, EpubReader, EpubSettingChange, EpubWidgets};
use super::input;
use super::origin::BookOrigin;
use super::page_view::PageView;
use super::pages::{PageLoaded, Pages, TextSelected};
use super::progress::page_saver;
use super::settings_panel::SettingsPanel;
use super::thumbnail_grid::ThumbnailGrid;
use super::thumbnails::{SharedThumbnails, ThumbnailLoaded, Thumbnails};
use super::toc_panel::{TocPanel, TocRow};

/// How long the slider's page preview stays after the slider stops moving.
const SCRUB_PREVIEW_LINGER: Duration = Duration::from_millis(900);
const END_NOTICE: &str = "最後のページです。もう一度進むと次の本を開きます";

/// What a reader window is opened with.
#[derive(Debug)]
pub struct ReaderInit {
    pub origin: BookOrigin,
    pub book: OpenBook,
    pub store: Rc<Store>,
    pub input: Rc<InputSettings>,
    pub presentation: Presentation,
    /// Page to start on, counted from 0; overrides the saved position.
    pub start_page: Option<usize>,
    /// The page a server knows was read last, used when none is saved here.
    pub server_page: Option<usize>,
    /// Where a server knows an EPUB was left.
    pub server_epub: Option<EpubPosition>,
    /// Tells the book's server how far it has been read.
    pub sync: Option<ProgressPusher>,
    pub fullscreen: bool,
}

/// What a reader asks the application to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReaderOutput {
    /// Go on to the book after this one.
    NextBook,
    /// The EPUB settings, which every book shares, were changed here.
    EpubSettingsChanged(EpubSettings),
}

#[derive(Debug)]
pub struct ReaderWindow {
    origin: BookOrigin,
    fullscreen: bool,
    /// Whether the header bar and the page slider are shown over the page.
    menu_visible: bool,
    thumbnails_visible: bool,
    toc_visible: bool,
    /// The page the slider is being dragged to, while its preview is shown.
    scrub: Option<Scrub>,
    scrub_serial: u64,
    input: Rc<InputSettings>,
    toc: Vec<TocEntry>,
    pages: Option<Pages>,
    thumbnails: Option<SharedThumbnails>,
    epub: Option<EpubReader>,
    /// Whether going on past the end once more leads to the next book.
    at_end: bool,
    /// Messages to show briefly, oldest first.
    notices: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Scrub {
    page: usize,
    serial: u64,
}

/// A change to one of the book's settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingChange {
    Direction(ReadingDirection),
    SpreadMode(SpreadMode),
    FitMode(FitMode),
    WideSingle(bool),
}
impl SettingChange {
    pub(super) fn apply(self, settings: &mut BookSettings) {
        match self {
            Self::Direction(direction) => settings.direction = direction,
            Self::SpreadMode(mode) => settings.spread_mode = mode,
            Self::FitMode(mode) => settings.fit_mode = mode,
            Self::WideSingle(alone) => settings.wide_single = alone,
        }
    }
}

/// A setting that a keyboard shortcut steps through its values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingKind {
    Direction,
    SpreadMode,
    FitMode,
}
impl SettingKind {
    /// `settings` with this setting at its next value.
    fn next(self, settings: BookSettings) -> BookSettings {
        let mut changed = settings;
        match self {
            Self::Direction => {
                changed.direction = match settings.direction {
                    ReadingDirection::Rtl => ReadingDirection::Ltr,
                    ReadingDirection::Ltr => ReadingDirection::Rtl,
                };
            }
            Self::SpreadMode => {
                changed.spread_mode = match settings.spread_mode {
                    SpreadMode::Off => SpreadMode::Auto,
                    SpreadMode::Auto => SpreadMode::On,
                    SpreadMode::On => SpreadMode::Off,
                };
            }
            Self::FitMode => {
                changed.fit_mode = match settings.fit_mode {
                    FitMode::Width => FitMode::Height,
                    FitMode::Height => FitMode::Half,
                    FitMode::Half => FitMode::Width,
                };
            }
        }
        changed
    }
}

#[derive(Debug)]
pub enum ReaderInput {
    Perform(ReaderAction),
    /// An arrow key toward one side.
    Side(Side, StepSize),
    /// A click in a third of the page area.
    Click(ClickZone),
    /// Jump to a page, counted from 0.
    GoTo(usize),
    /// The page slider was moved to a page, counted from 0.
    Scrub(usize),
    /// The slider has rested since the scrub with this serial number.
    ScrubRested(u64),
    ChangeSetting(SettingChange),
    /// The EPUB reader's page reported something.
    Epub(EpubEvent),
    /// Jump to a point of an EPUB, from 0 to 1.
    Seek(f64),
    ChangeEpubSetting(EpubSettingChange),
    /// The EPUB settings were changed elsewhere, and saved there.
    ApplyEpubSettings(EpubSettings),
    /// Give the click zone on a side an action, for every window. Sides are
    /// those of left-to-right reading.
    AssignClickZone(Side, ReaderAction),
    /// Step a setting to its next value.
    CycleSetting(SettingKind),
    /// Turn spreads on, or off when two pages are shown.
    ToggleSpread,
    /// Shift spread pairing by one page.
    NudgeOffset,
    /// The page area changed size, in logical pixels.
    ViewportResized(i32, i32),
    /// Zoom by a factor, about a point of the page area or its center.
    Zoom {
        factor: f32,
        anchor: Option<(f32, f32)>,
    },
    ZoomReset,
    /// The pointer was dragged from one point of the view to another, the
    /// last step of which covered this distance. It selects text where the
    /// book has some and moves the page where it has none.
    Drag {
        from: (f32, f32),
        to: (f32, f32),
        dx: f32,
        dy: f32,
    },
    /// The page was dragged by this distance.
    Pan {
        dx: f32,
        dy: f32,
    },
    ToggleThumbnails,
    /// Show or hide the table of contents beside the book.
    ToggleToc,
    /// Put the selected text on the clipboard.
    CopySelection,
    /// An entry of the table of contents was picked, by its position.
    OpenTocEntry(usize),
    /// A page was picked in the thumbnail grid.
    SelectThumbnail(usize),
    /// Make sure the thumbnail of a page is loaded.
    RequestThumbnail(usize),
    /// Back out of the innermost temporary state.
    Escape,
    ToggleMenu,
    ToggleFullscreen,
    /// The window manager changed the fullscreen state.
    FullscreenChanged(bool),
    /// Show a message briefly.
    Notice(String),
}

/// Work finished on a worker thread.
#[derive(Debug)]
pub enum ReaderCommand {
    Page(PageLoaded),
    TextSelected(TextSelected),
    Thumbnail(ThumbnailLoaded),
}

#[derive(Debug)]
pub struct ReaderWidgets {
    window: adw::ApplicationWindow,
    toolbar: adw::ToolbarView,
    split: adw::OverlaySplitView,
    /// The table of contents of a book that is read page by page.
    toc: Option<TocPanel>,
    toasts: adw::ToastOverlay,
    /// How many of the model's notices have been shown.
    shown_notices: usize,
    title: adw::WindowTitle,
    /// The widgets of a book that is read page by page.
    pages: Option<PageWidgets>,
    epub: Option<EpubWidgets>,
}

#[derive(Debug)]
struct PageWidgets {
    page_view: PageView,
    error: gtk::Label,
    slider: gtk::Scale,
    position: gtk::Label,
    preview: ScrubPreview,
    settings: SettingsPanel,
    thumbnails: ThumbnailGrid,
}

impl ReaderWindow {
    #[must_use]
    pub fn origin(&self) -> &BookOrigin {
        &self.origin
    }

    #[must_use]
    pub fn is_fullscreen(&self) -> bool {
        self.fullscreen
    }

    /// The messages shown to the user so far, oldest first.
    #[must_use]
    pub fn notices(&self) -> &[String] {
        &self.notices
    }

    #[must_use]
    pub fn selected_text(&self) -> Option<&str> {
        self.pages.as_ref().and_then(Pages::selected_text)
    }

    #[must_use]
    pub fn is_toc_visible(&self) -> bool {
        self.toc_visible
    }

    #[must_use]
    pub fn is_menu_visible(&self) -> bool {
        self.menu_visible
    }

    #[must_use]
    pub fn is_thumbnail_grid_visible(&self) -> bool {
        self.thumbnails_visible
    }

    /// The page whose preview the slider shows, while it is being dragged.
    #[must_use]
    pub fn scrub_preview(&self) -> Option<usize> {
        self.scrub.map(|scrub| scrub.page)
    }

    #[must_use]
    pub fn toc(&self) -> &[TocEntry] {
        &self.toc
    }

    /// The reader of an EPUB.
    #[must_use]
    pub fn epub(&self) -> Option<&EpubReader> {
        self.epub.as_ref()
    }

    /// The reading state of a book that is read page by page.
    #[must_use]
    pub fn session(&self) -> Option<&ReaderSession> {
        self.pages.as_ref().map(|pages| &pages.session)
    }

    /// The pages drawn right now: those on screen that have been loaded.
    #[must_use]
    pub fn displayed(&self) -> Vec<Placement> {
        let Some(pages) = &self.pages else {
            return Vec::new();
        };
        let placed = pages.placed_pages();
        placed.into_iter().map(|page| page.placement).collect()
    }

    /// Pixel size of a page's image, once it is loaded.
    #[must_use]
    pub fn page_size(&self, page: usize) -> Option<(i32, i32)> {
        let texture = self.pages.as_ref()?.texture(page)?;
        Some((texture.width(), texture.height()))
    }

    /// Pixel size of a page's thumbnail, once it is loaded.
    #[must_use]
    pub fn thumbnail_size(&self, page: usize) -> Option<(i32, i32)> {
        let thumbnails = self.thumbnails.as_ref()?.borrow();
        let texture = thumbnails.texture(page)?;
        Some((texture.width(), texture.height()))
    }

    /// Why a page on screen cannot be shown, if loading one failed.
    #[must_use]
    pub fn page_error(&self) -> Option<&str> {
        self.pages.as_ref()?.error()
    }
}

impl Component for ReaderWindow {
    type CommandOutput = ReaderCommand;
    type Init = ReaderInit;
    type Input = ReaderInput;
    type Output = ReaderOutput;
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
        let name = init.origin.title();
        window.set_title(Some(&name));
        let (title, header, toolbar, toasts, split) = frame(&window, &name);
        input::install_window_actions(&window, &sender);

        let mut toc = Vec::new();
        let (mut epub, mut epub_widgets) = (None, None);
        let mut toc_panel = None;
        let (pages, thumbnails, page_widgets) = match init.book {
            OpenBook::Pages {
                source,
                start_page,
                toc: entries,
            } => {
                toc = entries;
                let key = init.origin.key();
                let asked = init.start_page.or(start_page);
                let session = resumed_session(
                    &init.store,
                    &key,
                    source.page_count(),
                    asked,
                    init.server_page,
                );
                let saver = page_saver(init.store, key, init.sync);
                flush_on_close(&window, {
                    let saver = saver.clone();
                    move || saver.flush()
                });
                input::install_page_actions(&window, &sender);

                let thumbnails = Thumbnails::shared(source.clone());
                let widgets = PageWidgets::new(&sender, session.page_count(), &thumbnails);
                let bars = (&toolbar, &header, &split);
                toc_panel = place_pages(&widgets, &toc, &window, bars, &sender);
                (
                    Some(Pages::new(source, session, saver)),
                    Some(thumbnails),
                    Some(widgets),
                )
            }
            OpenBook::Epub(path) => {
                let book = EpubBook {
                    key: init.origin.key(),
                    server_position: init.server_epub,
                    sync: init.sync,
                };
                let (reader, book_view) =
                    EpubReader::open(&path, book, init.store, init.presentation, &sender);
                let widgets = place_epub(
                    &book_view,
                    &reader,
                    &window,
                    (&toolbar, &header, &split),
                    &sender,
                );
                epub = Some(reader);
                epub_widgets = Some(widgets);
                (None, None, None)
            }
        };

        window.connect_fullscreened_notify({
            let sender = sender.clone();
            move |window| sender.input(ReaderInput::FullscreenChanged(window.is_fullscreen()))
        });

        let mut model = Self {
            origin: init.origin,
            fullscreen: init.fullscreen,
            menu_visible: !init.fullscreen,
            thumbnails_visible: false,
            toc_visible: false,
            scrub: None,
            scrub_serial: 0,
            input: init.input,
            toc,
            pages,
            thumbnails,
            epub,
            at_end: false,
            notices: Vec::new(),
        };
        if let Some(pages) = &mut model.pages {
            pages.request_pages(&sender);
        }
        let mut widgets = ReaderWidgets {
            window,
            toolbar,
            split,
            toc: toc_panel,
            toasts,
            shown_notices: 0,
            title,
            pages: page_widgets,
            epub: epub_widgets,
        };
        model.update_view(&mut widgets, sender);
        ComponentParts { model, widgets }
    }

    fn update(&mut self, input: Self::Input, sender: ComponentSender<Self>, _root: &Self::Root) {
        match input {
            ReaderInput::ToggleFullscreen => self.set_fullscreen(!self.fullscreen),
            ReaderInput::FullscreenChanged(fullscreen) => self.set_fullscreen(fullscreen),
            ReaderInput::ToggleMenu => self.menu_visible = !self.menu_visible,
            ReaderInput::ToggleToc => self.toc_visible = !self.toc_visible,
            ReaderInput::CopySelection => self.copy_selection(),
            ReaderInput::ToggleThumbnails => self.show_thumbnails(!self.thumbnails_visible),
            ReaderInput::AssignClickZone(side, action) => {
                let mut zones = self.input.click_zones();
                match side {
                    Side::Left => zones.left = action,
                    Side::Right => zones.right = action,
                }
                self.input.set_click_zones(zones);
            }
            ReaderInput::Escape => self.escape(),
            ReaderInput::Notice(notice) => self.notices.push(notice),
            ReaderInput::ScrubRested(serial) => {
                if self.scrub.is_some_and(|scrub| scrub.serial == serial) {
                    self.scrub = None;
                }
            }
            ReaderInput::RequestThumbnail(page) => self.request_thumbnail(page, &sender),
            ReaderInput::Scrub(page) => {
                self.scrub_serial += 1;
                let serial = self.scrub_serial;
                self.scrub = Some(Scrub { page, serial });
                self.request_thumbnail(page, &sender);
                let rested = sender.clone();
                glib::timeout_add_local_once(SCRUB_PREVIEW_LINGER, move || {
                    rested.input(ReaderInput::ScrubRested(serial));
                });
                self.update_pages(ReaderInput::GoTo(page), &sender);
            }
            ReaderInput::OpenTocEntry(index) if self.epub.is_none() => {
                if let Some(page) = self.toc.get(index).and_then(|entry| entry.page) {
                    self.update_pages(ReaderInput::GoTo(page), &sender);
                }
            }
            ReaderInput::SelectThumbnail(page) => {
                self.thumbnails_visible = false;
                self.update_pages(ReaderInput::GoTo(page), &sender);
            }
            input => {
                let (moved, past_end) = if let Some(epub) = &mut self.epub {
                    let outcome = epub.update(input, self.input.click_zones());
                    if outcome.settings_changed {
                        let settings = epub.session().settings().clone();
                        let _ = sender.output(ReaderOutput::EpubSettingsChanged(settings));
                    }
                    if outcome.toggle_menu {
                        self.menu_visible = !self.menu_visible;
                    }
                    (outcome.moved, outcome.past_end)
                } else {
                    self.update_pages(input, &sender)
                };
                if past_end && self.at_end {
                    self.at_end = false;
                    // The application outlives its windows.
                    let _ = sender.output(ReaderOutput::NextBook);
                } else if past_end {
                    self.at_end = true;
                    self.notices.push(END_NOTICE.to_owned());
                } else if moved {
                    self.at_end = false;
                }
            }
        }
    }

    fn update_cmd(
        &mut self,
        command: Self::CommandOutput,
        sender: ComponentSender<Self>,
        _root: &Self::Root,
    ) {
        match command {
            ReaderCommand::Page(loaded) => {
                if let Some(pages) = &mut self.pages {
                    pages.finish_load(loaded);
                    // A page skipped while the reader was elsewhere may be wanted
                    // again, and a page's orientation can change which pages are shown.
                    pages.request_pages(&sender);
                }
            }
            ReaderCommand::TextSelected(selected) => {
                if let Some(pages) = &mut self.pages {
                    pages.finish_selection(selected, &sender);
                }
            }
            ReaderCommand::Thumbnail(loaded) => {
                if let Some(thumbnails) = &self.thumbnails {
                    thumbnails.borrow_mut().finish(loaded, &sender);
                }
            }
        }
    }

    fn update_view(&self, widgets: &mut Self::Widgets, _sender: ComponentSender<Self>) {
        for notice in &self.notices[widgets.shown_notices..] {
            widgets.toasts.add_toast(adw::Toast::new(notice));
        }
        widgets.shown_notices = self.notices.len();

        if widgets.window.is_fullscreen() != self.fullscreen {
            widgets.window.set_fullscreened(self.fullscreen);
        }
        widgets.toolbar.set_reveal_top_bars(self.menu_visible);
        widgets.toolbar.set_reveal_bottom_bars(self.menu_visible);
        let toc = widgets.toc.as_ref();
        let toc = toc.or_else(|| widgets.epub.as_ref().map(EpubWidgets::toc));
        let listed = toc.is_some_and(|toc| !toc.is_empty());
        widgets.split.set_show_sidebar(self.toc_visible && listed);

        if let (Some(epub), Some(epub_widgets)) = (&self.epub, &widgets.epub) {
            let position = epub_widgets.sync(epub, self.input.click_zones());
            widgets.title.set_subtitle(&position);
        }

        let (Some(pages), Some(page_widgets)) = (&self.pages, &widgets.pages) else {
            return;
        };
        let session = &pages.session;
        let position = format!("{} / {}", session.current_page() + 1, session.page_count());
        widgets.title.set_subtitle(&position);
        page_widgets.position.set_label(&position);
        page_widgets.page_view.set_pages(pages.placed_pages());

        let error = pages.error();
        page_widgets.error.set_visible(error.is_some());
        page_widgets.error.set_label(error.unwrap_or_default());

        let settings = session.settings();
        let slider = &page_widgets.slider;
        slider.set_inverted(settings.direction == ReadingDirection::Rtl);
        slider.set_value((session.current_page() + 1) as f64);
        page_widgets
            .settings
            .sync(settings, session.spread_enabled(), self.input.click_zones());
        page_widgets
            .thumbnails
            .set_visible(self.thumbnails_visible, session.current_page());

        let preview = self.scrub.map(|scrub| {
            let thumbnails = self.thumbnails.as_ref().map(|shared| shared.borrow());
            let texture = thumbnails.and_then(|thumbnails| thumbnails.texture(scrub.page).cloned());
            (scrub.page, texture)
        });
        page_widgets
            .preview
            .show(slider, preview, session.page_count());
    }
}

impl ReaderWindow {
    fn set_fullscreen(&mut self, fullscreen: bool) {
        if self.fullscreen != fullscreen {
            self.fullscreen = fullscreen;
            self.menu_visible = !fullscreen;
        }
    }

    fn show_thumbnails(&mut self, visible: bool) {
        self.thumbnails_visible = visible && self.pages.is_some();
    }

    fn copy_selection(&self) {
        if let Some(epub) = &self.epub {
            epub.copy_selection();
        }
        let selected = self.selected_text().filter(|text| !text.is_empty());
        if let (Some(text), Some(display)) = (selected, gdk::Display::default()) {
            display.clipboard().set_text(text);
        }
    }

    fn escape(&mut self) {
        let zoomed = self.session().is_some_and(ReaderSession::is_zoomed);
        if self.thumbnails_visible {
            self.thumbnails_visible = false;
        } else if let (true, Some(pages)) = (zoomed, &mut self.pages) {
            pages.session.reset_zoom();
        } else {
            self.set_fullscreen(false);
        }
    }

    fn request_thumbnail(&self, page: usize, sender: &ComponentSender<Self>) {
        if let Some(thumbnails) = &self.thumbnails {
            thumbnails.borrow_mut().request(page, sender);
        }
    }

    /// Handles the inputs that act on the pages of the book. Returns whether
    /// the page changed, and whether the input asked to go on past the last one.
    fn update_pages(&mut self, input: ReaderInput, sender: &ComponentSender<Self>) -> (bool, bool) {
        let Some(pages) = &mut self.pages else {
            return (false, false);
        };
        let input = match input {
            ReaderInput::Drag { from, to, .. } if pages.has_text() => {
                pages.select_text(from, to, sender);
                return (false, false);
            }
            // A click that drops a selection does nothing else.
            ReaderInput::Click(_) if pages.clear_selection() => return (false, false),
            input => input,
        };
        let session = &mut pages.session;
        let (page, settings) = (session.current_page(), session.settings());
        let zones = self.input.click_zones();
        let outcome = perform(session, input, zones);
        if outcome == Outcome::ToggleMenu {
            self.menu_visible = !self.menu_visible;
        }
        let session = &pages.session;
        let moved = session.current_page() != page;
        if moved {
            pages.clear_selection();
        }
        let session = &pages.session;
        if moved || session.settings() != settings {
            pages.save();
        }
        pages.request_pages(sender);
        (moved, outcome == Outcome::PastEnd)
    }
}

impl PageWidgets {
    fn new(
        sender: &ComponentSender<ReaderWindow>,
        page_count: usize,
        thumbnails: &SharedThumbnails,
    ) -> Self {
        let page_view = PageView::default();
        input::install_pointer_input(&page_view, sender);

        let error = gtk::Label::builder()
            .visible(false)
            .wrap(true)
            .css_classes(["title-3", "osd"])
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .build();

        let slider = gtk::Scale::with_range(
            gtk::Orientation::Horizontal,
            1.0,
            page_count.max(2) as f64,
            1.0,
        );
        slider.set_hexpand(true);
        slider.set_sensitive(page_count > 1);
        slider.connect_change_value({
            let sender = sender.clone();
            move |_, _, value| {
                let page = value.round().max(1.0) as usize - 1;
                sender.input(ReaderInput::Scrub(page));
                glib::Propagation::Proceed
            }
        });
        let position = gtk::Label::builder().css_classes(["numeric"]).build();

        Self {
            preview: ScrubPreview::new(&slider),
            thumbnails: ThumbnailGrid::new(page_count, thumbnails, sender),
            settings: SettingsPanel::new(sender),
            page_view,
            error,
            slider,
            position,
        }
    }

    fn bottom_bar(&self) -> gtk::Box {
        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .margin_start(12)
            .margin_end(12)
            .margin_top(6)
            .margin_bottom(6)
            .build();
        content.append(&self.slider);
        content.append(&self.position);
        // The bar lies over the page, so it needs a background of its own.
        let bar = gtk::Box::builder().css_classes(["background"]).build();
        bar.append(&content);
        bar
    }
}

/// The bubble above the page slider that shows the page being dragged to.
#[derive(Debug)]
struct ScrubPreview {
    popover: gtk::Popover,
    picture: gtk::Picture,
    label: gtk::Label,
}

impl ScrubPreview {
    fn new(slider: &gtk::Scale) -> Self {
        let picture = gtk::Picture::builder()
            .content_fit(gtk::ContentFit::Contain)
            .width_request(160)
            .height_request(220)
            .build();
        let label = gtk::Label::builder().css_classes(["numeric"]).build();
        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .build();
        content.append(&picture);
        content.append(&label);
        let popover = gtk::Popover::builder()
            .autohide(false)
            .can_focus(false)
            .position(gtk::PositionType::Top)
            .child(&content)
            .build();
        popover.set_parent(slider);
        slider.connect_destroy({
            let popover = popover.clone();
            move |_| popover.unparent()
        });
        Self {
            popover,
            picture,
            label,
        }
    }

    /// Shows the preview of a page above its place on the slider, or hides it.
    fn show(
        &self,
        slider: &gtk::Scale,
        preview: Option<(usize, Option<gdk::Texture>)>,
        page_count: usize,
    ) {
        let Some((page, texture)) = preview else {
            self.popover.popdown();
            return;
        };
        self.picture.set_paintable(texture.as_ref());
        self.label
            .set_label(&format!("{} / {page_count}", page + 1));

        let fraction = page as f64 / page_count.saturating_sub(1).max(1) as f64;
        let fraction = if slider.is_inverted() {
            1.0 - fraction
        } else {
            fraction
        };
        let x = (fraction * f64::from(slider.width())).round() as i32;
        self.popover
            .set_pointing_to(Some(&gdk::Rectangle::new(x, 0, 1, 1)));
        // A popover can only be shown once its parent is on screen.
        if slider.is_mapped() {
            self.popover.popup();
        }
    }
}

/// Adds a window action that opens the popover of a header bar button.
fn popup_action(window: &adw::ApplicationWindow, name: &str, button: &gtk::MenuButton) {
    let action = gio::SimpleAction::new(name, None);
    action.connect_activate({
        let button = button.clone();
        move |_, _| button.popup()
    });
    window.add_action(&action);
}

fn thumbnails_button() -> gtk::Button {
    gtk::Button::builder()
        .icon_name("view-grid-symbolic")
        .tooltip_text("サムネイル一覧")
        .action_name("win.show-thumbnails")
        .build()
}

/// The bars and panes of a reader window, around the book it shows.
fn frame(
    window: &adw::ApplicationWindow,
    name: &str,
) -> (
    adw::WindowTitle,
    adw::HeaderBar,
    adw::ToolbarView,
    adw::ToastOverlay,
    adw::OverlaySplitView,
) {
    let title = adw::WindowTitle::new(name, "");
    let header = adw::HeaderBar::builder().title_widget(&title).build();
    header.pack_end(&crate::shortcuts::shortcuts_button());
    // The bars are drawn over the page, so showing them does not resize it.
    let toolbar = adw::ToolbarView::builder()
        .extend_content_to_top_edge(true)
        .extend_content_to_bottom_edge(true)
        .top_bar_style(adw::ToolbarStyle::Raised)
        .bottom_bar_style(adw::ToolbarStyle::Raised)
        .build();
    toolbar.add_top_bar(&header);
    let toasts = adw::ToastOverlay::new();
    // The table of contents, when the book has one, is shown beside it.
    let split = adw::OverlaySplitView::builder()
        .content(&toolbar)
        .show_sidebar(false)
        .min_sidebar_width(240.0)
        .max_sidebar_width(380.0)
        .build();
    toasts.set_child(Some(&split));
    window.set_content(Some(&toasts));
    (title, header, toolbar, toasts, split)
}

/// The session of a book of pages. It resumes from wherever the book was
/// read furthest, unless a page is `asked` for; a book never read starts
/// with the default settings.
fn resumed_session(
    store: &Store,
    key: &BookKey,
    page_count: usize,
    asked: Option<usize>,
    server_page: Option<usize>,
) -> ReaderSession {
    let saved = store.reader_state(key).unwrap_or_else(|error| {
        tracing::warn!(%error, "cannot read the saved reader state");
        None
    });
    let here = saved.map(|saved| saved.current_page);
    let resumed = here.into_iter().chain(server_page).max();
    let start = asked.or(resumed).unwrap_or(0);
    let settings = saved.map_or_else(
        || {
            store.default_book_settings().unwrap_or_else(|error| {
                tracing::warn!(%error, "cannot read the default reader settings");
                BookSettings::default()
            })
        },
        |saved| saved.settings,
    );
    ReaderSession::new(page_count, start, settings)
}

/// The panel that lists the table of contents of a book of pages, if it has one.
fn page_toc_panel(toc: &[TocEntry], sender: &ComponentSender<ReaderWindow>) -> Option<TocPanel> {
    if toc.is_empty() {
        return None;
    }
    let panel = TocPanel::new(sender);
    panel.set_rows(toc.iter().map(|entry| TocRow {
        title: entry.title.clone(),
        depth: entry.depth,
        detail: entry.page.map(|page| (page + 1).to_string()),
        linked: entry.page.is_some(),
    }));
    Some(panel)
}

/// Puts the widgets of an EPUB in the window's bars and panes.
fn place_epub(
    book_view: &gtk::Widget,
    reader: &EpubReader,
    window: &adw::ApplicationWindow,
    (toolbar, header, split): (&adw::ToolbarView, &adw::HeaderBar, &adw::OverlaySplitView),
    sender: &ComponentSender<ReaderWindow>,
) -> EpubWidgets {
    let widgets = EpubWidgets::new(book_view, sender);
    // Reflowed text is laid out between the bars, not under them.
    toolbar.set_extend_content_to_top_edge(false);
    toolbar.set_extend_content_to_bottom_edge(false);
    toolbar.set_content(Some(widgets.content()));
    toolbar.add_bottom_bar(widgets.bottom_bar());
    header.pack_end(widgets.settings_button());
    header.pack_start(widgets.toc().button());
    split.set_sidebar(Some(widgets.toc().pane()));
    popup_action(window, "show-settings", widgets.settings_button());
    input::install_page_actions(window, sender);
    flush_on_close(window, {
        let saver = reader.position_saver();
        move || saver.flush()
    });
    widgets
}

/// Does what `input` asks of the pages of a book.
fn perform(session: &mut ReaderSession, input: ReaderInput, zones: ClickZoneConfig) -> Outcome {
    let settings = session.settings();
    match input {
        ReaderInput::Perform(action) => session.perform(action),
        ReaderInput::Side(side, step) => session.perform(side.action(settings.direction, step)),
        ReaderInput::Click(zone) => session.perform(zones.action_for(zone, settings.direction)),
        ReaderInput::GoTo(page) => {
            session.go_to(page);
            Outcome::Moved
        }
        ReaderInput::ChangeSetting(change) => {
            let mut changed = settings;
            change.apply(&mut changed);
            if changed != settings {
                session.set_settings(changed);
            }
            Outcome::Moved
        }
        ReaderInput::CycleSetting(kind) => {
            session.set_settings(kind.next(settings));
            Outcome::Moved
        }
        ReaderInput::ToggleSpread => {
            let mut changed = settings;
            changed.spread_mode = if session.spread_enabled() {
                SpreadMode::Off
            } else {
                SpreadMode::On
            };
            session.set_settings(changed);
            Outcome::Moved
        }
        ReaderInput::NudgeOffset => {
            session.toggle_offset();
            Outcome::Moved
        }
        ReaderInput::ViewportResized(width, height) => {
            session.set_viewport(Size::new(width as f32, height as f32));
            Outcome::Moved
        }
        ReaderInput::Zoom { factor, anchor } => {
            let viewport = session.viewport();
            let center = (viewport.width / 2.0, viewport.height / 2.0);
            session.zoom_at(factor, anchor.unwrap_or(center));
            Outcome::Moved
        }
        ReaderInput::ZoomReset => {
            session.reset_zoom();
            Outcome::Moved
        }
        ReaderInput::Drag { dx, dy, .. } | ReaderInput::Pan { dx, dy } => {
            session.drag(dx, dy);
            Outcome::Moved
        }
        ReaderInput::Scrub(_)
        | ReaderInput::Epub(_)
        | ReaderInput::Seek(_)
        | ReaderInput::ChangeEpubSetting(_)
        | ReaderInput::ApplyEpubSettings(_)
        | ReaderInput::ScrubRested(_)
        | ReaderInput::AssignClickZone(..)
        | ReaderInput::ToggleThumbnails
        | ReaderInput::SelectThumbnail(_)
        | ReaderInput::OpenTocEntry(_)
        | ReaderInput::RequestThumbnail(_)
        | ReaderInput::Escape
        | ReaderInput::ToggleMenu
        | ReaderInput::ToggleToc
        | ReaderInput::CopySelection
        | ReaderInput::ToggleFullscreen
        | ReaderInput::Notice(_)
        | ReaderInput::FullscreenChanged(_) => Outcome::Unchanged,
    }
}

/// Runs `flush` before the window closes, so that nothing waits to be saved.
fn flush_on_close(window: &adw::ApplicationWindow, flush: impl Fn() + 'static) {
    window.connect_close_request(move |_| {
        flush();
        glib::Propagation::Proceed
    });
}

/// Puts the widgets of a book of pages in the window's bars and panes.
/// Returns the panel of its table of contents, if it has one.
fn place_pages(
    widgets: &PageWidgets,
    toc: &[TocEntry],
    window: &adw::ApplicationWindow,
    (toolbar, header, split): (&adw::ToolbarView, &adw::HeaderBar, &adw::OverlaySplitView),
    sender: &ComponentSender<ReaderWindow>,
) -> Option<TocPanel> {
    let overlay = gtk::Overlay::builder().child(&widgets.page_view).build();
    overlay.add_overlay(&widgets.error);
    overlay.add_overlay(widgets.thumbnails.widget());
    toolbar.set_content(Some(&overlay));
    toolbar.add_bottom_bar(&widgets.bottom_bar());
    header.pack_end(widgets.settings.button());
    popup_action(window, "show-settings", widgets.settings.button());
    header.pack_end(&thumbnails_button());
    let panel = page_toc_panel(toc, sender)?;
    header.pack_start(panel.button());
    split.set_sidebar(Some(panel.pane()));
    Some(panel)
}

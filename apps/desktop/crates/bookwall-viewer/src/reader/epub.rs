//! Reading an EPUB: the session, the web view that renders it, and its controls.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use bookwall_core::epub::{
    EpubCommand, EpubEffect, EpubFont, EpubPosition, EpubSession, EpubSettings, EpubStatus,
    EpubTheme, FontSize, WritingMode,
};
use bookwall_core::reader::{ClickZoneConfig, ReadingDirection};
use bookwall_core::store::{BookKey, Store};
use bookwall_core::sync::{ProgressPusher, furthest_epub};
use relm4::adw::prelude::*;
use relm4::{ComponentSender, adw, gtk};

use super::font_row::FontRow;
use super::progress::{Debounced, epub_saver};
use super::settings_panel::{
    ClickZoneRows, choice_row, font_size_row, select, settings_button, show_font_size,
};
use super::toc_panel::{TocPanel, TocRow};
use super::window::{ReaderInput, ReaderWindow};
use crate::app::Presentation;

/// The address the glue fetches the book from; the web view serves the file there.
pub(super) const BOOK_URL: &str = "bookwall://reader/book/book.epub";

pub(super) const THEMES: [(EpubTheme, &str); 3] = [
    (EpubTheme::Light, "ライト"),
    (EpubTheme::Sepia, "セピア"),
    (EpubTheme::Dark, "ダーク"),
];
pub(super) const WRITING_MODES: [(WritingMode, &str); 3] = [
    (WritingMode::Auto, "本の指定どおり"),
    (WritingMode::Vertical, "縦書き"),
    (WritingMode::Horizontal, "横書き"),
];
/// Steps of the position slider.
const SLIDER_STEPS: f64 = 1000.0;

/// A change to how EPUB text is presented.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EpubSettingChange {
    Theme(EpubTheme),
    FontSize(FontSize),
    WritingMode(WritingMode),
    Font(EpubFont),
}

impl EpubSettingChange {
    pub(super) fn apply(self, settings: &mut EpubSettings) {
        match self {
            Self::Theme(theme) => settings.theme = theme,
            Self::FontSize(size) => settings.font_size = size,
            Self::WritingMode(mode) => settings.writing_mode = mode,
            Self::Font(font) => settings.font = font,
        }
    }
}

/// What runs the glue.
enum Host {
    #[cfg(feature = "webkit")]
    Web(super::epub_view::EpubView),
    /// Nothing: the commands are kept instead, for windows that show no
    /// content and for builds without a web engine.
    Recorded(RefCell<Vec<EpubCommand>>),
}

/// The state of an EPUB reader window.
/// The EPUB to open: what its position is saved under, and its server's side of it.
#[derive(Debug)]
pub(super) struct EpubBook {
    pub(super) key: BookKey,
    /// Where the server knows the book was left.
    pub(super) server_position: Option<EpubPosition>,
    pub(super) sync: Option<ProgressPusher>,
}

/// What an input did to the reader.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct EpubOutcome {
    pub(super) toggle_menu: bool,
    /// The position in the book changed.
    pub(super) moved: bool,
    /// The reader was asked to go on after the end of the book.
    pub(super) past_end: bool,
    /// The EPUB settings were changed here, and saved.
    pub(super) settings_changed: bool,
}

pub struct EpubReader {
    session: EpubSession,
    host: Host,
    store: Rc<Store>,
    saver: Rc<Debounced<EpubPosition>>,
}

impl std::fmt::Debug for EpubReader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EpubReader")
            .field("session", &self.session)
            .finish_non_exhaustive()
    }
}

impl EpubReader {
    /// Opens the EPUB at `path`, whose position is saved under `key`. Returns
    /// the reader and the widget that shows the book.
    pub(super) fn open(
        path: &Path,
        book: EpubBook,
        store: Rc<Store>,
        presentation: Presentation,
        sender: &ComponentSender<ReaderWindow>,
    ) -> (Self, gtk::Widget) {
        let settings = store.epub_settings().unwrap_or_else(|error| {
            tracing::warn!(%error, "cannot read the EPUB settings");
            EpubSettings::default()
        });
        let EpubBook {
            key,
            server_position,
            sync,
        } = book;
        let saved = store.epub_position(&key).unwrap_or_else(|error| {
            tracing::warn!(%error, "cannot read the saved EPUB position");
            None
        });
        let saved = furthest_epub(saved, server_position);
        let (host, content) = host_for(path, settings.theme, presentation, sender);
        let reader = Self {
            session: EpubSession::new(BOOK_URL.to_owned(), settings, saved),
            host,
            saver: epub_saver(Rc::clone(&store), key, sync),
            store,
        };
        (reader, content)
    }

    #[must_use]
    pub fn session(&self) -> &EpubSession {
        &self.session
    }

    /// The commands sent to the glue so far, when the window shows no content.
    #[must_use]
    pub fn sent_commands(&self) -> Vec<EpubCommand> {
        match &self.host {
            #[cfg(feature = "webkit")]
            Host::Web(_) => Vec::new(),
            Host::Recorded(commands) => commands.borrow().clone(),
        }
    }

    /// Puts the text selected in the book on the clipboard.
    pub(super) fn copy_selection(&self) {
        match &self.host {
            #[cfg(feature = "webkit")]
            Host::Web(view) => view.copy_selection(),
            Host::Recorded(_) => {}
        }
    }

    /// What saves the position, to be flushed when the window closes.
    pub(super) fn position_saver(&self) -> Rc<Debounced<EpubPosition>> {
        Rc::clone(&self.saver)
    }

    /// Handles an input.
    pub(super) fn update(&mut self, input: ReaderInput, zones: ClickZoneConfig) -> EpubOutcome {
        let session = &mut self.session;
        let mut changed = None;
        let effects = match input {
            ReaderInput::Epub(event) => session.handle(event, zones),
            ReaderInput::Perform(action) => session.perform(action),
            ReaderInput::Side(side, step) => {
                session.perform(side.action(session.direction(), step))
            }
            ReaderInput::Seek(fraction) => session.seek(fraction),
            ReaderInput::OpenTocEntry(index) => session.open_toc_entry(index),
            ReaderInput::ChangeEpubSetting(change) => {
                let mut settings = session.settings().clone();
                change.apply(&mut settings);
                changed = Some(settings);
                Vec::new()
            }
            ReaderInput::ApplyEpubSettings(settings) => self.show_settings(settings),
            // Zooming text means changing its size.
            ReaderInput::Zoom { factor, .. } => {
                let mut settings = session.settings().clone();
                settings.font_size = if factor > 1.0 {
                    settings.font_size.larger()
                } else {
                    settings.font_size.smaller()
                };
                changed = Some(settings);
                Vec::new()
            }
            ReaderInput::ZoomReset => {
                changed = Some(EpubSettings {
                    font_size: FontSize::default(),
                    ..session.settings().clone()
                });
                Vec::new()
            }
            _ => Vec::new(),
        };
        let changed_here = changed.is_some();
        let effects = changed.map_or(effects, |settings| self.change_settings(settings));
        let settings_changed = changed_here && !effects.is_empty();
        let mut outcome = self.apply(effects);
        outcome.settings_changed = settings_changed;
        outcome
    }

    /// Saves `settings` and presents the text as they say, if they differ.
    fn change_settings(&mut self, settings: EpubSettings) -> Vec<EpubEffect> {
        if *self.session.settings() == settings {
            return Vec::new();
        }
        if let Err(error) = self.store.save_epub_settings(&settings) {
            tracing::warn!(%error, "cannot save the EPUB settings");
        }
        self.show_settings(settings)
    }

    /// Presents the text as `settings` say, without saving them.
    fn show_settings(&mut self, settings: EpubSettings) -> Vec<EpubEffect> {
        #[cfg(feature = "webkit")]
        let theme = settings.theme;
        let effects = self.session.set_settings(settings);
        #[cfg(feature = "webkit")]
        if !effects.is_empty()
            && let Host::Web(view) = &self.host
        {
            view.set_theme(theme);
        }
        effects
    }

    fn apply(&mut self, effects: Vec<EpubEffect>) -> EpubOutcome {
        let mut outcome = EpubOutcome::default();
        for effect in effects {
            match effect {
                EpubEffect::Run(command) => self.send(command),
                EpubEffect::ToggleMenu => outcome.toggle_menu = true,
                EpubEffect::PositionChanged => {
                    outcome.moved = true;
                    if let Some(position) = self.session.position() {
                        self.saver.schedule(position.clone());
                    }
                }
                EpubEffect::ReachedEnd => outcome.past_end = true,
            }
        }
        outcome
    }

    fn send(&self, command: EpubCommand) {
        match &self.host {
            #[cfg(feature = "webkit")]
            Host::Web(view) => bookwall_core::epub::EpubHost::send(view, &command),
            Host::Recorded(commands) => commands.borrow_mut().push(command),
        }
    }
}

#[cfg(feature = "webkit")]
fn host_for(
    path: &Path,
    theme: EpubTheme,
    presentation: Presentation,
    sender: &ComponentSender<ReaderWindow>,
) -> (Host, gtk::Widget) {
    if presentation == Presentation::Hidden {
        return (
            Host::Recorded(RefCell::default()),
            gtk::Box::default().upcast(),
        );
    }
    let sender = sender.clone();
    let view = super::epub_view::EpubView::new(path.to_owned(), theme, move |event| {
        sender.input(ReaderInput::Epub(event));
    });
    let widget = view.widget().clone().upcast();
    (Host::Web(view), widget)
}

#[cfg(not(feature = "webkit"))]
fn host_for(
    _path: &Path,
    _theme: EpubTheme,
    _presentation: Presentation,
    _sender: &ComponentSender<ReaderWindow>,
) -> (Host, gtk::Widget) {
    let unsupported = adw::StatusPage::builder()
        .title("EPUB を表示できません")
        .description("このビルドには EPUB の表示機能が含まれていません")
        .build();
    (Host::Recorded(RefCell::default()), unsupported.upcast())
}

/// The widgets of an EPUB reader window.
#[derive(Debug)]
pub(super) struct EpubWidgets {
    status: gtk::Label,
    slider: gtk::Scale,
    position: gtk::Label,
    toc: TocPanel,
    panel: EpubPanel,
    bottom_bar: gtk::Box,
    content: gtk::Overlay,
}

impl EpubWidgets {
    pub(super) fn new(book_view: &gtk::Widget, sender: &ComponentSender<ReaderWindow>) -> Self {
        let status = gtk::Label::builder()
            .wrap(true)
            .css_classes(["title-3", "osd"])
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .build();
        let content = gtk::Overlay::builder().child(book_view).build();
        content.add_overlay(&status);

        let slider = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, SLIDER_STEPS, 10.0);
        slider.set_hexpand(true);
        slider.connect_change_value({
            let sender = sender.clone();
            move |_, _, value| {
                sender.input(ReaderInput::Seek((value / SLIDER_STEPS).clamp(0.0, 1.0)));
                gtk::glib::Propagation::Proceed
            }
        });
        let position = gtk::Label::builder()
            .css_classes(["numeric"])
            .width_chars(4)
            .build();
        let bar_content = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .margin_start(12)
            .margin_end(12)
            .margin_top(6)
            .margin_bottom(6)
            .build();
        bar_content.append(&slider);
        bar_content.append(&position);
        let bottom_bar = gtk::Box::builder().css_classes(["background"]).build();
        bottom_bar.append(&bar_content);

        Self {
            status,
            slider,
            position,
            toc: TocPanel::new(sender),
            panel: EpubPanel::new(sender),
            bottom_bar,
            content,
        }
    }

    pub(super) fn content(&self) -> &gtk::Overlay {
        &self.content
    }

    pub(super) fn bottom_bar(&self) -> &gtk::Box {
        &self.bottom_bar
    }

    pub(super) fn settings_button(&self) -> &gtk::MenuButton {
        &self.panel.button
    }

    pub(super) fn toc(&self) -> &TocPanel {
        &self.toc
    }

    /// Shows the reader's state. Returns the text for the window's subtitle.
    pub(super) fn sync(&self, reader: &EpubReader, click_zones: ClickZoneConfig) -> String {
        let session = reader.session();
        let message = match session.status() {
            EpubStatus::Loading => Some("読み込み中…".to_owned()),
            EpubStatus::Ready => None,
            EpubStatus::Failed(reason) => Some(format!("読み込みに失敗しました: {reason}")),
        };
        self.status.set_visible(message.is_some());
        self.status
            .set_label(message.as_deref().unwrap_or_default());

        let ready = *session.status() == EpubStatus::Ready;
        self.slider.set_sensitive(ready);
        self.slider
            .set_inverted(session.direction() == ReadingDirection::Rtl);
        self.slider.set_value(session.fraction() * SLIDER_STEPS);
        let percent = format!("{:.0}%", session.fraction() * 100.0);
        self.position.set_label(&percent);

        if self.toc.is_empty() && !session.toc().is_empty() {
            self.toc.set_rows(session.toc().iter().map(|entry| TocRow {
                title: entry.title.clone(),
                depth: entry.depth,
                detail: None,
                linked: entry.href.is_some(),
            }));
        }
        self.panel.sync(session.settings(), click_zones);
        percent
    }
}

/// The popover with the EPUB settings.
#[derive(Debug)]
struct EpubPanel {
    theme: adw::ComboRow,
    font: FontRow,
    font_size: adw::SpinRow,
    writing_mode: adw::ComboRow,
    click_zones: ClickZoneRows,
    button: gtk::MenuButton,
}

impl EpubPanel {
    fn new(sender: &ComponentSender<ReaderWindow>) -> Self {
        let theme = choice_row("配色", &THEMES, sender, |theme| {
            ReaderInput::ChangeEpubSetting(EpubSettingChange::Theme(theme))
        });
        let writing_mode = choice_row("文字の方向", &WRITING_MODES, sender, |mode| {
            ReaderInput::ChangeEpubSetting(EpubSettingChange::WritingMode(mode))
        });
        let font_size = font_size_row({
            let sender = sender.clone();
            move |size| {
                let change = EpubSettingChange::FontSize(size);
                sender.input(ReaderInput::ChangeEpubSetting(change));
            }
        });

        let group = adw::PreferencesGroup::builder()
            .title("EPUB の表示")
            .description("すべての EPUB に共通です")
            .build();
        let font = FontRow::new({
            let sender = sender.clone();
            move |font| {
                let change = EpubSettingChange::Font(font);
                sender.input(ReaderInput::ChangeEpubSetting(change));
            }
        });
        group.add(&theme);
        group.add(font.row());
        group.add(&font_size);
        group.add(&writing_mode);
        let click_zones = ClickZoneRows::new(sender);
        let button = settings_button(&[&group, click_zones.group()]);
        Self {
            theme,
            font,
            font_size,
            writing_mode,
            click_zones,
            button,
        }
    }

    fn sync(&self, settings: &EpubSettings, click_zones: ClickZoneConfig) {
        select(&self.theme, &THEMES, settings.theme);
        self.font.select(&settings.font);
        select(&self.writing_mode, &WRITING_MODES, settings.writing_mode);
        show_font_size(&self.font_size, settings.font_size);
        self.click_zones.sync(click_zones);
    }
}

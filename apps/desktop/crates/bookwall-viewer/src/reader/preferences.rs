//! The dialog with the settings books are read with unless they say otherwise.

use std::rc::Rc;

use bookwall_core::epub::{EpubSettings, FontSize};
use bookwall_core::reader::BookSettings;
use bookwall_core::store::Store;
use relm4::adw::prelude::*;
use relm4::{Component, ComponentParts, ComponentSender, adw, gtk};

use super::epub::{EpubSettingChange, THEMES, WRITING_MODES};
use super::font_row::FontRow;
use super::settings_panel::{DIRECTIONS, FIT_MODES, SPREAD_MODES, choice_row, select};
use super::window::SettingChange;

#[derive(Debug)]
pub struct PreferencesInit {
    pub store: Rc<Store>,
}

#[derive(Debug)]
pub enum PreferencesInput {
    /// Change what a book that was never read starts with.
    Book(SettingChange),
    Epub(EpubSettingChange),
    /// The EPUB settings were changed in a reader.
    EpubChanged(EpubSettings),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreferencesOutput {
    /// The EPUB settings were changed and saved here.
    EpubChanged(EpubSettings),
}

#[derive(Debug)]
pub struct Preferences {
    store: Rc<Store>,
    book: BookSettings,
    epub: EpubSettings,
}

impl Preferences {
    /// What a book that was never read starts with.
    #[must_use]
    pub fn book_defaults(&self) -> BookSettings {
        self.book
    }

    #[must_use]
    pub fn epub(&self) -> &EpubSettings {
        &self.epub
    }

    fn change_book(&mut self, change: SettingChange) {
        let mut book = self.book;
        match change {
            SettingChange::Direction(direction) => book.direction = direction,
            SettingChange::SpreadMode(mode) => book.spread_mode = mode,
            SettingChange::FitMode(mode) => book.fit_mode = mode,
            SettingChange::WideSingle(wide_single) => book.wide_single = wide_single,
        }
        if book == self.book {
            return;
        }
        self.book = book;
        if let Err(error) = self.store.save_default_book_settings(book) {
            tracing::warn!(%error, "cannot save the default reader settings");
        }
    }

    fn change_epub(&mut self, change: EpubSettingChange, sender: &ComponentSender<Self>) {
        let mut epub = self.epub.clone();
        change.apply(&mut epub);
        if epub == self.epub {
            return;
        }
        if let Err(error) = self.store.save_epub_settings(&epub) {
            tracing::warn!(%error, "cannot save the EPUB settings");
        }
        self.epub = epub.clone();
        let _ = sender.output(PreferencesOutput::EpubChanged(epub));
    }
}

#[derive(Debug)]
pub struct PreferencesWidgets {
    direction: adw::ComboRow,
    spread_mode: adw::ComboRow,
    fit_mode: adw::ComboRow,
    wide_single: adw::SwitchRow,
    theme: adw::ComboRow,
    font: FontRow,
    font_size: adw::SpinRow,
    writing_mode: adw::ComboRow,
}

impl PreferencesWidgets {
    fn sync(&self, model: &Preferences) {
        let book = model.book;
        select(&self.direction, &DIRECTIONS, book.direction);
        select(&self.spread_mode, &SPREAD_MODES, book.spread_mode);
        select(&self.fit_mode, &FIT_MODES, book.fit_mode);
        if self.wide_single.is_active() != book.wide_single {
            self.wide_single.set_active(book.wide_single);
        }
        let epub = &model.epub;
        select(&self.theme, &THEMES, epub.theme);
        select(&self.writing_mode, &WRITING_MODES, epub.writing_mode);
        self.font.select(&epub.font);
        let size = f64::from(epub.font_size.percent());
        if (self.font_size.value() - size).abs() > f64::EPSILON {
            self.font_size.set_value(size);
        }
    }
}

impl Component for Preferences {
    type Init = PreferencesInit;
    type Input = PreferencesInput;
    type Output = PreferencesOutput;
    type CommandOutput = ();
    type Root = adw::PreferencesDialog;
    type Widgets = PreferencesWidgets;

    fn init_root() -> Self::Root {
        adw::PreferencesDialog::builder()
            .title("設定")
            .search_enabled(false)
            .content_width(560)
            .content_height(640)
            .build()
    }

    fn init(
        init: Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let book = init.store.default_book_settings().unwrap_or_else(|error| {
            tracing::warn!(%error, "cannot read the default reader settings");
            BookSettings::default()
        });
        let epub = init.store.epub_settings().unwrap_or_else(|error| {
            tracing::warn!(%error, "cannot read the EPUB settings");
            EpubSettings::default()
        });
        let model = Self {
            store: init.store,
            book,
            epub,
        };

        let direction = choice_row("読む方向", &DIRECTIONS, &sender, |direction| {
            PreferencesInput::Book(SettingChange::Direction(direction))
        });
        let spread_mode = choice_row("見開き", &SPREAD_MODES, &sender, |mode| {
            PreferencesInput::Book(SettingChange::SpreadMode(mode))
        });
        let fit_mode = choice_row("表示", &FIT_MODES, &sender, |mode| {
            PreferencesInput::Book(SettingChange::FitMode(mode))
        });
        let wide_single = adw::SwitchRow::builder()
            .title("横長ページは単独で表示")
            .build();
        wide_single.connect_active_notify({
            let sender = sender.clone();
            move |row| {
                let change = SettingChange::WideSingle(row.is_active());
                sender.input(PreferencesInput::Book(change));
            }
        });
        let pages = adw::PreferencesGroup::builder()
            .title("CBZ・PDF・画像フォルダ")
            .description("初めて開く本の設定です。一度開いた本は、その本で選んだ設定で開きます")
            .build();
        pages.add(&direction);
        pages.add(&spread_mode);
        pages.add(&wide_single);
        pages.add(&fit_mode);

        let theme = choice_row("配色", &THEMES, &sender, |theme| {
            PreferencesInput::Epub(EpubSettingChange::Theme(theme))
        });
        let writing_mode = choice_row("文字の方向", &WRITING_MODES, &sender, |mode| {
            PreferencesInput::Epub(EpubSettingChange::WritingMode(mode))
        });
        let font = FontRow::new({
            let sender = sender.clone();
            move |font| sender.input(PreferencesInput::Epub(EpubSettingChange::Font(font)))
        });
        let font_size = adw::SpinRow::with_range(
            f64::from(FontSize::MIN.percent()),
            f64::from(FontSize::MAX.percent()),
            f64::from(FontSize::STEP),
        );
        font_size.set_title("文字の大きさ (%)");
        font_size.connect_value_notify({
            let sender = sender.clone();
            move |row| {
                let size = FontSize::new(row.value().round() as u32);
                sender.input(PreferencesInput::Epub(EpubSettingChange::FontSize(size)));
            }
        });
        let epub = adw::PreferencesGroup::builder()
            .title("EPUB")
            .description("すべての EPUB に共通です。リーダーで変えた設定もここに反映されます")
            .build();
        epub.add(&theme);
        epub.add(font.row());
        epub.add(&font_size);
        epub.add(&writing_mode);

        let page = adw::PreferencesPage::builder()
            .title("リーダー")
            .icon_name("x-office-document-symbolic")
            .build();
        page.add(&pages);
        page.add(&epub);
        root.add(&page);

        let widgets = PreferencesWidgets {
            direction,
            spread_mode,
            fit_mode,
            wide_single,
            theme,
            font,
            font_size,
            writing_mode,
        };
        widgets.sync(&model);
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
            PreferencesInput::Book(change) => self.change_book(change),
            PreferencesInput::Epub(change) => self.change_epub(change, &sender),
            PreferencesInput::EpubChanged(epub) => self.epub = epub,
        }
        widgets.sync(self);
    }
}

/// The header bar button that opens the preferences.
#[must_use]
pub(crate) fn preferences_button() -> gtk::Button {
    gtk::Button::builder()
        .icon_name("preferences-system-symbolic")
        .tooltip_text("設定")
        .action_name("app.preferences")
        .build()
}

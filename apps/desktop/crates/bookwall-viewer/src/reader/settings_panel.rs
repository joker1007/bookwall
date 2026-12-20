//! The popover with the settings of the book being read.

use bookwall_core::epub::FontSize;
use bookwall_core::reader::{
    BookSettings, ClickZoneConfig, FitMode, ReaderAction, ReadingDirection, Side, SpreadMode,
};
use relm4::adw::prelude::*;
use relm4::{Component, ComponentSender, adw, gtk};

use super::window::{ReaderInput, ReaderWindow, SettingChange};

pub(super) const DIRECTIONS: [(ReadingDirection, &str); 2] = [
    (ReadingDirection::Rtl, "右から左"),
    (ReadingDirection::Ltr, "左から右"),
];
pub(super) const SPREAD_MODES: [(SpreadMode, &str); 3] = [
    (SpreadMode::Off, "オフ"),
    (SpreadMode::Auto, "自動 (横長のとき)"),
    (SpreadMode::On, "オン"),
];
pub(super) const FIT_MODES: [(FitMode, &str); 3] = [
    (FitMode::Width, "ページ全体"),
    (FitMode::Height, "高さに合わせる"),
    (FitMode::Half, "横長ページを分割"),
];
const CLICK_ACTIONS: [(ReaderAction, &str); 8] = [
    (ReaderAction::Next, "次へ"),
    (ReaderAction::Previous, "前へ"),
    (ReaderAction::NextSingle, "1 ページ進む"),
    (ReaderAction::PreviousSingle, "1 ページ戻る"),
    (ReaderAction::NextContinuous, "5 ページ進む"),
    (ReaderAction::PreviousContinuous, "5 ページ戻る"),
    (ReaderAction::ToggleMenu, "メニューの表示を切り替え"),
    (ReaderAction::None, "何もしない"),
];

#[derive(Debug)]
pub(super) struct SettingsPanel {
    direction: adw::ComboRow,
    spread_mode: adw::ComboRow,
    fit_mode: adw::ComboRow,
    wide_single: adw::SwitchRow,
    click_zones: ClickZoneRows,
    button: gtk::MenuButton,
}

impl SettingsPanel {
    pub(super) fn new(sender: &ComponentSender<ReaderWindow>) -> Self {
        let direction = choice_row("読む方向", &DIRECTIONS, sender, |direction| {
            ReaderInput::ChangeSetting(SettingChange::Direction(direction))
        });
        let spread_mode = choice_row("見開き", &SPREAD_MODES, sender, |mode| {
            ReaderInput::ChangeSetting(SettingChange::SpreadMode(mode))
        });
        let fit_mode = choice_row("表示", &FIT_MODES, sender, |mode| {
            ReaderInput::ChangeSetting(SettingChange::FitMode(mode))
        });

        let wide_single = adw::SwitchRow::builder()
            .title("横長ページは単独で表示")
            .subtitle("見開き時に、横長のページを 1 枚で表示します")
            .build();
        wide_single.connect_active_notify({
            let sender = sender.clone();
            move |row| {
                let change = SettingChange::WideSingle(row.is_active());
                sender.input(ReaderInput::ChangeSetting(change));
            }
        });

        let nudge = gtk::Button::builder()
            .label("ずらす")
            .valign(gtk::Align::Center)
            .action_name("win.nudge-offset")
            .build();
        let offset = adw::ActionRow::builder()
            .title("見開きを 1 ページずらす")
            .subtitle("左右のページの組み合わせがずれているときに使います")
            .build();
        offset.add_suffix(&nudge);

        let group = adw::PreferencesGroup::builder().title("この本").build();
        group.add(&direction);
        group.add(&spread_mode);
        group.add(&wide_single);
        group.add(&offset);
        group.add(&fit_mode);
        let click_zones = ClickZoneRows::new(sender);
        let button = settings_button(&[&group, click_zones.group()]);
        Self {
            direction,
            spread_mode,
            fit_mode,
            wide_single,
            click_zones,
            button,
        }
    }

    /// The header bar button that opens the panel.
    pub(super) fn button(&self) -> &gtk::MenuButton {
        &self.button
    }

    /// Shows `settings`. The fit is not adjustable while a spread is shown,
    /// because spreads always show whole pages.
    pub(super) fn sync(
        &self,
        settings: BookSettings,
        spread_enabled: bool,
        click_zones: ClickZoneConfig,
    ) {
        self.click_zones.sync(click_zones);
        select(&self.direction, &DIRECTIONS, settings.direction);
        select(&self.spread_mode, &SPREAD_MODES, settings.spread_mode);
        select(&self.fit_mode, &FIT_MODES, settings.fit_mode);
        self.fit_mode.set_sensitive(!spread_enabled);
        if self.wide_single.is_active() != settings.wide_single {
            self.wide_single.set_active(settings.wide_single);
        }
    }
}

/// The rows that assign actions to the click zones, shared by every kind of book.
#[derive(Debug)]
pub(super) struct ClickZoneRows {
    group: adw::PreferencesGroup,
    forward: adw::ComboRow,
    backward: adw::ComboRow,
}

impl ClickZoneRows {
    pub(super) fn new(sender: &ComponentSender<ReaderWindow>) -> Self {
        // The zones are stored as laid out for left-to-right reading, where
        // the right side is the one the reader advances toward.
        let forward = choice_row(
            "進む側をクリック",
            &CLICK_ACTIONS,
            sender,
            |action| ReaderInput::AssignClickZone(Side::Right, action),
        );
        let backward = choice_row(
            "戻る側をクリック",
            &CLICK_ACTIONS,
            sender,
            |action| ReaderInput::AssignClickZone(Side::Left, action),
        );
        let group = adw::PreferencesGroup::builder()
            .title("クリック操作")
            .description("すべての本に共通です。進む側は読む方向で左右が決まります")
            .build();
        group.add(&forward);
        group.add(&backward);
        Self {
            group,
            forward,
            backward,
        }
    }

    pub(super) fn group(&self) -> &adw::PreferencesGroup {
        &self.group
    }

    pub(super) fn sync(&self, zones: ClickZoneConfig) {
        select(&self.forward, &CLICK_ACTIONS, zones.right);
        select(&self.backward, &CLICK_ACTIONS, zones.left);
    }
}

/// The header bar button that opens a popover with `groups`.
pub(super) fn settings_button(groups: &[&adw::PreferencesGroup]) -> gtk::MenuButton {
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(18)
        .margin_top(12)
        .margin_bottom(12)
        .margin_start(12)
        .margin_end(12)
        .width_request(380)
        .build();
    for group in groups {
        content.append(*group);
    }
    content.append(
        &gtk::Button::builder()
            .label("既定の設定…")
            .action_name("app.preferences")
            .halign(gtk::Align::End)
            .css_classes(["flat"])
            .build(),
    );
    gtk::MenuButton::builder()
        .icon_name("emblem-system-symbolic")
        .tooltip_text("リーダー設定")
        .primary(true)
        .popover(&gtk::Popover::builder().child(&content).build())
        .build()
}

/// A row that picks one of `choices` and reports the pick as an input.
pub(super) fn choice_row<C: Component, T: Copy + 'static>(
    title: &str,
    choices: &'static [(T, &'static str)],
    sender: &ComponentSender<C>,
    input: fn(T) -> C::Input,
) -> adw::ComboRow {
    let labels: Vec<&str> = choices.iter().map(|(_, label)| *label).collect();
    let row = adw::ComboRow::builder()
        .title(title)
        .model(&gtk::StringList::new(&labels))
        .build();
    row.connect_selected_notify({
        let sender = sender.clone();
        move |row| {
            if let Some((value, _)) = choices.get(row.selected() as usize) {
                sender.input(input(*value));
            }
        }
    });
    row
}

/// A row that sets the size of EPUB text.
pub(super) fn font_size_row(on_change: impl Fn(FontSize) + 'static) -> adw::SpinRow {
    let row = adw::SpinRow::with_range(
        f64::from(FontSize::MIN.percent()),
        f64::from(FontSize::MAX.percent()),
        f64::from(FontSize::STEP),
    );
    row.set_title("文字の大きさ (%)");
    row.connect_value_notify(move |row| {
        on_change(FontSize::new(row.value().round() as u32));
    });
    row
}

/// Shows `size` in a row made by [`font_size_row`].
pub(super) fn show_font_size(row: &adw::SpinRow, size: FontSize) {
    let percent = f64::from(size.percent());
    if (row.value() - percent).abs() > f64::EPSILON {
        row.set_value(percent);
    }
}

/// Shows `value` as the row's pick.
pub(super) fn select<T: PartialEq>(row: &adw::ComboRow, choices: &[(T, &str)], value: T) {
    let Some(position) = choices.iter().position(|(choice, _)| *choice == value) else {
        return;
    };
    let position = position as u32;
    if row.selected() != position {
        row.set_selected(position);
    }
}

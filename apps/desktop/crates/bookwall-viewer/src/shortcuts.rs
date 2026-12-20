//! The list of keyboard shortcuts, with the keys they are given now.

use relm4::adw::prelude::*;
use relm4::{adw, gtk};

/// The actions that take keys, grouped as the list shows them.
const GROUPS: [(&str, &[(&str, &str)]); 3] = [
    (
        "全般",
        &[
            ("app.open-file", "ファイルを開く"),
            ("app.open-folder", "フォルダを開く"),
            ("app.preferences", "設定"),
            ("app.show-shortcuts", "キーボードショートカットを表示"),
            ("window.close", "ウィンドウを閉じる"),
            ("app.quit", "終了"),
        ],
    ),
    (
        "ライブラリ",
        &[
            ("win.add-server", "サーバーを追加"),
            ("win.show-sidebar", "サイドバーの表示を切り替える"),
            ("win.search", "絞り込み"),
            ("win.show-details", "選択した本の詳細ページを開く"),
            ("win.show-details-pane", "詳細パネルの表示を切り替える"),
        ],
    ),
    (
        "リーダー",
        &[
            ("win.next-page", "次のページ"),
            ("win.previous-page", "前のページ"),
            ("win.go-left", "左へ"),
            ("win.go-right", "右へ"),
            ("win.go-left-single", "左へ 1 ページ"),
            ("win.go-right-single", "右へ 1 ページ"),
            ("win.go-left-continuous", "左へ連続して送る"),
            ("win.go-right-continuous", "右へ連続して送る"),
            ("win.first-page", "最初のページ"),
            ("win.last-page", "最後のページ"),
            ("win.zoom-in", "拡大"),
            ("win.zoom-out", "縮小"),
            ("win.zoom-reset", "拡大率を戻す"),
            ("win.toggle-spread", "見開き表示を切り替える"),
            ("win.cycle-spread-mode", "見開きの方式を切り替える"),
            ("win.nudge-offset", "見開きを 1 ページずらす"),
            ("win.cycle-direction", "読む方向を切り替える"),
            ("win.cycle-fit-mode", "画像の合わせ方を切り替える"),
            ("win.show-thumbnails", "サムネイル一覧"),
            ("win.show-toc", "目次"),
            ("win.show-settings", "表示設定"),
            ("win.copy-selection", "選択した文字をコピー"),
            ("win.toggle-menu", "メニューの表示を切り替える"),
            ("win.toggle-fullscreen", "全画面表示を切り替える"),
            ("win.escape", "パネルを閉じる、全画面表示をやめる"),
            ("win.close-reader", "リーダーを閉じる"),
        ],
    ),
];

/// Actions listed together under a title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortcutGroup {
    pub title: &'static str,
    pub shortcuts: Vec<Shortcut>,
}

/// An action and the keys that trigger it now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shortcut {
    pub action: &'static str,
    pub title: &'static str,
    /// Accelerators as GTK parses them, such as `<Control>o`.
    pub keys: Vec<String>,
}

/// What `action` is called in the list of shortcuts.
#[must_use]
pub fn title_of(action: &str) -> Option<&'static str> {
    GROUPS
        .iter()
        .flat_map(|(_, shortcuts)| shortcuts.iter())
        .find(|(known, _)| *known == action)
        .map(|(_, title)| *title)
}

/// The shortcuts with the keys `app` gives them now, the user's included.
#[must_use]
pub fn current(app: &impl IsA<gtk::Application>) -> Vec<ShortcutGroup> {
    GROUPS
        .iter()
        .map(|(title, shortcuts)| ShortcutGroup {
            title,
            shortcuts: shortcuts
                .iter()
                .map(|(action, title)| Shortcut {
                    action,
                    title,
                    keys: app
                        .accels_for_action(action)
                        .iter()
                        .map(ToString::to_string)
                        .collect(),
                })
                .collect(),
        })
        .collect()
}

/// Shows the shortcuts `app` gives now, over `parent`.
pub fn present(app: &impl IsA<gtk::Application>, parent: &impl IsA<gtk::Widget>) {
    let page = adw::PreferencesPage::new();
    for group in current(app) {
        let rows = adw::PreferencesGroup::builder().title(group.title).build();
        for shortcut in group.shortcuts {
            let row = adw::ActionRow::builder().title(shortcut.title).build();
            row.add_suffix(&keys_label(&shortcut.keys));
            rows.add(&row);
        }
        page.add(&rows);
    }
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&page));
    let dialog = adw::Dialog::builder()
        .title("キーボードショートカット")
        .content_width(520)
        .content_height(640)
        .child(&view)
        .build();
    dialog.present(Some(parent));
}

fn keys_label(keys: &[String]) -> gtk::Label {
    let labels: Vec<String> = keys
        .iter()
        .filter_map(|key| {
            let (key, modifiers) = gtk::accelerator_parse(key)?;
            Some(gtk::accelerator_get_label(key, modifiers).to_string())
        })
        .collect();
    let text = if labels.is_empty() {
        "なし".to_owned()
    } else {
        labels.join(" / ")
    };
    gtk::Label::builder()
        .label(text)
        .css_classes(["dim-label", "monospace"])
        .build()
}

/// A header bar button that shows the shortcuts.
pub(crate) fn shortcuts_button() -> gtk::Button {
    gtk::Button::builder()
        .icon_name("preferences-desktop-keyboard-shortcuts-symbolic")
        .tooltip_text("キーボードショートカット")
        .action_name("app.show-shortcuts")
        .build()
}

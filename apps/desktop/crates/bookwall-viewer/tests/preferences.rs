//! The preferences: what books start with unless they say otherwise.

mod fixtures;
mod robot;

use bookwall_core::epub::EpubFont;
use bookwall_core::reader::{BookSettings, FitMode, ReadingDirection, SpreadMode};
use bookwall_viewer::reader::{EpubSettingChange, PreferencesInput, SettingChange};
use robot::AppRobot;
use tempfile::TempDir;

fn comics() -> TempDir {
    let dir = TempDir::new().expect("tempdir");
    for name in ["read.cbz", "new.cbz"] {
        fixtures::write_cbz(&dir.path().join(name), 3);
    }
    dir
}

#[test]
fn books_never_read_start_with_the_default_settings() {
    let books = comics();
    let database = books.path().join("bookwall.db");
    let defaults = BookSettings {
        direction: ReadingDirection::Ltr,
        spread_mode: SpreadMode::On,
        fit_mode: FitMode::Height,
        wide_single: true,
    };
    AppRobot::run_with_database(&database, {
        let cwd = books.path().to_owned();
        move |app| {
            app.assert_shortcuts("app.preferences", &["<Control>comma"]);
            app.launch(&cwd, &["read.cbz"]);
            app.reader(0)
                .change_setting(SettingChange::FitMode(FitMode::Half))
                .close();
            let preferences = app.preferences();
            assert_eq!(preferences.book_defaults(), BookSettings::default());
            preferences
                .send(PreferencesInput::Book(SettingChange::Direction(
                    ReadingDirection::Ltr,
                )))
                .send(PreferencesInput::Book(SettingChange::SpreadMode(
                    SpreadMode::On,
                )))
                .send(PreferencesInput::Book(SettingChange::FitMode(
                    FitMode::Height,
                )))
                .send(PreferencesInput::Book(SettingChange::WideSingle(true)));
            assert_eq!(preferences.book_defaults(), defaults);
        }
    });
    AppRobot::run_with_database(&database, move |app| {
        assert_eq!(app.preferences().book_defaults(), defaults);
        app.launch(books.path(), &["new.cbz", "read.cbz"]);
        app.reader(0).assert_settings(defaults);
        app.reader(1).assert_settings(BookSettings {
            fit_mode: FitMode::Half,
            ..BookSettings::default()
        });
    });
}

#[test]
fn the_font_row_shows_the_font_picked() {
    let font = |font| PreferencesInput::Epub(EpubSettingChange::Font(font));
    AppRobot::run(move |app| {
        let preferences = app.preferences();
        assert_eq!(preferences.font_label(), "本の指定どおり");
        preferences.send(font(EpubFont::SansSerif));
        assert_eq!(preferences.font_label(), "ゴシック体");

        // A font that is not installed is listed all the same.
        let missing = EpubFont::Family("No Such Font".to_owned());
        preferences.send(font(missing.clone()));
        assert_eq!(preferences.font_label(), "No Such Font");
        assert_eq!(preferences.epub().font, missing);
        preferences.send(font(EpubFont::Serif));
        assert_eq!(preferences.font_label(), "明朝体");
        preferences.send(font(missing.clone()));
        assert_eq!(preferences.font_label(), "No Such Font");
        assert_eq!(preferences.epub().font, missing);
    });
}

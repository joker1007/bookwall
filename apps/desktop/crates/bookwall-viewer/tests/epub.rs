//! Reading EPUB files. Hidden windows load no web content, so these tests
//! play the reader page's part and check the commands it is sent.

mod fixtures;
mod robot;

use std::fs;

use bookwall_core::epub::{
    EpubCommand, EpubEvent, EpubSettings, EpubTheme, EpubTocEntry, FontSize, WritingMode,
};
use bookwall_core::reader::ClickZone;
use bookwall_viewer::reader::{EpubSettingChange, ReaderInput};
use robot::{AppRobot, ReaderRobot};
use tempfile::TempDir;

const BOOK_URL: &str = "bookwall://reader/book/book.epub";

fn novel() -> TempDir {
    let dir = TempDir::new().expect("tempdir");
    fs::write(dir.path().join("novel.epub"), b"").expect("fixture is writable");
    dir
}

/// Reports what the page reports once it has loaded and opened the book.
fn open_book(reader: &ReaderRobot, rtl: bool) {
    let toc = vec![
        EpubTocEntry {
            title: "第一章".to_owned(),
            href: Some("ch1.xhtml".to_owned()),
            depth: 0,
        },
        EpubTocEntry {
            title: "第二章".to_owned(),
            href: Some("ch2.xhtml#start".to_owned()),
            depth: 0,
        },
    ];
    reader
        .send(ReaderInput::Epub(EpubEvent::Ready))
        .send(ReaderInput::Epub(EpubEvent::BookOpened { toc, rtl }));
}

fn relocated(cfi: &str, fraction: f64) -> ReaderInput {
    ReaderInput::Epub(EpubEvent::Relocated {
        cfi: cfi.to_owned(),
        fraction,
    })
}

#[test]
fn the_book_is_opened_once_the_page_is_ready() {
    let books = novel();
    AppRobot::run(move |app| {
        app.launch(books.path(), &["novel.epub"]);
        let reader = app.reader(0);
        reader.assert_no_pages();
        assert_eq!(reader.epub_commands(), []);

        reader.activate("next-page");
        assert_eq!(
            reader.epub_commands(),
            [],
            "nothing to turn before the book is open"
        );

        open_book(&reader, false);
        assert_eq!(
            reader.epub_commands(),
            [
                EpubCommand::SetStyles(EpubSettings::default()),
                EpubCommand::Open {
                    url: BOOK_URL.to_owned(),
                    cfi: None,
                },
            ]
        );
    });
}

#[test]
fn keys_clicks_and_the_contents_navigate() {
    let books = novel();
    AppRobot::run(move |app| {
        app.launch(books.path(), &["novel.epub"]);
        let reader = app.reader(0);
        open_book(&reader, true);
        let before = reader.epub_commands().len();
        reader
            .activate("next-page")
            // Right-to-left: the left side is forward.
            .activate("go-left")
            .activate("go-right")
            .send(ReaderInput::Epub(EpubEvent::Tap(ClickZone::Left)))
            .activate("first-page")
            .send(ReaderInput::OpenTocEntry(1))
            .send(ReaderInput::Seek(0.5))
            .assert_menu_visible(true)
            .send(ReaderInput::Epub(EpubEvent::Tap(ClickZone::Center)))
            .assert_menu_visible(false);
        assert_eq!(
            reader.epub_commands()[before..],
            [
                EpubCommand::Next,
                EpubCommand::Next,
                EpubCommand::Previous,
                EpubCommand::Next,
                EpubCommand::GoToFraction(0.0),
                EpubCommand::GoToHref("ch2.xhtml#start".to_owned()),
                EpubCommand::GoToFraction(0.5),
            ]
        );
    });
}

#[test]
fn the_position_is_restored_on_reopen() {
    let books = novel();
    let database = books.path().join("bookwall.db");
    AppRobot::run_with_database(&database, {
        let cwd = books.path().to_owned();
        move |app| {
            app.launch(&cwd, &["novel.epub"]);
            let reader = app.reader(0);
            open_book(&reader, false);
            reader
                .send(relocated("epubcfi(/6/4!/4/2)", 0.2))
                .send(relocated("epubcfi(/6/8!/4/10)", 0.62))
                .assert_epub_percent(62);
            reader.close();
        }
    });
    AppRobot::run_with_database(&database, move |app| {
        app.launch(books.path(), &["novel.epub"]);
        let reader = app.reader(0);
        reader.assert_epub_percent(62);
        open_book(&reader, false);
        assert_eq!(
            reader.epub_commands().last(),
            Some(&EpubCommand::Open {
                url: BOOK_URL.to_owned(),
                cfi: Some("epubcfi(/6/8!/4/10)".to_owned()),
            })
        );
    });
}

#[test]
fn settings_apply_at_once_and_to_books_opened_later() {
    let books = novel();
    let database = books.path().join("bookwall.db");
    let chosen = EpubSettings {
        theme: EpubTheme::Dark,
        font_size: FontSize::new(120),
        writing_mode: WritingMode::Vertical,
    };
    AppRobot::run_with_database(&database, {
        let cwd = books.path().to_owned();
        move |app| {
            app.launch(&cwd, &["novel.epub"]);
            let reader = app.reader(0);
            open_book(&reader, false);
            reader
                .send(ReaderInput::ChangeEpubSetting(EpubSettingChange::Theme(
                    EpubTheme::Dark,
                )))
                .send(ReaderInput::ChangeEpubSetting(
                    EpubSettingChange::WritingMode(WritingMode::Vertical),
                ))
                // Zooming text changes its size.
                .activate("zoom-in")
                .activate("zoom-in")
                .assert_epub_settings(chosen);
            assert_eq!(
                reader.epub_commands().last(),
                Some(&EpubCommand::SetStyles(chosen))
            );
        }
    });
    AppRobot::run_with_database(&database, move |app| {
        app.launch(books.path(), &["novel.epub"]);
        let reader = app.reader(0);
        reader.assert_epub_settings(chosen);
        open_book(&reader, false);
        assert_eq!(
            reader.epub_commands().first(),
            Some(&EpubCommand::SetStyles(chosen))
        );
        reader
            .activate("zoom-reset")
            .assert_epub_settings(EpubSettings {
                font_size: FontSize::default(),
                ..chosen
            });
    });
}

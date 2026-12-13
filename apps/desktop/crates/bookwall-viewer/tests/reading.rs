//! Reading an image-based book page by page.

mod fixtures;
mod robot;

use std::fs;

use bookwall_core::reader::{BookSettings, ReadingDirection};
use bookwall_viewer::reader::SettingChange;
use fixtures::page_width;
use robot::AppRobot;
use tempfile::TempDir;

fn ltr() -> BookSettings {
    BookSettings {
        direction: ReadingDirection::Ltr,
        ..BookSettings::default()
    }
}

fn comic(pages: usize) -> TempDir {
    let dir = TempDir::new().expect("tempdir");
    fixtures::write_cbz(&dir.path().join("comic.cbz"), pages);
    dir
}

#[test]
fn the_first_page_is_displayed_on_open() {
    let books = comic(5);
    AppRobot::run(move |app| {
        app.launch(books.path(), &["comic.cbz"]);
        app.reader(0)
            .assert_page(0, 5)
            .await_displayed_width(page_width(0));
    });
}

#[test]
fn page_keys_turn_pages_and_stop_at_the_ends() {
    let books = comic(3);
    AppRobot::run(move |app| {
        app.launch(books.path(), &["comic.cbz"]);
        app.reader(0)
            .activate("previous-page")
            .assert_page(0, 3)
            .activate("next-page")
            .assert_page(1, 3)
            .await_displayed_width(page_width(1))
            .activate("next-page")
            .activate("next-page")
            .assert_page(2, 3)
            .await_displayed_width(page_width(2))
            .activate("first-page")
            .assert_page(0, 3)
            .activate("last-page")
            .assert_page(2, 3)
            .activate("previous-page")
            .assert_page(1, 3);
    });
}

#[test]
fn arrow_keys_follow_the_reading_direction() {
    let books = comic(5);
    AppRobot::run(move |app| {
        app.launch(books.path(), &["comic.cbz"]);
        app.reader(0)
            .assert_settings(BookSettings::default())
            .activate("go-left")
            .assert_page(1, 5)
            .activate("go-right")
            .assert_page(0, 5)
            .change_setting(SettingChange::Direction(ReadingDirection::Ltr))
            .assert_settings(ltr())
            .activate("go-right")
            .assert_page(1, 5)
            .activate("go-left")
            .assert_page(0, 5);
    });
}

#[test]
fn jumping_far_displays_the_target_page() {
    let books = comic(60);
    AppRobot::run(move |app| {
        app.launch(books.path(), &["comic.cbz"]);
        app.reader(0)
            .await_displayed_width(page_width(0))
            .go_to(45)
            .assert_page(45, 60)
            .await_displayed_width(page_width(45))
            .go_to(999)
            .assert_page(59, 60)
            .await_displayed_width(page_width(59));
    });
}

#[test]
fn rapid_page_turns_end_on_the_right_page() {
    let books = comic(40);
    AppRobot::run(move |app| {
        app.launch(books.path(), &["comic.cbz"]);
        let reader = app.reader(0);
        for _ in 0..30 {
            reader.activate("next-page");
        }
        reader
            .assert_page(30, 40)
            .await_displayed_width(page_width(30));
    });
}

#[test]
fn a_broken_page_reports_an_error_and_the_next_still_loads() {
    let books = TempDir::new().expect("tempdir");
    let dir = books.path().join("scans");
    fixtures::write_image_dir(&dir, 3);
    fs::write(dir.join("002.png"), b"not a png").expect("fixture is writable");
    AppRobot::run(move |app| {
        app.launch(books.path(), &["scans"]);
        app.reader(0)
            .await_displayed_width(page_width(0))
            .activate("next-page")
            .await_page_error()
            .activate("next-page")
            .await_displayed_width(page_width(2));
    });
}

#[test]
fn position_and_direction_are_restored_on_reopen() {
    let books = comic(10);
    let database = books.path().join("state/bookwall.db");
    AppRobot::run_with_database(&database, {
        let cwd = books.path().to_owned();
        move |app| {
            app.launch(&cwd, &["comic.cbz"]);
            let reader = app.reader(0);
            reader
                .change_setting(SettingChange::Direction(ReadingDirection::Ltr))
                .go_to(6);
            reader.close();
        }
    });
    AppRobot::run_with_database(&database, move |app| {
        app.launch(books.path(), &["comic.cbz"]);
        app.reader(0)
            .assert_page(6, 10)
            .assert_settings(ltr())
            .await_displayed_width(page_width(6));
    });
}

#[test]
fn an_explicit_page_overrides_the_saved_position() {
    let books = comic(10);
    let database = books.path().join("bookwall.db");
    AppRobot::run_with_database(&database, {
        let cwd = books.path().to_owned();
        move |app| {
            app.launch(&cwd, &["comic.cbz"]);
            let reader = app.reader(0);
            reader.go_to(6);
            reader.close();
        }
    });
    AppRobot::run_with_database(&database, move |app| {
        app.launch(books.path(), &["--page", "2", "comic.cbz"]);
        app.reader(0).assert_page(1, 10);
    });
}

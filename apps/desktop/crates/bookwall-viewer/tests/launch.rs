//! Launching the viewer from the command line.

mod fixtures;
mod robot;

use std::fs;

use bookwall_core::local::LocalKind;
use robot::AppRobot;
use tempfile::TempDir;

fn books() -> TempDir {
    let dir = TempDir::new().expect("tempdir");
    fixtures::write_cbz(&dir.path().join("comic.cbz"), 20);
    fixtures::write_image_dir(&dir.path().join("scans"), 3);
    fixtures::write_pdf(&dir.path().join("paper.pdf"), 4);
    fs::write(dir.path().join("novel.epub"), b"").expect("fixture is writable");
    dir
}

#[test]
fn no_arguments_opens_the_library() {
    let books = books();
    AppRobot::run(move |app| {
        app.launch(books.path(), &[])
            .assert_library_open(true)
            .assert_reader_count(0);
    });
}

#[test]
fn a_book_path_opens_a_reader_without_the_library() {
    let books = books();
    AppRobot::run(move |app| {
        app.launch(books.path(), &["comic.cbz"])
            .assert_library_open(false)
            .assert_reader_count(1);
        app.reader(0)
            .assert_book(LocalKind::ImageArchive, &books.path().join("comic.cbz"))
            .assert_page(0, 20)
            .assert_fullscreen(false);
    });
}

#[test]
fn each_path_gets_its_own_reader() {
    let books = books();
    AppRobot::run(move |app| {
        app.launch(books.path(), &["novel.epub", "paper.pdf", "scans"])
            .assert_reader_count(3);
        app.reader(0)
            .assert_book(LocalKind::Epub, &books.path().join("novel.epub"))
            .assert_no_pages();
        app.reader(1)
            .assert_book(LocalKind::Pdf, &books.path().join("paper.pdf"))
            .assert_page(0, 4);
        app.reader(2)
            .assert_book(LocalKind::ImageDir, &books.path().join("scans"))
            .assert_page(0, 3);
    });
}

#[test]
fn opening_an_open_book_again_reuses_its_reader() {
    let books = books();
    AppRobot::run(move |app| {
        app.launch(books.path(), &["comic.cbz"])
            .launch(books.path(), &["./comic.cbz", "scans"])
            .assert_reader_count(2);
    });
}

#[test]
fn an_image_opens_its_directory_at_that_image() {
    let books = books();
    AppRobot::run(move |app| {
        app.launch(books.path(), &["scans/002.png"]);
        app.reader(0)
            .assert_book(LocalKind::ImageDir, &books.path().join("scans"))
            .assert_page(1, 3)
            .await_displayed_width(fixtures::page_width(1));
    });
}

#[test]
fn page_and_fullscreen_options_reach_the_reader() {
    let books = books();
    AppRobot::run(move |app| {
        app.launch(books.path(), &["--page", "12", "--fullscreen", "comic.cbz"]);
        app.reader(0)
            .assert_page(11, 20)
            .assert_fullscreen(true)
            .activate("toggle-fullscreen")
            .assert_fullscreen(false);
    });
}

#[test]
fn unreadable_paths_are_reported_and_the_rest_still_open() {
    let books = books();
    fs::write(books.path().join("notes.txt"), b"hello").expect("fixture is writable");
    fs::write(books.path().join("broken.cbz"), b"not a zip").expect("fixture is writable");
    AppRobot::run(move |app| {
        let errors = app
            .try_launch(
                books.path(),
                &["missing.cbz", "comic.cbz", "notes.txt", "broken.cbz"],
            )
            .expect_err("three of the paths cannot be opened");
        assert_eq!(errors.len(), 3, "errors: {errors:?}");
        assert!(errors[0].contains("missing.cbz"), "errors: {errors:?}");
        assert!(errors[1].contains("notes.txt"), "errors: {errors:?}");
        assert!(errors[2].contains("broken.cbz"), "errors: {errors:?}");
        app.assert_reader_count(1);
    });
}

#[test]
fn closing_a_reader_forgets_it() {
    let books = books();
    AppRobot::run(move |app| {
        app.launch(books.path(), &["comic.cbz", "paper.pdf"]);
        app.reader(0).close();
        app.assert_reader_count(1);
        app.reader(0)
            .assert_book(LocalKind::Pdf, &books.path().join("paper.pdf"));
    });
}

#[test]
fn show_library_action_opens_the_library_once() {
    let books = books();
    AppRobot::run(move |app| {
        app.launch(books.path(), &["comic.cbz"])
            .activate("show-library")
            .activate("show-library")
            .assert_library_open(true)
            .assert_reader_count(1);
    });
}

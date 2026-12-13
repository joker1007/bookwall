//! Launching the viewer from the command line.

mod robot;

use std::fs;

use bookwall_core::local::LocalKind;
use robot::AppRobot;
use tempfile::TempDir;

fn books() -> TempDir {
    let dir = TempDir::new().expect("tempdir");
    for name in ["comic.cbz", "novel.epub", "paper.pdf"] {
        fs::write(dir.path().join(name), b"").expect("fixture is writable");
    }
    fs::create_dir(dir.path().join("scans")).expect("fixture dir");
    fs::write(dir.path().join("scans/002.png"), b"").expect("fixture is writable");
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
            .assert_start_page(None)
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
            .assert_book(LocalKind::Epub, &books.path().join("novel.epub"));
        app.reader(1)
            .assert_book(LocalKind::Pdf, &books.path().join("paper.pdf"));
        app.reader(2)
            .assert_book(LocalKind::ImageDir, &books.path().join("scans"))
            .assert_start_entry(None);
    });
}

#[test]
fn an_image_opens_its_directory_at_that_image() {
    let books = books();
    AppRobot::run(move |app| {
        app.launch(books.path(), &["scans/002.png"]);
        app.reader(0)
            .assert_book(LocalKind::ImageDir, &books.path().join("scans"))
            .assert_start_entry(Some("002.png"));
    });
}

#[test]
fn page_and_fullscreen_options_reach_the_reader() {
    let books = books();
    AppRobot::run(move |app| {
        app.launch(books.path(), &["--page", "12", "--fullscreen", "comic.cbz"]);
        app.reader(0)
            .assert_start_page(Some(12))
            .assert_fullscreen(true)
            .activate("toggle-fullscreen")
            .assert_fullscreen(false);
    });
}

#[test]
fn unreadable_paths_are_reported_and_the_rest_still_open() {
    let books = books();
    fs::write(books.path().join("notes.txt"), b"hello").expect("fixture is writable");
    AppRobot::run(move |app| {
        let errors = app
            .try_launch(books.path(), &["missing.cbz", "comic.cbz", "notes.txt"])
            .expect_err("two of the paths cannot be opened");
        assert_eq!(errors.len(), 2, "errors: {errors:?}");
        assert!(errors[0].contains("missing.cbz"), "errors: {errors:?}");
        assert!(errors[1].contains("notes.txt"), "errors: {errors:?}");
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

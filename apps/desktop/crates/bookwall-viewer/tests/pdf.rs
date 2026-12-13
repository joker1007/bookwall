//! Reading PDF files.
#![cfg(feature = "poppler")]

mod fixtures;
mod robot;

use std::fs;

use bookwall_core::reader::{Shown, Slot};
use bookwall_viewer::reader::ReaderInput;
use robot::AppRobot;
use tempfile::TempDir;

fn paper(pages: usize) -> TempDir {
    let dir = TempDir::new().expect("tempdir");
    fixtures::write_pdf(&dir.path().join("paper.pdf"), pages);
    dir
}

#[test]
fn a_pdf_is_read_page_by_page() {
    let books = paper(5);
    AppRobot::run(move |app| {
        app.launch(books.path(), &["paper.pdf"]);
        let reader = app.reader(0);
        reader.assert_page(0, 5);
        // 200x300 points, rendered with the long side at 2400 pixels.
        assert_eq!(reader.await_page_size(), (1600, 2400));
        reader
            .activate("next-page")
            .assert_page(1, 5)
            .resize(900, 600)
            .activate("cycle-spread-mode")
            .activate("cycle-spread-mode")
            .assert_shown(Shown::Pages(Slot::Pair(0, 1)))
            .await_drawn_pages(&[0, 1]);
        assert_eq!(reader.await_thumbnail(4), (213, 320));
    });
}

#[test]
fn the_table_of_contents_jumps_to_its_pages() {
    let books = paper(5);
    AppRobot::run(move |app| {
        app.launch(books.path(), &["--page", "2", "paper.pdf"]);
        app.reader(0)
            .assert_page(1, 5)
            .assert_toc(&[
                ("Chapter 1", 0),
                ("Section 2", 1),
                ("Chapter 3", 0),
                ("Section 4", 1),
                ("Chapter 5", 0),
            ])
            .activate("show-toc")
            .assert_toc_visible(true)
            .send(ReaderInput::OpenTocEntry(3))
            .assert_page(3, 5)
            .assert_toc_visible(true)
            .activate("show-toc")
            .assert_toc_visible(false)
            .send(ReaderInput::OpenTocEntry(99))
            .assert_page(3, 5);
    });
}

#[test]
fn the_position_in_a_pdf_is_restored() {
    let books = paper(6);
    let database = books.path().join("bookwall.db");
    AppRobot::run_with_database(&database, {
        let cwd = books.path().to_owned();
        move |app| {
            app.launch(&cwd, &["paper.pdf"]);
            let reader = app.reader(0);
            reader.go_to(4);
            reader.close();
        }
    });
    AppRobot::run_with_database(&database, move |app| {
        app.launch(books.path(), &["paper.pdf"]);
        app.reader(0).assert_page(4, 6);
    });
}

#[test]
fn a_file_that_is_not_a_pdf_is_reported() {
    let dir = TempDir::new().expect("tempdir");
    fs::write(dir.path().join("fake.pdf"), "%PDF-1.7 not really").expect("writable");
    AppRobot::run(move |app| {
        let errors = app
            .try_launch(dir.path(), &["fake.pdf"])
            .expect_err("the file cannot be opened");
        assert!(errors[0].contains("fake.pdf"), "errors: {errors:?}");
        app.assert_reader_count(0);
    });
}

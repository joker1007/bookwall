//! The page slider's preview, the thumbnail grid and the setting shortcuts.

mod fixtures;
mod robot;

use bookwall_core::reader::{BookSettings, FitMode, ReadingDirection, SpreadMode};
use bookwall_viewer::reader::ReaderInput;
use fixtures::{page_width, write_large_page};
use robot::AppRobot;
use tempfile::TempDir;

fn comic(pages: usize) -> TempDir {
    let dir = TempDir::new().expect("tempdir");
    fixtures::write_image_dir(&dir.path().join("comic"), pages);
    dir
}

#[test]
fn scrubbing_jumps_to_the_page_and_previews_it() {
    let books = comic(30);
    AppRobot::run(move |app| {
        app.launch(books.path(), &["comic"]);
        let reader = app.reader(0);
        reader
            .send(ReaderInput::Scrub(12))
            .send(ReaderInput::Scrub(20))
            .assert_page(20, 30)
            .assert_scrub_preview(Some(20))
            .await_displayed_width(page_width(20));
        assert_eq!(reader.await_thumbnail(20).0, page_width(20));
        reader.await_scrub_preview_hidden().assert_page(20, 30);
    });
}

#[test]
fn thumbnails_are_scaled_down_copies_of_the_pages() {
    let books = comic(3);
    write_large_page(&books.path().join("comic/002.png"), 1200, 1800);
    AppRobot::run(move |app| {
        app.launch(books.path(), &["comic"]);
        let reader = app.reader(0);
        reader.send(ReaderInput::RequestThumbnail(1));
        assert_eq!(reader.await_thumbnail(1), (213, 320));
    });
}

#[test]
fn picking_a_thumbnail_jumps_there_and_closes_the_grid() {
    let books = comic(12);
    AppRobot::run(move |app| {
        app.launch(books.path(), &["comic"]);
        app.reader(0)
            .activate("show-thumbnails")
            .assert_thumbnail_grid_visible(true)
            .send(ReaderInput::SelectThumbnail(7))
            .assert_thumbnail_grid_visible(false)
            .assert_page(7, 12)
            .await_displayed_width(page_width(7));
    });
}

#[test]
fn escape_backs_out_one_state_at_a_time() {
    let books = comic(3);
    AppRobot::run(move |app| {
        app.launch(books.path(), &["--fullscreen", "comic"]);
        app.reader(0)
            .resize(800, 600)
            .activate("zoom-in")
            .activate("show-thumbnails")
            .activate("escape")
            .assert_thumbnail_grid_visible(false)
            .assert_zoomed(true)
            .activate("escape")
            .assert_zoomed(false)
            .assert_fullscreen(true)
            .activate("escape")
            .assert_fullscreen(false);
    });
}

#[test]
fn a_shortcut_closes_the_reader() {
    let books = comic(3);
    AppRobot::run(move |app| {
        app.launch(books.path(), &["comic"]);
        app.assert_shortcuts("win.close-reader", &["q"])
            .assert_shortcuts("win.toggle-fullscreen", &["F11", "f"]);
        app.reader(0).activate("close-reader");
        app.await_reader_count(0);
    });
}

#[test]
fn a_shortcut_turns_spreads_on_and_off() {
    let books = comic(3);
    AppRobot::run(move |app| {
        app.launch(books.path(), &["comic"]);
        let spread = |spread_mode| BookSettings {
            spread_mode,
            ..BookSettings::default()
        };
        app.reader(0)
            .activate("toggle-spread")
            .assert_settings(spread(SpreadMode::On))
            .activate("toggle-spread")
            .assert_settings(spread(SpreadMode::Off));
    });
}

#[test]
fn shortcuts_step_through_the_settings() {
    let books = comic(3);
    AppRobot::run(move |app| {
        app.launch(books.path(), &["comic"]);
        app.reader(0)
            .activate("cycle-direction")
            .activate("cycle-spread-mode")
            .activate("cycle-fit-mode")
            .activate("cycle-fit-mode")
            .assert_settings(BookSettings {
                direction: ReadingDirection::Ltr,
                spread_mode: SpreadMode::Auto,
                fit_mode: FitMode::Half,
                wide_single: false,
            })
            .activate("cycle-direction")
            .activate("cycle-spread-mode")
            .activate("cycle-spread-mode")
            .activate("cycle-fit-mode")
            .assert_settings(BookSettings::default());
    });
}

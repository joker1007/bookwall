//! Click zones and keyboard shortcuts taken from the configuration file.

mod fixtures;
mod robot;

use std::fs;

use bookwall_core::reader::{ClickZone, ReaderAction, Side};
use bookwall_viewer::reader::ReaderInput;
use robot::AppRobot;
use tempfile::TempDir;

fn comic(pages: usize) -> TempDir {
    let dir = TempDir::new().expect("tempdir");
    fixtures::write_image_dir(&dir.path().join("comic"), pages);
    dir
}

#[test]
fn click_zones_come_from_the_configuration() {
    let books = comic(20);
    let config = books.path().join("config.toml");
    fs::write(
        &config,
        "[click_zones]\nleft = \"none\"\nright = \"next-continuous\"\n",
    )
    .expect("writable");
    AppRobot::run_with_config(&config, move |app| {
        app.launch(books.path(), &["comic"]);
        app.reader(0)
            // Right-to-left: the forward zone is on the left.
            .send(ReaderInput::Click(ClickZone::Left))
            .assert_page(5, 20)
            .send(ReaderInput::Click(ClickZone::Right))
            .assert_page(5, 20);
    });
}

#[test]
fn assigning_a_click_zone_applies_to_every_window_and_is_saved() {
    let books = comic(9);
    fixtures::write_image_dir(&books.path().join("other"), 9);
    let config = books.path().join("config/config.toml");
    AppRobot::run_with_config(&config, {
        let cwd = books.path().to_owned();
        move |app| {
            app.launch(&cwd, &["comic", "other"]);
            app.reader(0).send(ReaderInput::AssignClickZone(
                Side::Right,
                ReaderAction::NextSingle,
            ));
            app.reader(1)
                .resize(800, 600)
                .activate("cycle-spread-mode")
                .activate("cycle-spread-mode")
                .send(ReaderInput::Click(ClickZone::Left))
                .assert_page(1, 9);
        }
    });
    AppRobot::run_with_config(&config, move |app| {
        app.launch(books.path(), &["comic"]);
        app.reader(0)
            .send(ReaderInput::Click(ClickZone::Left))
            .send(ReaderInput::Click(ClickZone::Left))
            .assert_page(2, 9);
    });
}

#[test]
fn shortcuts_come_from_the_configuration() {
    let dir = TempDir::new().expect("tempdir");
    let config = dir.path().join("config.toml");
    fs::write(
        &config,
        "[keys]\nnext-page = [\"j\", \"not a key\"]\ntoggle-menu = []\nquit = \"<Control>x\"\nbogus = \"b\"\n",
    )
    .expect("writable");
    AppRobot::run_with_config(&config, |app| {
        app.assert_shortcuts("win.next-page", &["j"])
            .assert_shortcuts("win.toggle-menu", &[])
            .assert_shortcuts("app.quit", &["<Control>x"])
            .assert_shortcuts(
                "win.previous-page",
                &["BackSpace", "<Shift>space", "Page_Up", "Up"],
            );
        assert_eq!(app.listed_keys("win.next-page"), ["j"]);
        assert!(app.listed_keys("win.toggle-menu").is_empty());
        assert_eq!(app.listed_keys("app.show-shortcuts"), ["<Control>question"]);
    });
}

#[test]
fn a_broken_configuration_falls_back_to_the_defaults() {
    let books = comic(3);
    let config = books.path().join("config.toml");
    fs::write(&config, "[click_zones\n").expect("writable");
    AppRobot::run_with_config(&config, move |app| {
        app.assert_shortcuts("win.next-page", &["space", "Page_Down", "Down"]);
        app.launch(books.path(), &["comic"]);
        app.reader(0)
            .send(ReaderInput::Click(ClickZone::Left))
            .assert_page(1, 3);
    });
}

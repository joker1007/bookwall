//! Spreads, fit modes, zoom and the menu of the page reader.

mod fixtures;
mod robot;

use bookwall_core::reader::{
    BookSettings, ClickZone, FitMode, HalfPart, HalfSlot, ReaderAction, ReadingDirection, Shown,
    Slot, SpreadMode,
};
use bookwall_viewer::reader::{ReaderInput, SettingChange};
use fixtures::write_wide_page;
use robot::AppRobot;
use tempfile::TempDir;

fn comic(pages: usize) -> TempDir {
    let dir = TempDir::new().expect("tempdir");
    fixtures::write_image_dir(&dir.path().join("comic"), pages);
    dir
}

#[test]
fn spread_shows_two_pages_and_steps_by_two() {
    let books = comic(6);
    AppRobot::run(move |app| {
        app.launch(books.path(), &["comic"]);
        app.reader(0)
            .resize(800, 600)
            .change_setting(SettingChange::SpreadMode(SpreadMode::On))
            .assert_shown(Shown::Pages(Slot::Pair(0, 1)))
            .await_drawn_pages(&[0, 1])
            .activate("next-page")
            .assert_shown(Shown::Pages(Slot::Pair(2, 3)))
            .await_drawn_pages(&[2, 3])
            .activate("go-left-single")
            .assert_page(3, 6)
            .activate("nudge-offset")
            .assert_shown(Shown::Pages(Slot::Pair(3, 4)))
            .await_drawn_pages(&[3, 4]);
    });
}

#[test]
fn auto_spread_follows_the_window_shape() {
    let books = comic(4);
    AppRobot::run(move |app| {
        app.launch(books.path(), &["comic"]);
        app.reader(0)
            .change_setting(SettingChange::SpreadMode(SpreadMode::Auto))
            .resize(900, 600)
            .assert_shown(Shown::Pages(Slot::Pair(0, 1)))
            .resize(500, 800)
            .assert_shown(Shown::Pages(Slot::Single(0)))
            .await_drawn_pages(&[0]);
    });
}

#[test]
fn wide_pages_stay_alone_in_a_spread_when_asked() {
    let books = comic(5);
    write_wide_page(&books.path().join("comic/002.png"));
    AppRobot::run(move |app| {
        app.launch(books.path(), &["comic"]);
        app.reader(0)
            .resize(800, 600)
            .change_setting(SettingChange::SpreadMode(SpreadMode::On))
            .change_setting(SettingChange::WideSingle(true))
            // Page 1 is found to be wide once it is loaded.
            .await_drawn_pages(&[0])
            .assert_shown(Shown::Pages(Slot::Single(0)))
            .activate("next-page")
            .assert_shown(Shown::Pages(Slot::Single(1)))
            .activate("next-page")
            .assert_shown(Shown::Pages(Slot::Pair(2, 3)));
    });
}

#[test]
fn half_fit_reads_a_wide_page_in_two_steps() {
    let books = comic(3);
    write_wide_page(&books.path().join("comic/001.png"));
    AppRobot::run(move |app| {
        app.launch(books.path(), &["comic"]);
        let half = |page, part| Shown::Half(HalfSlot { page, part });
        app.reader(0)
            .resize(600, 800)
            .change_setting(SettingChange::FitMode(FitMode::Half))
            .await_drawn_pages(&[0])
            .assert_shown(half(0, HalfPart::First))
            .activate("next-page")
            .assert_shown(half(0, HalfPart::Second))
            .assert_page(0, 3)
            .activate("next-page")
            .await_drawn_pages(&[1])
            .assert_shown(half(1, HalfPart::Whole));
    });
}

#[test]
fn zoom_resets_when_the_page_turns() {
    let books = comic(3);
    AppRobot::run(move |app| {
        app.launch(books.path(), &["comic"]);
        app.reader(0)
            .resize(800, 600)
            .await_drawn_pages(&[0])
            .activate("zoom-in")
            .assert_zoomed(true)
            .send(ReaderInput::Drag {
                from: (300.0, 300.0),
                to: (260.0, 300.0),
                dx: -40.0,
                dy: 0.0,
            })
            .assert_zoomed(true)
            .activate("zoom-reset")
            .assert_zoomed(false)
            .activate("zoom-in")
            .activate("next-page")
            .assert_zoomed(false);
    });
}

#[test]
fn clicks_turn_pages_by_side_and_the_center_toggles_the_menu() {
    let books = comic(3);
    AppRobot::run(move |app| {
        app.launch(books.path(), &["comic"]);
        app.reader(0)
            .assert_menu_visible(true)
            .send(ReaderInput::Click(ClickZone::Center))
            .assert_menu_visible(false)
            // Right-to-left: the left side is forward.
            .send(ReaderInput::Click(ClickZone::Left))
            .assert_page(1, 3)
            .send(ReaderInput::Click(ClickZone::Right))
            .assert_page(0, 3)
            .activate("toggle-menu")
            .assert_menu_visible(true);
    });
}

#[test]
fn pages_fit_between_the_bars_and_fill_the_window_without_them() {
    let books = comic(3);
    AppRobot::run(move |app| {
        app.launch(books.path(), &["comic"]);
        let reader = app.reader(0);
        let (page, bars) = reader.lay_out(800, 600);
        assert!(bars > 0, "the bars are shown");
        assert_eq!(page, 600 - bars);
        reader.activate("toggle-menu").assert_menu_visible(false);
        assert_eq!(reader.lay_out(800, 600), (600, 0));
    });
}

#[test]
fn fullscreen_hides_the_menu_until_asked() {
    let books = comic(3);
    AppRobot::run(move |app| {
        app.launch(books.path(), &["--fullscreen", "comic"]);
        app.reader(0)
            .assert_menu_visible(false)
            .activate("toggle-menu")
            .assert_menu_visible(true)
            .activate("toggle-fullscreen")
            .assert_menu_visible(true)
            .activate("toggle-fullscreen")
            .assert_menu_visible(false);
    });
}

#[test]
fn every_setting_is_restored_on_reopen() {
    let books = comic(8);
    let database = books.path().join("bookwall.db");
    let settings = BookSettings {
        direction: ReadingDirection::Ltr,
        spread_mode: SpreadMode::Auto,
        fit_mode: FitMode::Height,
        wide_single: true,
    };
    AppRobot::run_with_database(&database, {
        let cwd = books.path().to_owned();
        move |app| {
            app.launch(&cwd, &["comic"]);
            let reader = app.reader(0);
            reader
                .change_setting(SettingChange::Direction(settings.direction))
                .change_setting(SettingChange::SpreadMode(settings.spread_mode))
                .change_setting(SettingChange::FitMode(settings.fit_mode))
                .change_setting(SettingChange::WideSingle(settings.wide_single))
                .send(ReaderInput::Perform(ReaderAction::NextContinuous));
            reader.close();
        }
    });
    AppRobot::run_with_database(&database, move |app| {
        app.launch(books.path(), &["comic"]);
        app.reader(0).assert_page(5, 8).assert_settings(settings);
    });
}

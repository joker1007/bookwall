//! The details of a book: on a page of their own, and beside the feeds.

mod fixtures;
mod robot;

use bookwall_test_support::{Response, TestServer};
use bookwall_viewer::library::{Books, LibraryInput, ServerForm};
use robot::{AppRobot, LibraryRobot};
use serde_json::{Value, json};
use tempfile::TempDir;

const HEAD: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom" xmlns:pse="http://vaemendis.net/opds-pse/ns">"#;

const ROOT: &str = r#"<title>Bookwall</title><id>urn:bookwall:root</id>
<entry><title>Recent</title><id>urn:bookwall:nav:recent</id>
  <link rel="subsection" href="/opds/recent"/></entry>"#;

const LINKS: &str = r#"<link rel="https://bookwall.joker1007.net/rel/favorites" href="/opds/favorites"/>
<link rel="https://bookwall.joker1007.net/rel/collections" href="/opds/collections"/>"#;

const VOLUME_1: &str = r#"<entry><title>Vol 1</title><id>urn:bookwall:book:1</id>
  <author><name>Adams</name><uri>/opds/authors/4</uri></author>
  <author><name>Unlinked</name></author>
  <category term="SF"/>
  <link rel="related" href="/opds/series/7" title="Saga"/>
  <pse:link rel="http://vaemendis.net/opds-pse/stream" href="/opds/books/1/pages/{pageNumber}"
            pse:count="2"/></entry>"#;

const VOLUME_2: &str = r#"<entry><title>Vol 2</title><id>urn:bookwall:book:6</id>
  <link rel="related" href="/opds/series/7" title="Saga"/>
  <pse:link rel="http://vaemendis.net/opds-pse/stream" href="/opds/books/6/pages/{pageNumber}"
            pse:count="1"/></entry>"#;

const LOOSE: &str = r#"<entry><title>Loose</title><id>urn:bookwall:book:5</id>
  <pse:link rel="http://vaemendis.net/opds-pse/stream" href="/opds/books/5/pages/{pageNumber}"
            pse:count="1"/></entry>"#;

const ESSAYS: &str = r#"<entry><title>Essays</title><id>urn:bookwall:book:8</id>
  <pse:link rel="http://vaemendis.net/opds-pse/stream" href="/opds/books/8/pages/{pageNumber}"
            pse:count="1"/></entry>"#;

fn feed(title: &str, body: &str) -> Response {
    let id = format!("<title>{title}</title><id>urn:test:{title}</id>");
    Response::feed(&format!("{HEAD}{id}{LINKS}{body}</feed>"))
}

fn library_server() -> TestServer {
    TestServer::http(
        |request| match (request.method.as_str(), request.target.as_str()) {
            ("GET", "/opds") => Response::feed(&format!("{HEAD}{ROOT}</feed>")),
            ("GET", "/opds/recent") => feed("Recent", &format!("{VOLUME_1}{LOOSE}")),
            ("GET", "/opds/series/7") => feed("Saga", &format!("{VOLUME_1}{VOLUME_2}")),
            ("GET", "/opds/authors/4") => feed("Adams", &format!("{VOLUME_1}{ESSAYS}")),
            ("POST", "/opds/favorites") => Response::status(204),
            ("GET", target) => {
                let page = target
                    .strip_prefix("/opds/books/")
                    .and_then(|rest| rest.split_once("/pages/"))
                    .and_then(|(_, page)| page.parse().ok());
                page.map_or_else(
                    || Response::status(404),
                    |page| Response::new("image/png", fixtures::page_png(page)),
                )
            }
            _ => Response::status(404),
        },
    )
}

fn sent(server: &TestServer, method: &str, target: &str) -> Vec<Value> {
    let requests = server.requests();
    let matching = requests
        .iter()
        .filter(|request| request.method == method && request.target == target);
    matching
        .map(|request| serde_json::from_slice(&request.body).expect("a JSON document"))
        .collect()
}

fn fetched(server: &TestServer, target: &str) -> usize {
    let requests = server.requests();
    requests
        .iter()
        .filter(|request| request.target == target)
        .count()
}

fn browse<'a>(app: &'a AppRobot, server: &TestServer) -> LibraryRobot<'a> {
    let library = app.library();
    library.send(LibraryInput::AddServer).save(ServerForm {
        name: "Home".to_owned(),
        url: server.url("/opds"),
        ..ServerForm::default()
    });
    library.browse().open("Recent").await_feed();
    library
}

#[test]
fn the_details_of_a_book_in_a_series_list_its_volumes_and_lead_to_its_author() {
    AppRobot::run(|app| {
        let (cwd, server) = (TempDir::new().expect("tempdir"), library_server());
        app.launch(cwd.path(), &[]);
        let library = browse(app, &server);
        library.select(&["Vol 1"]);
        library.send(LibraryInput::ShowDetails(None)).await_feed();
        assert_eq!(library.feed_titles(), ["Home", "Recent", "Vol 1"]);
        assert_eq!(
            library.detailed_book().as_deref(),
            Some("urn:bookwall:book:1")
        );
        assert_eq!(library.entry_titles(), ["Vol 1", "Vol 2"]);
        assert_eq!(library.pane_title().as_deref(), Some("Vol 1"));

        library.send(LibraryInput::AddFavorites(Books::Shown));
        let notices = library.await_notices(1);
        assert_eq!(notices[0], "「Vol 1」をお気に入りに追加しました");
        assert_eq!(
            sent(&server, "POST", "/opds/favorites"),
            [json!({"book_ids": [1]})]
        );

        library.send(LibraryInput::ReadShown);
        app.await_reading("Vol 1");

        // An author the server gives no feed for leads nowhere.
        library.send(LibraryInput::OpenAuthor(1));
        assert_eq!(library.feed_titles(), ["Home", "Recent", "Vol 1"]);
        library.send(LibraryInput::OpenAuthor(0)).await_feed();
        assert_eq!(library.feed_titles(), ["Home", "Recent", "Vol 1", "Adams"]);
        assert_eq!(library.entry_titles(), ["Vol 1", "Essays"]);

        library.send(LibraryInput::CloseFeed);
        library.send(LibraryInput::OpenSeries).await_feed();
        assert_eq!(library.feed_titles(), ["Home", "Recent", "Vol 1", "Saga"]);

        // The volumes listed beside the details have details of their own.
        library.send(LibraryInput::CloseFeed);
        library.select(&["Vol 2"]);
        library.send(LibraryInput::ShowDetails(None)).await_feed();
        assert_eq!(
            library.detailed_book().as_deref(),
            Some("urn:bookwall:book:6")
        );
        assert_eq!(library.pane_title().as_deref(), Some("Vol 2"));
    });
}

#[test]
fn a_book_in_no_series_is_detailed_alone() {
    AppRobot::run(|app| {
        let (cwd, server) = (TempDir::new().expect("tempdir"), library_server());
        app.launch(cwd.path(), &[]);
        let library = browse(app, &server);
        let entry = library.entry("Loose");
        library.send(LibraryInput::ShowDetails(Some(entry)));
        assert_eq!(library.feed_titles(), ["Home", "Recent", "Loose"]);
        assert_eq!(library.pane_title().as_deref(), Some("Loose"));
        assert!(library.entry_titles().is_empty());

        library
            .send(LibraryInput::ReloadFeed)
            .send(LibraryInput::OpenSeries);
        assert_eq!(library.feed_titles(), ["Home", "Recent", "Loose"]);
        assert!(library.entry_titles().is_empty());
        assert_eq!(
            fetched(&server, "/opds/recent"),
            1,
            "nothing more is fetched"
        );
    });
}

#[test]
fn the_details_pane_follows_the_selection() {
    AppRobot::run(|app| {
        let (cwd, server) = (TempDir::new().expect("tempdir"), library_server());
        app.launch(cwd.path(), &[]);
        app.assert_shortcuts("win.show-details-pane", &["<Control>i"]);
        app.assert_shortcuts("win.show-details", &["<Alt>Return"]);
        let library = browse(app, &server);
        assert!(!library.details_pane());
        assert_eq!(library.pane_state(), None);

        library.send(LibraryInput::ToggleDetailsPane);
        assert!(library.details_pane());
        assert_eq!(library.pane_state().as_deref(), Some("empty"));
        library.select(&["Vol 1"]);
        assert_eq!(library.pane_title().as_deref(), Some("Vol 1"));
        library.select(&["Vol 1", "Loose"]);
        assert_eq!(library.pane_state().as_deref(), Some("many"));
        library.select(&["Loose"]);
        assert_eq!(library.pane_title().as_deref(), Some("Loose"));

        library.send(LibraryInput::ToggleDetailsPane);
        assert_eq!(library.pane_state(), None);
    });
}

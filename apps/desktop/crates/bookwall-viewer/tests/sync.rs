//! Keeping a server up to date with what is read, moving on to the next
//! book, and the book actions a Bookwall server offers.

mod fixtures;
mod robot;

use bookwall_core::catalog::SortOrder;
use bookwall_core::epub::{EpubCommand, EpubEvent};
use bookwall_core::reader::ReaderAction;
use bookwall_test_support::{Response, TestServer};
use bookwall_viewer::library::{Books, LibraryInput, ServerForm};
use bookwall_viewer::reader::ReaderInput;
use robot::{AppRobot, LibraryRobot, ReaderRobot};
use serde_json::{Value, json};
use tempfile::TempDir;

const HEAD: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom" xmlns:pse="http://vaemendis.net/opds-pse/ns">"#;

const ROOT: &str = r#"<title>Bookwall</title><id>urn:bookwall:root</id>
<link rel="https://bookwall.joker1007.net/rel/progress-sync" href="/opds/books/{bookId}/progress"/>
<entry><title>Recent</title><id>urn:bookwall:nav:recent</id>
  <link rel="subsection" href="/opds/recent"/></entry>"#;

const RECENT: &str = r#"<title>Recent</title><id>urn:bookwall:recent</id>
<link rel="https://bookwall.joker1007.net/rel/favorites" href="/opds/favorites"/>
<link rel="https://bookwall.joker1007.net/rel/collections" href="/opds/collections"/>
<entry><title>Comic</title><id>urn:bookwall:book:1</id>
  <pse:link rel="http://vaemendis.net/opds-pse/stream" href="/opds/books/1/pages/{pageNumber}"
            pse:count="3" pse:lastRead="2"/></entry>
<entry><title>Scan</title><id>urn:bookwall:book:3</id>
  <link rel="http://opds-spec.org/acquisition" href="/opds/books/3/file.pdf" type="application/pdf"/></entry>
<entry><title>Novel</title><id>urn:bookwall:book:2</id>
  <link rel="http://opds-spec.org/acquisition" href="/opds/books/2/file.epub" type="application/epub+zip"/></entry>"#;

const COLLECTIONS: &str = r#"<title>Collections</title><id>urn:bookwall:collections</id>
<entry><title>Read later</title><id>urn:bookwall:collection:3</id>
  <link rel="subsection" href="/opds/collections/3"/></entry>"#;

const NOVEL_PROGRESS: &str =
    r#"{"current_page":0,"last_read_at":null,"epub_cfi":"epubcfi(/6/4)","progress_fraction":0.4}"#;

const SERIES_RECENT: &str = r#"<title>Recent</title><id>urn:bookwall:recent</id>
<entry><title>Vol 1</title><id>urn:bookwall:book:1</id>
  <link rel="related" href="/opds/series/7" title="Saga"/>
  <pse:link rel="http://vaemendis.net/opds-pse/stream" href="/opds/books/1/pages/{pageNumber}"
            pse:count="2"/></entry>
<entry><title>Other</title><id>urn:bookwall:book:5</id>
  <pse:link rel="http://vaemendis.net/opds-pse/stream" href="/opds/books/5/pages/{pageNumber}"
            pse:count="1"/></entry>"#;

const SERIES: &str = r#"<title>Saga</title><id>urn:bookwall:series:7</id>
<entry><title>Vol 1</title><id>urn:bookwall:book:1</id>
  <link rel="related" href="/opds/series/7" title="Saga"/>
  <pse:link rel="http://vaemendis.net/opds-pse/stream" href="/opds/books/1/pages/{pageNumber}"
            pse:count="2"/></entry>
<entry><title>Vol 2</title><id>urn:bookwall:book:6</id>
  <link rel="related" href="/opds/series/7" title="Saga"/>
  <pse:link rel="http://vaemendis.net/opds-pse/stream" href="/opds/books/6/pages/{pageNumber}"
            pse:count="1"/></entry>"#;

fn feed(body: &str) -> Response {
    Response::feed(&format!("{HEAD}{body}</feed>"))
}

fn library_server() -> TestServer {
    TestServer::http(
        |request| match (request.method.as_str(), request.target.as_str()) {
            ("GET", "/opds") => feed(ROOT),
            ("GET", "/opds/recent") => feed(RECENT),
            ("GET", "/opds/collections") => feed(COLLECTIONS),
            ("GET", "/opds/books/2/file.epub") => Response::new("application/epub+zip", "an epub"),
            ("GET", "/opds/books/2/progress") => Response::new("application/json", NOVEL_PROGRESS),
            ("PUT", "/opds/books/1/progress" | "/opds/books/2/progress") => {
                Response::new("application/json", "{}")
            }
            ("POST", "/opds/favorites" | "/opds/collections/3/books") => Response::status(204),
            ("GET", target) => match target.strip_prefix("/opds/books/1/pages/") {
                Some(page) => {
                    let page = page.parse().expect("a page number");
                    Response::new("image/png", fixtures::page_png(page))
                }
                None => Response::status(404),
            },
            _ => Response::status(404),
        },
    )
}

/// A feed whose first book is a volume of a series listed apart.
fn series_server() -> TestServer {
    TestServer::http(|request| match request.target.as_str() {
        "/opds" => feed(ROOT),
        "/opds/recent" => feed(SERIES_RECENT),
        "/opds/series/7" => feed(SERIES),
        target => {
            let page = target
                .strip_prefix("/opds/books/")
                .and_then(|rest| rest.split_once("/pages/"))
                .and_then(|(_, page)| page.parse().ok());
            page.map_or_else(
                || Response::status(404),
                |page| Response::new("image/png", fixtures::page_png(page)),
            )
        }
    })
}

/// The JSON documents sent to `target` with `method`, oldest first.
fn sent(server: &TestServer, method: &str, target: &str) -> Vec<Value> {
    let requests = server.requests();
    let matching = requests
        .iter()
        .filter(|request| request.method == method && request.target == target);
    matching
        .map(|request| serde_json::from_slice(&request.body).expect("a JSON document"))
        .collect()
}

/// Registers `server` and opens its feed of recent books.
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

fn relocated(cfi: &str, fraction: f64) -> ReaderInput {
    ReaderInput::Epub(EpubEvent::Relocated {
        cfi: cfi.to_owned(),
        fraction,
    })
}

/// Reports what the page reports once it has loaded and opened the book.
fn open_epub(reader: &ReaderRobot) {
    let opened = EpubEvent::BookOpened {
        toc: Vec::new(),
        rtl: false,
    };
    reader
        .send(ReaderInput::Epub(EpubEvent::Ready))
        .send(ReaderInput::Epub(opened));
}

fn next(reader: &ReaderRobot) {
    reader.send(ReaderInput::Perform(ReaderAction::Next));
}

#[test]
fn the_page_read_is_sent_to_the_server() {
    AppRobot::run(|app| {
        let (cwd, server) = (TempDir::new().expect("tempdir"), library_server());
        app.launch(cwd.path(), &[]);
        let library = browse(app, &server);
        library.open("Comic");
        let reader = app.await_reading("Comic");
        reader.assert_page(1, 3).go_to(2).go_to(0);
        // Closing the window saves at once what waits to be saved.
        reader.close();
        app.await_sync();
        assert_eq!(
            sent(&server, "PUT", "/opds/books/1/progress"),
            [json!({"current_page": 0})]
        );

        // The server is behind what was read here last, which is where the book resumes.
        library.open("Comic");
        app.await_reading("Comic").assert_page(1, 3);
    });
}

#[test]
fn an_epub_resumes_where_the_server_knows_it_was_left() {
    AppRobot::run(|app| {
        let (cwd, server) = (TempDir::new().expect("tempdir"), library_server());
        app.launch(cwd.path(), &[]);
        let library = browse(app, &server);
        library.open("Novel");
        let reader = app.await_reading("Novel");
        open_epub(&reader);
        let opened_at = |reader: &ReaderRobot| {
            let commands = reader.epub_commands();
            commands.into_iter().find_map(|command| match command {
                EpubCommand::Open { cfi, .. } => Some(cfi),
                _ => None,
            })
        };
        assert_eq!(opened_at(&reader), Some(Some("epubcfi(/6/4)".to_owned())));

        reader.send(relocated("epubcfi(/6/8)", 0.6));
        reader.close();
        app.await_sync();
        assert_eq!(
            sent(&server, "PUT", "/opds/books/2/progress"),
            [json!({"epub_cfi": "epubcfi(/6/8)", "progress_fraction": 0.6})]
        );

        // What was read here is further than what the server answers with.
        library.open("Novel");
        let reader = app.await_reading("Novel");
        open_epub(&reader);
        assert_eq!(opened_at(&reader), Some(Some("epubcfi(/6/8)".to_owned())));
    });
}

#[test]
fn going_on_past_the_end_opens_the_next_book_of_the_feed() {
    AppRobot::run(|app| {
        let (cwd, server) = (TempDir::new().expect("tempdir"), library_server());
        app.launch(cwd.path(), &[]);
        let library = browse(app, &server);
        library.open("Comic");
        let reader = app.await_reading("Comic");
        next(&reader);
        reader.assert_page(2, 3);
        next(&reader);
        assert_eq!(reader.notices().len(), 1, "a first step past the end warns");

        // Moving away takes the warning back.
        reader.go_to(1);
        next(&reader);
        next(&reader);
        assert_eq!(reader.notices().len(), 2);
        app.assert_reader_count(1);

        // The book that follows cannot be read here, so the one after it opens.
        next(&reader);
        let reader = app.await_reading("Novel");
        open_epub(&reader);
        reader
            .send(ReaderInput::Epub(EpubEvent::ReachedEnd))
            .send(ReaderInput::Epub(EpubEvent::ReachedEnd));
        let notices = reader.await_notices(2);
        assert_eq!(notices[1], "次の本はありません");
        app.assert_reader_count(1);
    });
}

#[test]
fn a_click_selects_and_activating_an_entry_opens_it() {
    AppRobot::run(|app| {
        let (cwd, server) = (TempDir::new().expect("tempdir"), library_server());
        app.launch(cwd.path(), &[]);
        let library = browse(app, &server);
        library.select(&["Comic"]);
        app.assert_reader_count(0);
        library.activate("Comic");
        app.await_reading("Comic");
    });
}

#[test]
fn going_on_past_the_end_opens_the_next_volume_of_the_series() {
    AppRobot::run(|app| {
        let (cwd, server) = (TempDir::new().expect("tempdir"), series_server());
        app.launch(cwd.path(), &[]);
        let library = browse(app, &server);
        library.open("Vol 1");
        let reader = app.await_reading("Vol 1");
        reader.assert_page(0, 2);
        next(&reader);
        next(&reader);
        next(&reader);

        // The feed lists another book next, but the series goes on with this one.
        let reader = app.await_reading("Vol 2");
        app.assert_reader_count(1);
        next(&reader);
        next(&reader);
        let notices = reader.await_notices(2);
        assert_eq!(notices[1], "次の本はありません");
        app.await_reading("Vol 2");
    });
}

#[test]
fn going_on_past_the_end_opens_the_next_local_book() {
    let books = TempDir::new().expect("tempdir");
    fixtures::write_cbz(&books.path().join("vol 1.cbz"), 2);
    fixtures::write_cbz(&books.path().join("vol 2.cbz"), 3);
    AppRobot::run(move |app| {
        app.launch(books.path(), &["vol 1.cbz"]);
        let reader = app.reader(0);
        next(&reader);
        next(&reader);
        next(&reader);
        let reader = app.await_reading("vol 2.cbz");
        reader.assert_page(0, 3).go_to(2);
        next(&reader);
        next(&reader);
        let notices = reader.await_notices(2);
        assert_eq!(notices[1], "次の本はありません");
        app.await_reading("vol 2.cbz");
    });
}

#[test]
fn a_book_is_added_to_favorites_and_to_a_collection() {
    AppRobot::run(|app| {
        let (cwd, server) = (TempDir::new().expect("tempdir"), library_server());
        app.launch(cwd.path(), &[]);
        let library = browse(app, &server);
        library.select(&["Comic"]);
        assert_eq!(library.selected_titles(), ["Comic"]);
        library.send(LibraryInput::AddFavorites(Books::Selected));
        let notices = library.await_notices(1);
        assert_eq!(notices[0], "「Comic」をお気に入りに追加しました");

        library.select(&["Comic", "Novel"]);
        library.send(LibraryInput::AddFavorites(Books::Selected));
        let notices = library.await_notices(2);
        assert_eq!(notices[1], "2 冊をお気に入りに追加しました");
        assert_eq!(
            sent(&server, "POST", "/opds/favorites"),
            [json!({"book_ids": [1]}), json!({"book_ids": [1, 2]})]
        );

        library.send(LibraryInput::PickCollection(Books::Selected));
        assert_eq!(library.await_collections(), ["Read later"]);
        robot::await_released(&library.close_dialog());

        library.send(LibraryInput::PickCollection(Books::Selected));
        assert_eq!(library.await_collections(), ["Read later"]);
        library.send(LibraryInput::AddToCollection(0));
        let notices = library.await_notices(3);
        assert_eq!(notices[2], "2 冊を「Read later」に追加しました");
        assert_eq!(
            sent(&server, "POST", "/opds/collections/3/books"),
            [json!({"book_ids": [1, 2]})]
        );

        // Sorting the feed again keeps what is selected.
        library.send(LibraryInput::SetSort(SortOrder::Title));
        library.select(&["Novel"]);
        library.send(LibraryInput::SetSort(SortOrder::Newest));
        assert_eq!(library.selected_titles(), ["Novel"]);
    });
}

const SPLIT_RECENT: &str = r#"<title>Recent</title><id>urn:bookwall:recent</id>
<link rel="https://bookwall.joker1007.net/rel/progress" href="/opds/recent?view=progress"/>
<entry><title>Comic</title><id>urn:bookwall:book:1</id>
  <pse:link rel="http://vaemendis.net/opds-pse/stream" href="/opds/books/1/pages/{pageNumber}"
            pse:count="3"/></entry>"#;

/// A server that gives the progress apart from its feeds and keeps the page
/// sent to it last.
fn split_server() -> TestServer {
    let read = std::sync::Mutex::new(None::<u64>);
    TestServer::http(
        move |request| match (request.method.as_str(), request.target.as_str()) {
            ("GET", "/opds") => feed(ROOT),
            ("GET", "/opds/recent") => feed(SPLIT_RECENT),
            ("GET", "/opds/recent?view=progress") => {
                let read = *read.lock().expect("lock poisoned");
                let progress: Vec<Value> = read
                    .map(|page| json!({"book_id": 1, "current_page": page, "progress_fraction": 0.5}))
                    .into_iter()
                    .collect();
                Response::new(
                    "application/json",
                    json!({"progress": progress}).to_string(),
                )
            }
            ("PUT", "/opds/books/1/progress") => {
                let sent: Value = serde_json::from_slice(&request.body).expect("a JSON document");
                *read.lock().expect("lock poisoned") = sent["current_page"].as_u64();
                Response::new("application/json", "{}")
            }
            ("GET", target) => match target.strip_prefix("/opds/books/1/pages/") {
                Some(page) => {
                    let page = page.parse().expect("a page number");
                    Response::new("image/png", fixtures::page_png(page))
                }
                None => Response::status(404),
            },
            _ => Response::status(404),
        },
    )
}

#[test]
fn the_feed_shows_what_was_read_once_the_reader_is_closed() {
    AppRobot::run(|app| {
        let (cwd, server) = (TempDir::new().expect("tempdir"), split_server());
        app.launch(cwd.path(), &[]);
        let library = browse(app, &server);
        library.await_last_read("Comic", None);

        library.open("Comic");
        let reader = app.await_reading("Comic");
        reader.go_to(2);
        reader.close();

        library.await_last_read("Comic", Some(2));
        let feeds = server.requests();
        let feeds = feeds
            .iter()
            .filter(|request| request.target == "/opds/recent");
        assert_eq!(feeds.count(), 1, "the feed itself is not fetched again");
    });
}

//! Browsing a server's catalog and reading its books.

mod fixtures;
mod robot;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bookwall_core::catalog::SortOrder;
use bookwall_core::server::CertificatePolicy;
use bookwall_test_support::{Response, TestServer};
use bookwall_viewer::library::{AuthChoice, Layout, LibraryInput, ServerForm};
use robot::{AppRobot, LibraryRobot};
use tempfile::TempDir;

const HEAD: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom" xmlns:opds="http://opds-spec.org/2010/catalog"
      xmlns:pse="http://vaemendis.net/opds-pse/ns" xmlns:dc="http://purl.org/dc/elements/1.1/">"#;

const ROOT: &str = r#"<title>Bookwall</title><id>urn:bookwall:root</id>
<link rel="https://bookwall.joker1007.net/rel/progress-sync" href="/opds/books/{bookId}/progress"/>
<entry><title>Recent</title><id>urn:bookwall:nav:recent</id>
  <link rel="subsection" href="/opds/recent"/></entry>
<entry><title>Broken</title><id>urn:bookwall:nav:broken</id>
  <link rel="subsection" href="/opds/broken"/></entry>"#;

const COMIC: &str = r#"<entry><title>Comic 10</title><id>urn:bookwall:book:1</id>
  <author><name>Baker</name></author><published>2026-01-01T00:00:00Z</published>
  <link rel="http://opds-spec.org/acquisition" href="/opds/books/1/file.cbz" type="application/vnd.comicbook+zip"/>
  <link rel="http://opds-spec.org/image/thumbnail" href="/covers/1.png"/>
  <pse:link rel="http://vaemendis.net/opds-pse/stream" href="/opds/books/1/pages/{pageNumber}"
            pse:count="3" pse:lastRead="2"/></entry>"#;
const NOVEL: &str = r#"<entry><title>A Novel</title><id>urn:bookwall:book:2</id>
  <author><name>Adams</name></author><published>2026-01-03T00:00:00Z</published>
  <dc:format>application/epub+zip</dc:format>
  <link rel="http://opds-spec.org/acquisition" href="/opds/books/2/file.epub" type="application/epub+zip"/></entry>"#;
const SCROLL: &str = r#"<entry><title>Comic 2</title><id>urn:bookwall:book:3</id>
  <published>2026-01-02T00:00:00Z</published>
  <link rel="http://opds-spec.org/acquisition" href="/opds/books/3/file.pdf" type="application/pdf"/></entry>"#;

fn feed(body: &str) -> Response {
    Response::feed(&format!("{HEAD}{body}</feed>"))
}

/// A Bookwall-like server for `reader` with the password `secret`.
fn library_server() -> TestServer {
    TestServer::http(|request| {
        if request.header("authorization") != Some("Basic cmVhZGVyOnNlY3JldA==") {
            return Response::status(401);
        }
        let facet = r#"<link rel="http://opds-spec.org/facet" href="/opds/recent?unread=1"
            title="Unread" opds:facetGroup="Show"/>"#;
        let recent = format!("<title>Recent</title><id>urn:bookwall:recent</id>{facet}");
        match request.target.as_str() {
            "/opds" => feed(ROOT),
            "/opds/recent" => feed(&format!("{recent}{COMIC}{NOVEL}{SCROLL}")),
            "/opds/recent?unread=1" => feed(&format!("{recent}{NOVEL}")),
            "/covers/1.png" => Response::new("image/png", fixtures::page_png(0)),
            "/opds/books/2/file.epub" => Response::new("application/epub+zip", "an epub"),
            target => match target.strip_prefix("/opds/books/1/pages/") {
                Some(page) => {
                    let page = page.parse().expect("a page number");
                    Response::new("image/png", fixtures::page_png(page))
                }
                None => Response::status(404),
            },
        }
    })
}

fn requests_for(server: &TestServer, target: &str) -> usize {
    let requests = server.requests();
    requests
        .iter()
        .filter(|request| request.target == target)
        .count()
}

/// Registers `server` and opens its catalog.
fn browse<'a>(app: &'a AppRobot, server: &TestServer) -> LibraryRobot<'a> {
    let library = app.library();
    library.send(LibraryInput::AddServer).save(ServerForm {
        name: "Home".to_owned(),
        url: server.url("/opds"),
        auth: AuthChoice::Basic,
        username: "reader".to_owned(),
        secret: Some("secret".to_owned()),
        certificates: CertificatePolicy::Verify,
        auto_connect: false,
    });
    app.await_secret(library.server().id, Some("secret"));
    library.browse();
    library
}

#[test]
fn feeds_are_browsed_down_and_back() {
    AppRobot::run(|app| {
        let (cwd, server) = (TempDir::new().expect("tempdir"), library_server());
        app.launch(cwd.path(), &[]);
        let library = browse(app, &server);
        assert_eq!(library.feed_titles(), ["Home"]);
        assert_eq!(library.entry_titles(), ["Recent", "Broken"]);
        assert_eq!(
            library.server().progress_sync.as_deref(),
            Some("/opds/books/{bookId}/progress"),
            "the root feed says where progress is synced"
        );

        library.open("Recent").await_feed();
        assert_eq!(library.feed_titles(), ["Home", "Recent"]);
        assert_eq!(library.entry_titles(), ["Comic 10", "A Novel", "Comic 2"]);
        library.send(LibraryInput::SetSort(SortOrder::Title));
        assert_eq!(library.entry_titles(), ["A Novel", "Comic 2", "Comic 10"]);
        library.send(LibraryInput::SetSort(SortOrder::Newest));
        assert_eq!(library.entry_titles(), ["A Novel", "Comic 2", "Comic 10"]);
        library.send(LibraryInput::SetSort(SortOrder::Author));
        assert_eq!(library.entry_titles(), ["A Novel", "Comic 10", "Comic 2"]);

        library.send(LibraryInput::OpenFacet(0)).await_feed();
        assert_eq!(library.feed_titles(), ["Home", "Recent"]);
        assert_eq!(library.entry_titles(), ["A Novel"]);

        library.send(LibraryInput::CloseFeed);
        assert_eq!(library.feed_titles(), ["Home"]);
        library.open("Broken").await_feed();
        let failure = library.feed_failure().expect("the feed is missing");
        assert!(failure.contains("HTTP 404"), "{failure}");

        library
            .send(LibraryInput::CloseFeed)
            .send(LibraryInput::CloseFeed);
        assert_eq!(library.feed_titles(), [] as [&str; 0]);
    });
}

#[test]
fn editing_the_server_being_browsed_connects_again_with_what_was_saved() {
    AppRobot::run(|app| {
        let (cwd, server) = (TempDir::new().expect("tempdir"), library_server());
        app.launch(cwd.path(), &[]);
        let library = browse(app, &server);
        library.open("Recent").await_feed();

        let saved = library.server();
        library
            .send(LibraryInput::EditServer(saved.id))
            .save(ServerForm {
                secret: Some("wrong".to_owned()),
                ..ServerForm::of(&saved)
            });
        app.await_secret(saved.id, Some("wrong"));
        library.await_feed();
        assert_eq!(library.feed_titles(), ["Home"]);
        let failure = library.feed_failure().expect("the new password is refused");
        assert!(failure.contains("認証に失敗しました"), "{failure}");
    });
}

#[test]
fn a_feed_is_narrowed_down_to_the_entries_holding_every_word_typed() {
    AppRobot::run(|app| {
        let (cwd, server) = (TempDir::new().expect("tempdir"), library_server());
        app.launch(cwd.path(), &[]);
        let library = browse(app, &server);
        library.open("Recent").await_feed();
        library.send(LibraryInput::SetSort(SortOrder::Title));

        library
            .filter("comic")
            .assert_shown(&["Comic 2", "Comic 10"]);
        library.filter("BAKER").assert_shown(&["Comic 10"]);
        library.filter("comic adams").assert_shown(&[]);
        library
            .filter("")
            .assert_shown(&["A Novel", "Comic 2", "Comic 10"]);

        library.filter("comic");
        library.send(LibraryInput::SetSort(SortOrder::Newest));
        library.assert_shown(&["Comic 2", "Comic 10"]);
        library.send(LibraryInput::ReloadFeed).await_feed();
        library.assert_shown(&["Comic 2", "Comic 10"]);
    });
}

#[test]
fn a_streamed_book_opens_where_the_server_says_it_was_left() {
    AppRobot::run(|app| {
        let (cwd, server) = (TempDir::new().expect("tempdir"), library_server());
        app.launch(cwd.path(), &[]);
        let library = browse(app, &server);
        library.open("Recent").await_feed().open("Comic 10");
        app.await_reader_count(1);
        let reader = app.reader(0);
        reader
            .assert_remote_book("urn:bookwall:book:1", "Comic 10")
            .assert_page(1, 3);
        assert_eq!(reader.await_page_size().0, fixtures::page_width(1));

        // Opening it again raises the window that reads it.
        library.open("Comic 10");
        app.assert_reader_count(1);

        // The position kept here wins over the server's when the book is reopened.
        reader.go_to(2);
        assert_eq!(reader.await_page_size().0, fixtures::page_width(2));
        reader.close();
        library.open("Comic 10");
        app.await_reader_count(1);
        app.reader(0).assert_page(2, 3);
        assert_eq!(app.reader(0).await_page_size().0, fixtures::page_width(2));
        assert_eq!(
            requests_for(&server, "/opds/books/1/pages/2"),
            1,
            "pages are kept on disk"
        );
    });
}

#[test]
fn opening_a_book_far_in_fetches_only_the_pages_around_where_it_was_left() {
    AppRobot::run(|app| {
        let entry = r#"<entry><title>Long</title><id>urn:bookwall:book:5</id>
  <pse:link rel="http://vaemendis.net/opds-pse/stream" href="/opds/books/5/pages/{pageNumber}"
            pse:count="60" pse:lastRead="50"/></entry>"#;
        let server = TestServer::http(move |request| match request.target.as_str() {
            "/opds" => feed(ROOT),
            "/opds/recent" => feed(&format!("<title>Recent</title><id>urn:r</id>{entry}")),
            target => match target.strip_prefix("/opds/books/5/pages/") {
                Some(page) => {
                    let page = page.parse().expect("a page number");
                    Response::new("image/png", fixtures::page_png(page))
                }
                None => Response::status(404),
            },
        });
        let cwd = TempDir::new().expect("tempdir");
        app.launch(cwd.path(), &[]);
        let library = app.library();
        library.send(LibraryInput::AddServer).save(ServerForm {
            name: "Home".to_owned(),
            url: server.url("/opds"),
            auth: AuthChoice::None,
            username: String::new(),
            secret: None,
            certificates: CertificatePolicy::Verify,
            auto_connect: false,
        });
        library.browse();
        library.open("Recent").await_feed().open("Long");
        app.await_reader_count(1);
        app.reader(0).assert_page(49, 60).await_page_size();
        let early = (0..40)
            .filter(|page| requests_for(&server, &format!("/opds/books/5/pages/{page}")) > 0)
            .count();
        assert_eq!(early, 0, "pages far from the one shown are not fetched");
    });
}

#[test]
fn an_epub_is_downloaded_and_opened() {
    AppRobot::run(|app| {
        let (cwd, server) = (TempDir::new().expect("tempdir"), library_server());
        app.launch(cwd.path(), &[]);
        let library = browse(app, &server);
        library.open("Recent").await_feed().open("A Novel");
        app.await_reader_count(1);
        app.reader(0)
            .assert_remote_book("urn:bookwall:book:2", "A Novel")
            .assert_no_pages();
        library.await_book_cached("urn:bookwall:book:2");
        assert!(!library.is_book_cached("urn:bookwall:book:1"));
        assert_eq!(app.reader(0).epub_commands(), []);

        library.open("Comic 2");
        let notices = library.await_notices(2);
        assert!(notices[0].contains("ダウンロード"), "{notices:?}");
        assert!(notices[1].contains("開けない形式"), "{notices:?}");
        app.assert_reader_count(1);
    });
}

#[test]
fn a_closed_feed_lets_go_of_its_widgets() {
    AppRobot::run(|app| {
        let (cwd, server) = (TempDir::new().expect("tempdir"), library_server());
        app.launch(cwd.path(), &[]);
        let library = browse(app, &server);
        library.open("Recent").await_feed();
        let tree = library.await_feed_tree();
        library.send(LibraryInput::CloseFeed);
        robot::await_released(&tree);
    });
}

#[test]
fn covers_are_fetched_when_asked_for() {
    AppRobot::run(|app| {
        let (cwd, server) = (TempDir::new().expect("tempdir"), library_server());
        app.launch(cwd.path(), &[]);
        let library = browse(app, &server);
        library.open("Recent").await_feed();
        let cover = server.url("/covers/1.png");
        library.await_cover(&cover).await_cover(&cover);
        assert_eq!(library.cache_usage(), "キャッシュ 0 MiB / 64 MiB");
        assert_eq!(requests_for(&server, "/covers/1.png"), 1);
    });
}

#[test]
fn the_layout_is_kept_across_runs() {
    let home = TempDir::new().expect("tempdir");
    let database = home.path().join("bookwall.db");
    AppRobot::run_with_database(&database, {
        let cwd = home.path().to_owned();
        move |app| {
            app.launch(&cwd, &[]);
            app.library()
                .assert_layout(Layout::Grid)
                .send(LibraryInput::ToggleLayout)
                .assert_layout(Layout::List);
        }
    });
    AppRobot::run_with_database(&database, move |app| {
        app.launch(home.path(), &[]);
        app.library().assert_layout(Layout::List);
    });
}

#[test]
fn a_failed_feed_can_be_loaded_again() {
    AppRobot::run(|app| {
        let cwd = TempDir::new().expect("tempdir");
        let up = Arc::new(AtomicBool::new(false));
        let server = TestServer::http({
            let up = Arc::clone(&up);
            move |_| {
                if up.load(Ordering::Relaxed) {
                    feed(ROOT)
                } else {
                    Response::status(503)
                }
            }
        });
        app.launch(cwd.path(), &[]);
        let library = app.library();
        library.send(LibraryInput::AddServer).save(ServerForm {
            name: "Home".to_owned(),
            url: server.url("/opds"),
            ..ServerForm::default()
        });
        library.browse();
        let failure = library.feed_failure().expect("the server is down");
        assert!(failure.contains("HTTP 503"), "{failure}");

        up.store(true, Ordering::Relaxed);
        library.send(LibraryInput::ReloadFeed).await_feed();
        assert_eq!(library.feed_failure(), None);
        assert_eq!(library.entry_titles(), ["Recent", "Broken"]);

        // Deleting the server being browsed leaves its catalog.
        let id = library.server().id;
        library.send(LibraryInput::DeleteServer(id));
        assert_eq!(library.feed_titles(), [] as [&str; 0]);
    });
}

/// A server whose root feed leads where a Bookwall server's does.
fn sectioned_server() -> TestServer {
    TestServer::http(|request| {
        let entry = |title: &str, id: &str, href: &str| {
            format!(
                r#"<entry><title>{title}</title><id>{id}</id><link rel="subsection" href="{href}"/></entry>"#
            )
        };
        let root = [
            entry("Recent", "urn:bookwall:recent", "/opds/recent"),
            entry(
                "Recently Read",
                "urn:bookwall:recent-reads",
                "/opds/recent-reads",
            ),
            entry("All Libraries", "urn:bookwall:libraries", "/opds/libraries"),
            entry("Authors", "urn:bookwall:authors", "/opds/authors"),
            entry("Elsewhere", "urn:example:elsewhere", "/opds/elsewhere"),
        ]
        .concat();
        let libraries = [
            entry("Comics", "urn:bookwall:library:1", "/opds/libraries/1"),
            entry("Novels", "urn:bookwall:library:2", "/opds/libraries/2"),
        ]
        .concat();
        match request.target.as_str() {
            "/opds" => feed(&format!(
                "<title>Bookwall</title><id>urn:bookwall:root</id>{root}"
            )),
            "/opds/libraries" => feed(&format!(
                "<title>Libraries</title><id>urn:bookwall:libraries</id>{libraries}"
            )),
            "/opds/recent-reads" => feed(&format!(
                "<title>Recently Read</title><id>urn:bookwall:recent-reads</id>{COMIC}"
            )),
            "/opds/libraries/2" => feed(&format!(
                "<title>Novels</title><id>urn:bookwall:library:2</id>{NOVEL}"
            )),
            _ => Response::status(404),
        }
    })
}

#[test]
fn the_sidebar_leads_to_the_sections_of_the_catalog_and_its_libraries() {
    AppRobot::run(|app| {
        let (cwd, server) = (TempDir::new().expect("tempdir"), sectioned_server());
        app.launch(cwd.path(), &[]);
        let library = browse(app, &server);
        library.await_sections(7);
        assert_eq!(
            library.section_titles(),
            [
                "トップ",
                "最近追加された本",
                "最近読んだ本",
                "著者",
                "Elsewhere",
                "Comics",
                "Novels"
            ]
        );
        assert_eq!(library.current_section().as_deref(), Some("トップ"));

        library.open_section("最近読んだ本").await_feed();
        assert_eq!(library.feed_titles(), ["Home", "最近読んだ本"]);
        assert_eq!(library.entry_titles(), ["Comic 10"]);
        assert_eq!(library.current_section().as_deref(), Some("最近読んだ本"));

        library.open_section("Novels").await_feed();
        assert_eq!(library.feed_titles(), ["Home", "Novels"]);
        assert_eq!(library.entry_titles(), ["A Novel"]);

        library.open_section("トップ");
        assert_eq!(library.feed_titles(), ["Home"]);
    });
}

#[test]
fn the_sidebar_is_shown_or_hidden_by_its_action() {
    AppRobot::run(|app| {
        let (cwd, server) = (TempDir::new().expect("tempdir"), sectioned_server());
        app.launch(cwd.path(), &[]);
        let library = browse(app, &server);
        assert!(library.sidebar());
        app.assert_shortcuts("win.show-sidebar", &["F9"]);
        library.send(LibraryInput::ToggleSidebar);
        assert!(!library.sidebar());
        library.send(LibraryInput::ToggleSidebar);
        assert!(library.sidebar());
    });
}

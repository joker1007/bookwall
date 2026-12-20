//! Talking to OPDS servers over HTTP and HTTPS.

use std::sync::Arc;

use bookwall_core::catalog::Catalog;
use bookwall_core::disk_cache::DiskCache;
use bookwall_core::epub::EpubPosition;
use bookwall_core::opds::Book;
use bookwall_core::remote::{Remote, RemoteError};
use bookwall_core::server::{Auth, CertificatePolicy, Server, ServerId, ServerProfile};
use bookwall_core::source::PageSource;
use bookwall_core::sync::{Progress, ProgressPusher, ProgressSync, ServerProgress, SyncActivity};
use bookwall_test_support::{Request, Response, TestServer};
use tempfile::TempDir;
use url::Url;

const ROOT_FEED: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom">
  <title>Bookwall</title><id>urn:bookwall:root</id>
  <entry><title>Recent</title><id>urn:bookwall:nav:recent</id><link rel="subsection" href="/opds/recent"/></entry>
</feed>"#;

/// `reader:secret` in Base64.
const BASIC_READER: &str = "Basic cmVhZGVyOnNlY3JldA==";

fn profile(server: &TestServer, auth: Auth, certificates: CertificatePolicy) -> ServerProfile {
    ServerProfile::new("Test", &server.url("/opds"), auth, certificates).expect("a valid profile")
}

fn url(server: &TestServer, path: &str) -> Url {
    Url::parse(&server.url(path)).expect("a valid URL")
}

fn basic() -> Auth {
    Auth::Basic {
        username: "reader".to_owned(),
    }
}

/// Serves the root feed to requests that carry `authorization`.
fn guarded(authorization: &'static str) -> impl Fn(&Request) -> Response + Send + Sync + 'static {
    move |request| {
        if request.header("authorization") == Some(authorization) {
            Response::feed(ROOT_FEED)
        } else {
            Response::status(401)
        }
    }
}

#[test]
fn a_feed_is_fetched_with_basic_credentials() {
    let server = TestServer::http(guarded(BASIC_READER));
    let profile = profile(&server, basic(), CertificatePolicy::Verify);

    let remote = Remote::new(&profile, Some("secret")).expect("a client");
    let feed = remote.feed(profile.base_url()).expect("the feed is served");
    assert_eq!(feed.title, "Bookwall");
    assert_eq!(feed.entries.len(), 1);

    let wrong = Remote::new(&profile, Some("wrong")).expect("a client");
    assert!(matches!(
        wrong.feed(profile.base_url()),
        Err(RemoteError::Unauthorized)
    ));
}

#[test]
fn a_feed_is_fetched_with_a_bearer_token() {
    let server = TestServer::http(guarded("Bearer token-1"));
    let profile = profile(&server, Auth::Bearer, CertificatePolicy::Verify);
    let remote = Remote::new(&profile, Some("token-1")).expect("a client");
    assert!(remote.feed(profile.base_url()).is_ok());
}

#[test]
fn failures_say_what_went_wrong() {
    let server = TestServer::http(|request| match request.target.as_str() {
        "/opds" => Response::new("text/html", "<html><body>Sign in</body></html>"),
        "/cover.jpg" => Response::new("image/jpeg", [1_u8, 2, 3]),
        _ => Response::status(404),
    });
    let profile = profile(&server, Auth::None, CertificatePolicy::Verify);
    let remote = Remote::new(&profile, None).expect("a client");

    assert!(matches!(
        remote.feed(profile.base_url()),
        Err(RemoteError::Feed(_))
    ));
    assert!(matches!(
        remote.feed(&url(&server, "/missing")),
        Err(RemoteError::Status(404))
    ));
    assert_eq!(
        remote.bytes(&url(&server, "/cover.jpg")).expect("served"),
        [1, 2, 3]
    );

    let port = {
        let gone = TestServer::http(|_| Response::status(200));
        url(&gone, "/opds")
    };
    assert!(matches!(remote.feed(&port), Err(RemoteError::Connect(_))));
}

#[test]
fn a_self_signed_certificate_is_accepted_only_when_allowed() {
    let server = TestServer::https(guarded(BASIC_READER));

    let strict = profile(&server, basic(), CertificatePolicy::Verify);
    let remote = Remote::new(&strict, Some("secret")).expect("a client");
    let refused = remote.feed(strict.base_url());
    assert!(
        matches!(
            refused,
            Err(RemoteError::Connect(_) | RemoteError::Transport(_))
        ),
        "an unknown certificate is refused: {refused:?}"
    );
    assert_eq!(
        server.requests(),
        [],
        "nothing is sent over an untrusted connection"
    );

    let relaxed = profile(&server, basic(), CertificatePolicy::AcceptInvalid);
    let remote = Remote::new(&relaxed, Some("secret")).expect("a client");
    let feed = remote.feed(relaxed.base_url()).expect("the feed is served");
    assert_eq!(feed.title, "Bookwall");
}

#[test]
fn credentials_and_relaxed_certificates_stay_with_the_server() {
    let elsewhere = TestServer::https(|_| Response::new("image/jpeg", [9_u8]));
    let plain_elsewhere = TestServer::http(|_| Response::new("image/jpeg", [9_u8]));
    let redirect_target = plain_elsewhere.url("/stolen");
    let server = TestServer::https(move |request| match request.target.as_str() {
        "/away" => Response::redirect(&redirect_target),
        "/moved" => Response::redirect("/opds"),
        _ => Response::feed(ROOT_FEED),
    });
    let profile = profile(&server, basic(), CertificatePolicy::AcceptInvalid);
    let remote = Remote::new(&profile, Some("secret")).expect("a client");

    // Another host is not trusted with an invalid certificate...
    assert!(remote.bytes(&url(&elsewhere, "/cover.jpg")).is_err());
    // ...and is not sent the credentials.
    assert_eq!(
        remote
            .bytes(&url(&plain_elsewhere, "/cover.jpg"))
            .expect("served"),
        [9]
    );
    let seen = plain_elsewhere.requests();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].header("authorization"), None);

    assert!(
        remote.feed(&url(&server, "/moved")).is_ok(),
        "redirects within the server are followed"
    );
    assert!(
        remote.feed(&url(&server, "/away")).is_err(),
        "redirects to another site are not"
    );
    assert_eq!(plain_elsewhere.requests().len(), 1);
}

#[test]
fn a_server_that_moved_to_https_is_followed_with_the_credentials() {
    let secure = TestServer::https(|request| match request.target.as_str() {
        "/opds" => Response::feed(ROOT_FEED),
        _ => Response::redirect("/opds"),
    });
    let moved = secure.url("/moved");
    let plain = TestServer::http(move |_| Response::redirect(&moved));
    let profile = profile(&plain, basic(), CertificatePolicy::AcceptInvalid);
    let remote = Remote::new(&profile, Some("secret")).expect("a client");

    let feed = remote.feed(profile.base_url()).expect("followed to https");
    assert_eq!(feed.title, "Bookwall");
    let seen = secure.requests();
    assert_eq!(seen.len(), 2, "and on within the https server");
    assert!(
        seen.iter()
            .all(|request| request.header("authorization").is_some())
    );

    // What the feed links to over https is the server's as well.
    assert!(remote.feed(&url(&secure, "/opds")).is_ok());
    assert!(secure.requests()[2].header("authorization").is_some());
}

const BOOKS_FEED: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom" xmlns:pse="http://vaemendis.net/opds-pse/ns">
  <title>Recent</title><id>urn:bookwall:recent</id>
  <link rel="next" href="/opds/recent?page=2"/>
  <entry><title>Comic</title><id>urn:bookwall:book:1</id>
    <link rel="http://opds-spec.org/acquisition" href="/opds/books/1/file.cbz" type="application/vnd.comicbook+zip"/>
    <pse:link rel="http://vaemendis.net/opds-pse/stream" href="/opds/books/1/pages/{pageNumber}" pse:count="3"/>
  </entry>
</feed>"#;

const MORE_BOOKS_FEED: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom">
  <title>Recent</title><id>urn:bookwall:recent</id>
  <entry><title>Novel</title><id>urn:bookwall:book:2</id>
    <link rel="http://opds-spec.org/acquisition" href="/opds/books/2/file.epub" type="application/epub+zip"/>
  </entry>
</feed>"#;

/// A 2x1 PNG.
fn png() -> Vec<u8> {
    let mut encoded = Vec::new();
    image::RgbImage::new(2, 1)
        .write_to(
            &mut std::io::Cursor::new(&mut encoded),
            image::ImageFormat::Png,
        )
        .expect("a PNG encodes");
    encoded
}

fn library_server() -> TestServer {
    let page = png();
    TestServer::http(move |request| match request.target.as_str() {
        "/opds/recent" => Response::feed(BOOKS_FEED),
        "/opds/recent?page=2" => Response::feed(MORE_BOOKS_FEED),
        "/opds/books/1/pages/0" | "/opds/books/1/pages/1" | "/covers/1.png" => {
            Response::new("image/png", page.clone())
        }
        "/opds/books/2/file.epub" => Response::new("application/epub+zip", "an epub"),
        _ => Response::status(404),
    })
}

fn catalog(server: &TestServer, cache: &TempDir) -> Arc<Catalog> {
    let profile = profile(server, Auth::None, CertificatePolicy::Verify);
    let remote = Remote::new(&profile, None).expect("a client");
    let cache = DiskCache::open(cache.path(), 1 << 20).expect("a cache");
    Arc::new(Catalog::new(ServerId::new(7), remote, Arc::new(cache)))
}

fn requests_for(server: &TestServer, target: &str) -> usize {
    let requests = server.requests();
    requests
        .iter()
        .filter(|request| request.target == target)
        .count()
}

#[test]
fn a_split_feed_is_fetched_whole() {
    let (server, cache) = (library_server(), TempDir::new().expect("tempdir"));
    let catalog = catalog(&server, &cache);
    let feed = catalog.feed(&url(&server, "/opds/recent")).expect("served");
    let titles: Vec<&str> = feed.books().map(|book| book.title.as_str()).collect();
    assert_eq!(titles, ["Comic", "Novel"]);
    assert_eq!(feed.links.next, None);
}

#[test]
fn pages_and_covers_are_fetched_once_and_then_read_from_disk() {
    let (server, cache) = (library_server(), TempDir::new().expect("tempdir"));
    let feed_url = url(&server, "/opds/recent");
    let pages = {
        let catalog = catalog(&server, &cache);
        let feed = catalog.feed(&feed_url).expect("served");
        let comic: &Book = feed.books().next().expect("a comic");
        let source = catalog
            .page_source(&feed_url, comic)
            .expect("the comic streams");
        assert_eq!(source.page_count(), 3);
        let page = source.load_page(1).expect("page 1 loads");
        assert_eq!((page.width, page.height), (2, 1));
        assert!(source.load_page(1).is_ok());
        assert!(source.load_page(2).is_err(), "the server has no page 2");
        assert!(source.load_page(3).is_err(), "page 3 is out of range");

        let cover = url(&server, "/covers/1.png");
        assert_eq!(catalog.cover(&cover).expect("served"), png());
        assert_eq!(catalog.cover(&cover).expect("cached"), png());
        comic.pages.clone().expect("pages")
    };
    assert_eq!(requests_for(&server, "/opds/books/1/pages/1"), 1);
    assert_eq!(requests_for(&server, "/covers/1.png"), 1);

    // The cache outlives the process that filled it.
    let catalog = catalog(&server, &cache);
    let source = bookwall_core::source::RemotePageSource::new(
        Arc::clone(&catalog),
        feed_url,
        "urn:bookwall:book:1".to_owned(),
        pages,
    );
    assert!(source.load_page(1).is_ok());
    assert_eq!(requests_for(&server, "/opds/books/1/pages/1"), 1);
}

#[test]
fn a_book_file_is_downloaded_once() {
    let (server, cache) = (library_server(), TempDir::new().expect("tempdir"));
    let catalog = catalog(&server, &cache);
    let feed_url = url(&server, "/opds/recent");
    let feed = catalog.feed(&feed_url).expect("served");
    let novel = feed.books().nth(1).expect("a novel");

    let path = catalog.book_file(&feed_url, novel).expect("downloaded");
    assert_eq!(std::fs::read(&path).expect("readable"), b"an epub");
    assert_eq!(catalog.book_file(&feed_url, novel).expect("kept"), path);
    assert_eq!(requests_for(&server, "/opds/books/2/file.epub"), 1);

    let comic = feed.books().next().expect("a comic");
    assert!(
        catalog.book_file(&feed_url, comic).is_err(),
        "the server has no such file"
    );
    assert_eq!(catalog.cache().size(), 7, "a failed download keeps nothing");
}

const ONE_BOOK_FEED: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom">
  <title>Recent</title><id>urn:bookwall:recent</id>
  <entry><title>Novel</title><id>urn:bookwall:book:5</id>
    <link rel="http://opds-spec.org/acquisition" href="/opds/books/5/file.epub" type="application/epub+zip"/></entry>
</feed>"#;

/// Bodies sent to `target` with `method`, oldest first.
fn sent(server: &TestServer, method: &str, target: &str) -> Vec<String> {
    let requests = server.requests();
    let matching = requests
        .iter()
        .filter(|request| request.method == method && request.target == target);
    matching
        .map(|request| String::from_utf8_lossy(&request.body).into_owned())
        .collect()
}

fn json(body: &str) -> serde_json::Value {
    serde_json::from_str(body).expect("a JSON document")
}

#[test]
fn progress_is_sent_to_and_read_from_the_server() {
    let server = TestServer::http(|request| match request.target.as_str() {
        "/opds/recent" => Response::feed(ONE_BOOK_FEED),
        "/opds/books/5/progress" => Response::new(
            "application/json",
            r#"{"current_page":4,"last_read_at":null,"epub_cfi":"epubcfi(/6/4)","progress_fraction":0.25}"#,
        ),
        _ => Response::status(404),
    });
    let cache = TempDir::new().expect("tempdir");
    let catalog = catalog(&server, &cache);
    let feed = catalog.feed(&url(&server, "/opds/recent")).expect("served");
    let book = feed.books().next().expect("a book");
    let mut known = Server {
        id: ServerId::new(7),
        profile: profile(&server, Auth::None, CertificatePolicy::Verify),
        progress_sync: None,
    };
    assert!(ProgressSync::for_book(Arc::clone(&catalog), &known, book).is_none());
    known.progress_sync = Some("/opds/books/{bookId}/progress".to_owned());
    let sync = ProgressSync::for_book(Arc::clone(&catalog), &known, book).expect("syncs");

    let position = EpubPosition {
        cfi: "epubcfi(/6/8)".to_owned(),
        fraction: 0.5,
    };
    assert_eq!(
        sync.pull().expect("answered"),
        ServerProgress {
            page: Some(4),
            epub: Some(EpubPosition {
                cfi: "epubcfi(/6/4)".to_owned(),
                fraction: 0.25,
            }),
        }
    );
    sync.push(&Progress::Page(9)).expect("accepted");
    sync.push(&Progress::Epub(position)).expect("accepted");
    let bodies = sent(&server, "PUT", "/opds/books/5/progress");
    assert_eq!(json(&bodies[0]), serde_json::json!({"current_page": 9}));
    assert_eq!(
        json(&bodies[1]),
        serde_json::json!({"epub_cfi": "epubcfi(/6/8)", "progress_fraction": 0.5})
    );

    let activity = Arc::new(SyncActivity::default());
    let pusher = ProgressPusher::new(sync, Arc::clone(&activity));
    for page in 10..20 {
        pusher.push(Progress::Page(page));
    }
    assert!(activity.wait_idle(std::time::Duration::from_secs(10)));
    let bodies = sent(&server, "PUT", "/opds/books/5/progress");
    let last = bodies.last().expect("something was sent");
    assert_eq!(json(last), serde_json::json!({"current_page": 19}));
}

#[test]
fn books_are_added_to_favorites_and_collections() {
    let server = TestServer::http(|request| match request.target.as_str() {
        "/opds/favorites" | "/opds/collections/3/books" => Response::status(204),
        _ => Response::status(404),
    });
    let cache = TempDir::new().expect("tempdir");
    let catalog = catalog(&server, &cache);

    catalog
        .add_favorites(&url(&server, "/opds/favorites"), &[5, 6])
        .expect("accepted");
    catalog
        .add_to_collection(&url(&server, "/opds/collections/3"), &[5])
        .expect("accepted");
    let missing = catalog.add_to_collection(&url(&server, "/opds/collections/9"), &[5]);
    assert!(
        matches!(missing, Err(RemoteError::Status(404))),
        "{missing:?}"
    );

    let favorites = sent(&server, "POST", "/opds/favorites");
    assert_eq!(json(&favorites[0]), serde_json::json!({"book_ids": [5, 6]}));
    let members = sent(&server, "POST", "/opds/collections/3/books");
    assert_eq!(json(&members[0]), serde_json::json!({"book_ids": [5]}));
}

const STREAMED_FEED: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom" xmlns:pse="http://vaemendis.net/opds-pse/ns">
  <title>Recent</title><id>urn:bookwall:recent</id>
  <entry><title>Comic</title><id>urn:bookwall:book:9</id>
    <link rel="http://opds-spec.org/acquisition" href="/opds/books/9/file.cbz" type="application/vnd.comicbook+zip"/>
    <pse:link rel="http://vaemendis.net/opds-pse/stream" href="/opds/books/9/pages/{pageNumber}" pse:count="2"/>
  </entry>
</feed>"#;

/// A CBZ of `pages` PNG pages.
fn cbz(pages: usize) -> Vec<u8> {
    let mut archive = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for page in 0..pages {
        archive
            .start_file(
                format!("{page:03}.png"),
                zip::write::SimpleFileOptions::default(),
            )
            .expect("an entry starts");
        std::io::Write::write_all(&mut archive, &png()).expect("an entry is written");
    }
    archive
        .finish()
        .expect("the archive is written")
        .into_inner()
}

/// Streams a book of two pages, whose file holds `file_pages` pages.
fn streamed_server(file_pages: usize) -> TestServer {
    let (page, file) = (png(), cbz(file_pages));
    TestServer::http(move |request| match request.target.as_str() {
        "/opds/recent" => Response::feed(STREAMED_FEED),
        "/opds/books/9/file.cbz" => Response::new("application/vnd.comicbook+zip", file.clone()),
        target if target.starts_with("/opds/books/9/pages/") => {
            Response::new("image/png", page.clone())
        }
        _ => Response::status(404),
    })
}

fn wait_until(what: &str, condition: impl Fn() -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !condition() {
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting until {what}"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

fn streamed_book(
    catalog: &Arc<Catalog>,
    server: &TestServer,
) -> bookwall_core::source::RemotePageSource {
    let feed_url = url(server, "/opds/recent");
    let feed = catalog.feed(&feed_url).expect("served");
    let comic = feed.books().next().expect("a comic");
    catalog
        .page_source(&feed_url, comic)
        .expect("the comic streams")
}

#[test]
fn a_streamed_book_is_read_from_its_file_once_downloaded() {
    let (server, cache) = (streamed_server(2), TempDir::new().expect("tempdir"));
    let catalog = catalog(&server, &cache);
    let source = streamed_book(&catalog, &server);
    wait_until("the file is read", || source.reads_file());
    for page in 0..2 {
        let image = source.load_page(page).expect("the page loads");
        assert_eq!((image.width, image.height), (2, 1));
    }
    assert!(source.load_page(2).is_err(), "page 2 is out of range");
    let page_requests = server
        .requests()
        .iter()
        .filter(|request| request.target.contains("/pages/"))
        .count();
    assert_eq!(page_requests, 0, "no page is fetched from the server");

    let again = streamed_book(&catalog, &server);
    wait_until("the kept file is read", || again.reads_file());
    assert_eq!(requests_for(&server, "/opds/books/9/file.cbz"), 1);
}

#[test]
fn a_file_whose_pages_differ_from_the_stream_is_not_read() {
    let (server, cache) = (streamed_server(3), TempDir::new().expect("tempdir"));
    let catalog = catalog(&server, &cache);
    let source = streamed_book(&catalog, &server);
    let key =
        bookwall_core::disk_cache::CacheKey::file(ServerId::new(7), "urn:bookwall:book:9", "bin");
    wait_until("the file is downloaded", || {
        catalog.cache().path(&key).is_some()
    });
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert!(!source.reads_file());
    assert!(source.load_page(1).is_ok());
    assert_eq!(requests_for(&server, "/opds/books/9/pages/1"), 1);
}

#[test]
fn only_a_cbz_file_is_downloaded_while_it_streams() {
    let page = png();
    let server = TestServer::http(move |request| match request.target.as_str() {
        "/opds/recent" => Response::feed(&STREAMED_FEED.replace(
            r#"href="/opds/books/9/file.cbz" type="application/vnd.comicbook+zip""#,
            r#"href="/opds/books/9/file.pdf" type="application/pdf""#,
        )),
        _ => Response::new("image/png", page.clone()),
    });
    let cache = TempDir::new().expect("tempdir");
    let catalog = catalog(&server, &cache);
    let source = streamed_book(&catalog, &server);
    assert!(source.load_page(0).is_ok());
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert_eq!(requests_for(&server, "/opds/books/9/file.pdf"), 0);
    assert!(!source.reads_file());
}

const SPLIT_FEED: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom" xmlns:pse="http://vaemendis.net/opds-pse/ns">
  <title>Recent</title><id>urn:bookwall:recent</id>
  <link rel="https://bookwall.joker1007.net/rel/progress" href="/opds/recent?view=progress"/>
  <entry><title>Comic</title><id>urn:bookwall:book:1</id>
    <pse:link rel="http://vaemendis.net/opds-pse/stream" href="/opds/books/1/pages/{pageNumber}" pse:count="3"/>
  </entry>
  <entry><title>Unread</title><id>urn:bookwall:book:2</id>
    <pse:link rel="http://vaemendis.net/opds-pse/stream" href="/opds/books/2/pages/{pageNumber}" pse:count="5"/>
  </entry>
</feed>"#;

/// Answers 304 to a request that carries the `ETag` its text was given.
fn tagged(request: &Request, etag: &str, response: Response) -> Response {
    if request.header("if-none-match") == Some(etag) {
        Response::status(304)
    } else {
        response.with_header("ETag", etag)
    }
}

fn split_server(page: Arc<std::sync::atomic::AtomicUsize>) -> TestServer {
    use std::sync::atomic::Ordering;
    TestServer::http(move |request| {
        let separate = request.header("x-bookwall-progress") == Some("separate");
        match request.target.as_str() {
            "/opds/recent" if separate => tagged(request, "\"feed\"", Response::feed(SPLIT_FEED)),
            "/opds/recent?view=progress" => {
                let page = page.load(Ordering::SeqCst);
                let body = format!(
                    r#"{{"progress":[{{"book_id":1,"current_page":{page},"progress_fraction":0.5,"last_read_at":"2026-12-01T00:00:00Z"}}]}}"#
                );
                tagged(
                    request,
                    &format!("\"progress-{page}\""),
                    Response::new("application/json", body),
                )
            }
            _ => Response::status(404),
        }
    })
}

fn last_reads(feed: &bookwall_core::opds::Feed) -> Vec<Option<usize>> {
    feed.books()
        .map(|book| book.pages.as_ref().and_then(|pages| pages.last_read))
        .collect()
}

#[test]
fn a_feed_and_its_progress_are_fetched_apart_and_revalidated() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let page = Arc::new(AtomicUsize::new(1));
    let (server, cache) = (
        split_server(Arc::clone(&page)),
        TempDir::new().expect("tempdir"),
    );
    let browsing = catalog(&server, &cache);
    let feed_url = url(&server, "/opds/recent");

    let feed = browsing.feed(&feed_url).expect("served");
    assert_eq!(last_reads(&feed), [Some(1), None]);
    assert_eq!(
        feed.books()
            .next()
            .and_then(|book| book.pages.as_ref()?.last_read_date.clone())
            .as_deref(),
        Some("2026-12-01T00:00:00Z")
    );

    page.store(2, Ordering::SeqCst);
    let feed = browsing.feed(&feed_url).expect("served again");
    assert_eq!(last_reads(&feed), [Some(2), None]);

    let feed_requests: Vec<Option<String>> = server
        .requests()
        .iter()
        .filter(|request| request.target == "/opds/recent")
        .map(|request| request.header("if-none-match").map(str::to_owned))
        .collect();
    assert_eq!(feed_requests, [None, Some("\"feed\"".to_owned())]);

    let fresh = catalog(&server, &cache)
        .feed(&feed_url)
        .expect("served from the kept body");
    assert_eq!(fresh.books().count(), 2);
}

#[test]
fn the_progress_of_a_feed_marks_its_books_only() {
    use std::sync::atomic::AtomicUsize;
    let page = Arc::new(AtomicUsize::new(99));
    let (server, cache) = (split_server(page), TempDir::new().expect("tempdir"));
    let feed = catalog(&server, &cache)
        .feed(&url(&server, "/opds/recent"))
        .expect("served");
    assert_eq!(
        last_reads(&feed),
        [Some(2), None],
        "clamped to the last page"
    );
}

#[test]
fn not_modified_without_an_etag_sent_is_not_taken_for_an_http_failure() {
    let server = TestServer::http(|_| Response::status(304));
    let cache = TempDir::new().expect("tempdir");
    let error = catalog(&server, &cache)
        .feed(&url(&server, "/opds/recent"))
        .expect_err("nothing was kept to be unchanged");
    assert!(matches!(error, RemoteError::Answer(_)), "{error:?}");
}

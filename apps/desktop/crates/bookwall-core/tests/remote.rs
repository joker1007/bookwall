//! Talking to OPDS servers over HTTP and HTTPS.

use std::sync::Arc;

use bookwall_core::catalog::Catalog;
use bookwall_core::disk_cache::DiskCache;
use bookwall_core::opds::Book;
use bookwall_core::remote::{Remote, RemoteError};
use bookwall_core::server::ServerId;
use bookwall_core::server::{Auth, CertificatePolicy, ServerProfile};
use bookwall_core::source::PageSource;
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

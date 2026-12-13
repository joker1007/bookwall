//! Talking to OPDS servers over HTTP and HTTPS.

use bookwall_core::remote::{Remote, RemoteError};
use bookwall_core::server::{Auth, CertificatePolicy, ServerProfile};
use bookwall_test_support::{Request, Response, TestServer};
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

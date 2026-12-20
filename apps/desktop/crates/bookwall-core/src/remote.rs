//! Talking to an OPDS server over HTTP.

use std::fmt;
use std::io::{self, Read, Write};
use std::time::Duration;

use reqwest::blocking::{Client, ClientBuilder, RequestBuilder, Response};
use reqwest::header::{CONTENT_TYPE, ETAG, IF_NONE_MATCH, LOCATION};
use reqwest::{Method, StatusCode, redirect};
use url::{Origin, Url};

use crate::opds::{Feed, ParseFeedError};
use crate::server::{Auth, CertificatePolicy, ServerProfile};

const USER_AGENT: &str = concat!("bookwall-viewer/", env!("CARGO_PKG_VERSION"));
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// For a whole response; books of a few hundred megabytes arrive within it on a home network.
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(300);
/// For a whole book file, which may be gigabytes on a slow link.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_hours(1);
const MAX_REDIRECTS: usize = 10;
/// Largest feed or JSON document read into memory.
const MAX_DOCUMENT_BYTES: u64 = 64 << 20;
/// Largest cover or page read into memory; book files are streamed to disk.
const MAX_RESOURCE_BYTES: u64 = 256 << 20;

#[derive(Debug, thiserror::Error)]
pub enum RemoteError {
    #[error("the server rejected the credentials")]
    Unauthorized,
    #[error("the server answered with status {0}")]
    Status(u16),
    #[error("the server did not answer in time")]
    Timeout,
    #[error("cannot connect to the server")]
    Connect(#[source] Box<dyn std::error::Error + Send + Sync>),
    #[error("the request failed")]
    Transport(#[source] Box<dyn std::error::Error + Send + Sync>),
    #[error("the server did not send an OPDS feed")]
    Feed(#[from] ParseFeedError),
    #[error("the server sent an answer that cannot be understood")]
    Answer(#[source] Box<dyn std::error::Error + Send + Sync>),
    #[error("cannot store what was downloaded")]
    Store(#[from] io::Error),
    #[error("the server sent more than {limit} bytes")]
    TooLarge { limit: u64 },
}

impl From<reqwest::Error> for RemoteError {
    fn from(error: reqwest::Error) -> Self {
        if error.is_timeout() {
            Self::Timeout
        } else if error.is_connect() {
            Self::Connect(error.into())
        } else {
            Self::Transport(error.into())
        }
    }
}

/// How a document is sent to a server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verb {
    Put,
    Post,
}

/// Asks a Bookwall server to leave the reading progress out of a feed.
const PROGRESS_HEADER: &str = "X-Bookwall-Progress";

/// What a conditional request found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Revalidated {
    /// Fetched anew, with the `ETag` it was given, if any.
    Changed { body: String, etag: Option<String> },
    /// Still the text tagged with the `ETag` sent.
    Unchanged,
}

/// What signs requests to a server in.
#[derive(Clone, PartialEq, Eq)]
enum Credentials {
    None,
    Basic { username: String, password: String },
    Bearer(String),
}

/// A connection to one server. Credentials and a relaxed certificate policy
/// apply to the server's own origin only; other hosts a feed links to are
/// reached like any public site. A server given by an `http` address that
/// sends its visitors on to `https` on the same host is followed there.
#[derive(Clone)]
pub struct Remote {
    origin: Origin,
    credentials: Credentials,
    server: Client,
    public: Client,
}

impl fmt::Debug for Remote {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Remote")
            .field("origin", &self.origin.ascii_serialization())
            .finish_non_exhaustive()
    }
}

impl Remote {
    /// Prepares to talk to the server of `profile`, signing in with `secret`.
    ///
    /// # Errors
    ///
    /// Fails when the HTTP client cannot be set up.
    pub fn new(profile: &ServerProfile, secret: Option<&str>) -> Result<Self, RemoteError> {
        let origin = profile.base_url().origin();
        let secret = secret.unwrap_or_default().to_owned();
        let credentials = match profile.auth() {
            Auth::None => Credentials::None,
            Auth::Basic { username } => Credentials::Basic {
                username: username.clone(),
                password: secret,
            },
            Auth::Bearer => Credentials::Bearer(secret),
        };

        let stay = origin.clone();
        let within_server = redirect::Policy::custom(move |attempt| {
            let from = attempt.previous().last().map(Url::origin);
            let to = attempt.url().origin();
            if attempt.previous().len() >= MAX_REDIRECTS {
                attempt.error("too many redirects")
            } else if to == stay || (from.as_ref() == Some(&to) && is_upgrade(&stay, attempt.url()))
            {
                attempt.follow()
            } else if is_upgrade(&stay, attempt.url()) {
                // Sent again by `send`, which keeps the credentials.
                attempt.stop()
            } else {
                attempt.error("the server redirected to another site")
            }
        });
        let accept_invalid = profile.certificates() == CertificatePolicy::AcceptInvalid;
        let server = builder()
            .redirect(within_server)
            .tls_danger_accept_invalid_certs(accept_invalid)
            .build()?;
        let public = builder().build()?;
        Ok(Self {
            origin,
            credentials,
            server,
            public,
        })
    }

    /// Fetches the text at `url` unless it is still the one tagged `etag`.
    ///
    /// # Errors
    ///
    /// Fails when the request fails.
    pub fn revalidate(&self, url: &Url, etag: Option<&str>) -> Result<Revalidated, RemoteError> {
        self.conditional(self.get(url), etag)
    }

    /// Fetches the feed at `url` unless it is still the one tagged `etag`.
    ///
    /// Bookwall servers are asked for it without the reading progress, which
    /// is fetched on its own, so that the feed holds while books are read.
    ///
    /// # Errors
    ///
    /// Fails when the request fails.
    pub fn revalidate_feed(
        &self,
        url: &Url,
        etag: Option<&str>,
    ) -> Result<Revalidated, RemoteError> {
        let request = self.get(url).header(PROGRESS_HEADER, "separate");
        self.conditional(request, etag)
    }

    fn conditional(
        &self,
        mut request: RequestBuilder,
        etag: Option<&str>,
    ) -> Result<Revalidated, RemoteError> {
        if let Some(etag) = etag {
            request = request.header(IF_NONE_MATCH, etag);
        }
        let response = self.follow_upgrade(request)?;
        if response.status() == StatusCode::NOT_MODIFIED {
            return Ok(Revalidated::Unchanged);
        }
        let response = checked(response)?;
        let etag = response
            .headers()
            .get(ETAG)
            .and_then(|etag| etag.to_str().ok())
            .map(str::to_owned);
        Ok(Revalidated::Changed {
            body: read_text(response)?,
            etag,
        })
    }

    /// Fetches and parses the feed at `url`.
    ///
    /// # Errors
    ///
    /// Fails when the request fails or the response is not a feed.
    pub fn feed(&self, url: &Url) -> Result<Feed, RemoteError> {
        let body = read_text(self.send(self.get(url))?)?;
        Ok(body.parse::<Feed>()?)
    }

    /// Fetches the resource at `url`, such as a cover or a page.
    ///
    /// # Errors
    ///
    /// Fails when the request fails.
    pub fn bytes(&self, url: &Url) -> Result<Vec<u8>, RemoteError> {
        read_body(self.send(self.get(url))?, MAX_RESOURCE_BYTES)
    }

    /// Writes the resource at `url` to `into` as it arrives, such as a book
    /// file too large to hold in memory.
    ///
    /// # Errors
    ///
    /// Fails when the request fails or `into` cannot be written.
    pub fn download(&self, url: &Url, into: &mut dyn Write) -> Result<(), RemoteError> {
        let mut response = self.send(self.get(url).timeout(DOWNLOAD_TIMEOUT))?;
        // The transfer fails as a whole when the writer does.
        let mut writer = Tracked {
            inner: into,
            failure: None,
        };
        match response.copy_to(&mut writer) {
            Ok(_) => Ok(()),
            Err(error) => Err(writer
                .failure
                .map_or_else(|| error.into(), RemoteError::Store)),
        }
    }

    /// Fetches the JSON document at `url`.
    ///
    /// # Errors
    ///
    /// Fails when the request fails.
    pub fn json(&self, url: &Url) -> Result<String, RemoteError> {
        read_text(self.send(self.get(url))?)
    }

    /// Sends the JSON document `body` to `url`.
    ///
    /// # Errors
    ///
    /// Fails when the request fails.
    pub fn send_json(&self, verb: Verb, url: &Url, body: String) -> Result<(), RemoteError> {
        let method = match verb {
            Verb::Put => Method::PUT,
            Verb::Post => Method::POST,
        };
        let request = self
            .request(method, url)
            .header(CONTENT_TYPE, "application/json")
            .body(body);
        self.send(request).map(drop)
    }

    fn get(&self, url: &Url) -> RequestBuilder {
        self.request(Method::GET, url)
    }

    fn request(&self, method: Method, url: &Url) -> RequestBuilder {
        if url.origin() != self.origin && !is_upgrade(&self.origin, url) {
            return self.public.request(method, url.clone());
        }
        let request = self.server.request(method, url.clone());
        match &self.credentials {
            Credentials::None => request,
            Credentials::Basic { username, password } => {
                request.basic_auth(username, Some(password))
            }
            Credentials::Bearer(token) => request.bearer_auth(token),
        }
    }

    fn send(&self, request: RequestBuilder) -> Result<Response, RemoteError> {
        checked(self.follow_upgrade(request)?)
    }

    /// Sends `request`, and sends it again over `https` when the server
    /// answers by pointing there. The HTTP client would follow without the
    /// credentials, as the port is another one.
    fn follow_upgrade(&self, request: RequestBuilder) -> Result<Response, RemoteError> {
        let again = request.try_clone();
        let response = request.send()?;
        let target = response
            .headers()
            .get(LOCATION)
            .filter(|_| response.status().is_redirection())
            .and_then(|location| location.to_str().ok())
            .and_then(|location| response.url().join(location).ok())
            .filter(|target| is_upgrade(&self.origin, target));
        let (Some(target), Some(again)) = (target, again) else {
            return Ok(response);
        };
        let (client, again) = again.build_split();
        let mut again = again?;
        *again.url_mut() = target;
        Ok(client.execute(again)?)
    }
}

fn checked(response: Response) -> Result<Response, RemoteError> {
    match response.status() {
        status if status.is_success() => Ok(response),
        StatusCode::UNAUTHORIZED => Err(RemoteError::Unauthorized),
        status => Err(RemoteError::Status(status.as_u16())),
    }
}

/// Whether `url` is on the host of `server`, an `http` origin, but over `https`.
fn is_upgrade(server: &Origin, url: &Url) -> bool {
    let Origin::Tuple(scheme, host, _) = server else {
        return false;
    };
    scheme == "http"
        && url.scheme() == "https"
        && url.host().is_some_and(|to| to.to_owned() == *host)
}

/// Reads a response of at most `limit` bytes, whatever size it claims.
fn read_body(response: Response, limit: u64) -> Result<Vec<u8>, RemoteError> {
    if response
        .content_length()
        .is_some_and(|length| length > limit)
    {
        return Err(RemoteError::TooLarge { limit });
    }
    let mut body = Vec::new();
    response
        .take(limit + 1)
        .read_to_end(&mut body)
        .map_err(|error| match error.into_inner() {
            Some(source) => match source.downcast::<reqwest::Error>() {
                Ok(error) => RemoteError::from(*error),
                Err(source) => RemoteError::Transport(source),
            },
            None => RemoteError::Transport("the response broke off".into()),
        })?;
    if body.len() as u64 > limit {
        return Err(RemoteError::TooLarge { limit });
    }
    Ok(body)
}

/// A feed or JSON document; bytes that are not UTF-8 are replaced.
fn read_text(response: Response) -> Result<String, RemoteError> {
    let body = read_body(response, MAX_DOCUMENT_BYTES)?;
    Ok(String::from_utf8(body)
        .unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned()))
}

/// Remembers why writing failed, which the HTTP client reports only as a failed transfer.
struct Tracked<'a> {
    inner: &'a mut dyn Write,
    failure: Option<io::Error>,
}

impl Write for Tracked<'_> {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.inner.write(buffer).inspect_err(|error| {
            self.failure = Some(io::Error::new(error.kind(), error.to_string()));
        })
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

fn builder() -> ClientBuilder {
    Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(RESPONSE_TIMEOUT)
}

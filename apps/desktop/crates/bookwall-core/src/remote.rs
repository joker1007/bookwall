//! Talking to an OPDS server over HTTP.

use std::fmt;
use std::io::{self, Write};
use std::time::Duration;

use reqwest::blocking::{Client, ClientBuilder, RequestBuilder, Response};
use reqwest::header::{CONTENT_TYPE, ETAG, IF_NONE_MATCH};
use reqwest::{Method, StatusCode, redirect};
use url::{Origin, Url};

use crate::opds::{Feed, ParseFeedError};
use crate::server::{Auth, CertificatePolicy, ServerProfile};

const USER_AGENT: &str = concat!("bookwall-viewer/", env!("CARGO_PKG_VERSION"));
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// For a whole response; books of a few hundred megabytes arrive within it on a home network.
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(300);
/// For a whole book file, which may be gigabytes on a slow link.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(60 * 60);
const MAX_REDIRECTS: usize = 10;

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
/// reached like any public site.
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
            if attempt.url().origin() != stay {
                attempt.error("the server redirected to another site")
            } else if attempt.previous().len() >= MAX_REDIRECTS {
                attempt.error("too many redirects")
            } else {
                attempt.follow()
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
        let response = request.send()?;
        if response.status() == StatusCode::NOT_MODIFIED {
            return Ok(Revalidated::Unchanged);
        }
        let response = Self::checked(response)?;
        let etag = response
            .headers()
            .get(ETAG)
            .and_then(|etag| etag.to_str().ok())
            .map(str::to_owned);
        Ok(Revalidated::Changed {
            body: response.text()?,
            etag,
        })
    }

    /// Fetches and parses the feed at `url`.
    ///
    /// # Errors
    ///
    /// Fails when the request fails or the response is not a feed.
    pub fn feed(&self, url: &Url) -> Result<Feed, RemoteError> {
        let body = self.send(self.get(url))?.text()?;
        Ok(body.parse::<Feed>()?)
    }

    /// Fetches the resource at `url`, such as a cover or a page.
    ///
    /// # Errors
    ///
    /// Fails when the request fails.
    pub fn bytes(&self, url: &Url) -> Result<Vec<u8>, RemoteError> {
        Ok(self.send(self.get(url))?.bytes()?.into())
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
        Ok(self.send(self.get(url))?.text()?)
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
        if url.origin() != self.origin {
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
        Self::checked(request.send()?)
    }

    fn checked(response: Response) -> Result<Response, RemoteError> {
        match response.status() {
            status if status.is_success() => Ok(response),
            StatusCode::UNAUTHORIZED => Err(RemoteError::Unauthorized),
            status => Err(RemoteError::Status(status.as_u16())),
        }
    }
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

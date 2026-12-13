//! The OPDS servers the user has registered and how to sign in to them.

use std::collections::HashMap;
use std::fmt;
use std::sync::Mutex;

use url::Url;

/// Identifies a registered server across sessions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ServerId(i64);

impl ServerId {
    #[must_use]
    pub const fn new(value: i64) -> Self {
        Self(value)
    }

    #[must_use]
    pub fn value(self) -> i64 {
        self.0
    }
}

impl fmt::Display for ServerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// How requests to a server are authenticated. The password or token itself
/// is kept in a [`SecretStore`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Auth {
    #[default]
    None,
    /// HTTP Basic, with a password as the secret.
    Basic { username: String },
    /// A bearer token as the secret.
    Bearer,
}

impl Auth {
    #[must_use]
    pub fn needs_secret(&self) -> bool {
        !matches!(self, Self::None)
    }
}

/// Whether a server's TLS certificate has to be valid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CertificatePolicy {
    #[default]
    Verify,
    /// Accept any certificate, for servers with a self-signed one. This applies
    /// to the server's own host and port only.
    AcceptInvalid,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InvalidServer {
    #[error("the name is empty")]
    EmptyName,
    #[error("the URL is not valid")]
    Url(#[source] url::ParseError),
    #[error("the URL is not an http or https URL")]
    Scheme,
    #[error("the user name is empty")]
    EmptyUsername,
}

/// What the user enters to register a server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerProfile {
    name: String,
    base_url: Url,
    auth: Auth,
    certificates: CertificatePolicy,
}

impl ServerProfile {
    /// # Errors
    ///
    /// Fails when the name or a Basic user name is empty, or when `base_url` is
    /// not an http or https URL.
    pub fn new(
        name: &str,
        base_url: &str,
        auth: Auth,
        certificates: CertificatePolicy,
    ) -> Result<Self, InvalidServer> {
        let name = name.trim();
        if name.is_empty() {
            return Err(InvalidServer::EmptyName);
        }
        let base_url = Url::parse(base_url.trim()).map_err(InvalidServer::Url)?;
        if !matches!(base_url.scheme(), "http" | "https") || base_url.host().is_none() {
            return Err(InvalidServer::Scheme);
        }
        let auth = match auth {
            Auth::Basic { username } => {
                let username = username.trim();
                if username.is_empty() {
                    return Err(InvalidServer::EmptyUsername);
                }
                Auth::Basic {
                    username: username.to_owned(),
                }
            }
            other => other,
        };
        Ok(Self {
            name: name.to_owned(),
            base_url,
            auth,
            certificates,
        })
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The URL of the server's root feed.
    #[must_use]
    pub fn base_url(&self) -> &Url {
        &self.base_url
    }

    #[must_use]
    pub fn auth(&self) -> &Auth {
        &self.auth
    }

    #[must_use]
    pub fn certificates(&self) -> CertificatePolicy {
        self.certificates
    }
}

/// A registered server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Server {
    pub id: ServerId,
    pub profile: ServerProfile,
    /// Where a Bookwall server syncs reading progress, as its root feed says.
    pub progress_sync: Option<String>,
}

#[derive(Debug, thiserror::Error)]
#[error("the secret store failed")]
pub struct SecretError(#[source] Box<dyn std::error::Error + Send + Sync>);

impl SecretError {
    pub fn new(source: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> Self {
        Self(source.into())
    }
}

/// Keeps the passwords and tokens of servers, so they stay out of the database
/// and storage does not depend on one platform's keyring.
pub trait SecretStore: Send + Sync {
    /// # Errors
    ///
    /// Fails when the store cannot be reached or read.
    fn secret(&self, server: ServerId) -> Result<Option<String>, SecretError>;

    /// # Errors
    ///
    /// Fails when the store cannot be reached or written.
    fn set_secret(&self, server: ServerId, secret: &str) -> Result<(), SecretError>;

    /// Forgets the secret of `server`, if it has one.
    ///
    /// # Errors
    ///
    /// Fails when the store cannot be reached or written.
    fn delete_secret(&self, server: ServerId) -> Result<(), SecretError>;
}

/// Secrets that last as long as the process.
#[derive(Default)]
pub struct MemorySecrets {
    secrets: Mutex<HashMap<ServerId, String>>,
}

impl MemorySecrets {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn secrets(&self) -> std::sync::MutexGuard<'_, HashMap<ServerId, String>> {
        self.secrets.lock().expect("secrets lock poisoned")
    }
}

impl fmt::Debug for MemorySecrets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MemorySecrets").finish_non_exhaustive()
    }
}

impl SecretStore for MemorySecrets {
    fn secret(&self, server: ServerId) -> Result<Option<String>, SecretError> {
        Ok(self.secrets().get(&server).cloned())
    }

    fn set_secret(&self, server: ServerId, secret: &str) -> Result<(), SecretError> {
        self.secrets().insert(server, secret.to_owned());
        Ok(())
    }

    fn delete_secret(&self, server: ServerId) -> Result<(), SecretError> {
        self.secrets().remove(&server);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(name: &str, url: &str, auth: Auth) -> Result<ServerProfile, InvalidServer> {
        ServerProfile::new(name, url, auth, CertificatePolicy::Verify)
    }

    #[test]
    fn a_profile_is_trimmed_and_validated() {
        let basic = Auth::Basic {
            username: " reader ".to_owned(),
        };
        let server = profile(" Home ", " https://books.example/opds ", basic).expect("valid");
        assert_eq!(server.name(), "Home");
        assert_eq!(server.base_url().as_str(), "https://books.example/opds");
        assert_eq!(
            server.auth(),
            &Auth::Basic {
                username: "reader".to_owned()
            }
        );

        assert_eq!(
            profile(" ", "https://x.example", Auth::None),
            Err(InvalidServer::EmptyName)
        );
        assert!(matches!(
            profile("x", "books.example/opds", Auth::None),
            Err(InvalidServer::Url(_))
        ));
        assert_eq!(
            profile("x", "ftp://books.example", Auth::None),
            Err(InvalidServer::Scheme)
        );
        assert_eq!(
            profile("x", "file:///opds", Auth::None),
            Err(InvalidServer::Scheme)
        );
        let nameless = Auth::Basic {
            username: " ".to_owned(),
        };
        assert_eq!(
            profile("x", "https://x.example", nameless),
            Err(InvalidServer::EmptyUsername)
        );
    }

    #[test]
    fn memory_secrets_are_kept_per_server() {
        let secrets = MemorySecrets::new();
        let (one, two) = (ServerId::new(1), ServerId::new(2));
        secrets.set_secret(one, "first").expect("stored");
        secrets.set_secret(two, "second").expect("stored");
        secrets.set_secret(one, "changed").expect("stored");
        assert_eq!(
            secrets.secret(one).expect("read").as_deref(),
            Some("changed")
        );
        secrets.delete_secret(one).expect("deleted");
        assert_eq!(secrets.secret(one).expect("read"), None);
        assert_eq!(
            secrets.secret(two).expect("read").as_deref(),
            Some("second")
        );
    }
}

//! Where server passwords and tokens are kept on this platform.

use std::sync::Arc;

use bookwall_core::server::SecretStore;

/// The secret store of this platform, for the installation `installation`.
#[must_use]
pub fn platform_secrets(installation: &str) -> Arc<dyn SecretStore> {
    #[cfg(feature = "keyring")]
    return Arc::new(keyring::KeyringSecrets::new(installation));
    #[cfg(not(feature = "keyring"))]
    {
        let _ = installation;
        Arc::new(bookwall_core::server::MemorySecrets::new())
    }
}

#[cfg(feature = "keyring")]
mod keyring {
    use std::thread;

    use bookwall_core::server::{MemorySecrets, SecretError, SecretStore, ServerId};

    const LABEL: &str = "Bookwall server credentials";
    const APPLICATION: &str = "net.joker1007.bookwall.Viewer";

    /// Secrets in the desktop keyring. A secret is also remembered for this
    /// run, so a server stays usable when the keyring cannot be reached.
    #[derive(Debug)]
    pub(super) struct KeyringSecrets {
        installation: String,
        session: MemorySecrets,
    }

    impl KeyringSecrets {
        pub(super) fn new(installation: &str) -> Self {
            Self {
                installation: installation.to_owned(),
                session: MemorySecrets::new(),
            }
        }

        fn attributes(&self, server: ServerId) -> [(&'static str, String); 3] {
            [
                ("application", APPLICATION.to_owned()),
                ("installation", self.installation.clone()),
                ("server", server.to_string()),
            ]
        }
    }

    impl SecretStore for KeyringSecrets {
        fn secret(&self, server: ServerId) -> Result<Option<String>, SecretError> {
            if let Some(secret) = self.session.secret(server)? {
                return Ok(Some(secret));
            }
            let attributes = self.attributes(server);
            let secret = with_keyring(async |keyring| {
                let Some(item) = keyring.search_items(&attributes).await?.into_iter().next() else {
                    return Ok(None);
                };
                let secret = item.secret().await?;
                Ok(Some(String::from_utf8_lossy(&secret).into_owned()))
            })?;
            if let Some(secret) = &secret {
                self.session.set_secret(server, secret)?;
            }
            Ok(secret)
        }

        fn set_secret(&self, server: ServerId, secret: &str) -> Result<(), SecretError> {
            self.session.set_secret(server, secret)?;
            let attributes = self.attributes(server);
            with_keyring(async |keyring| {
                keyring.create_item(LABEL, &attributes, secret, true).await
            })
        }

        fn delete_secret(&self, server: ServerId) -> Result<(), SecretError> {
            self.session.delete_secret(server)?;
            let attributes = self.attributes(server);
            with_keyring(async |keyring| keyring.delete(&attributes).await)
        }
    }

    /// Runs `operation` against the unlocked keyring, on a thread of its own so
    /// it does not depend on the caller's async runtime, if any.
    fn with_keyring<T: Send>(
        operation: impl AsyncFnOnce(&oo7::Keyring) -> oo7::Result<T> + Send,
    ) -> Result<T, SecretError> {
        thread::scope(|scope| {
            let worker = scope.spawn(|| {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(SecretError::new)?;
                runtime
                    .block_on(async {
                        let keyring = oo7::Keyring::new().await?;
                        keyring.unlock().await?;
                        operation(&keyring).await
                    })
                    .map_err(SecretError::new)
            });
            worker
                .join()
                .unwrap_or_else(|_| Err(SecretError::new("the keyring thread panicked")))
        })
    }
}

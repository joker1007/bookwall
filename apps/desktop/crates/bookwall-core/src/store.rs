//! Durable application state in SQLite.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, params};

use crate::epub::{EpubFont, EpubPosition, EpubSettings, FontSize};
use crate::reader::BookSettings;
use crate::server::{Auth, CertificatePolicy, Server, ServerId, ServerProfile};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS reader_states (
    book_key     TEXT PRIMARY KEY,
    current_page INTEGER NOT NULL,
    direction    TEXT NOT NULL,
    spread_mode  TEXT NOT NULL,
    fit_mode     TEXT NOT NULL,
    wide_single  INTEGER NOT NULL,
    updated_at   INTEGER NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS epub_positions (
    book_key   TEXT PRIMARY KEY,
    cfi        TEXT NOT NULL,
    fraction   REAL NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS app_settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
) STRICT;
";

const SERVERS_TABLE: &str = "
CREATE TABLE servers (
    id                   INTEGER PRIMARY KEY AUTOINCREMENT,
    name                 TEXT NOT NULL,
    base_url             TEXT NOT NULL,
    auth                 TEXT NOT NULL,
    username             TEXT,
    accept_invalid_certs INTEGER NOT NULL,
    progress_sync        TEXT,
    created_at           INTEGER NOT NULL
) STRICT;
";

const INSTALLATION_ID: &str = "installation_id";
const EPUB_THEME: &str = "epub.theme";
const EPUB_FONT_SIZE: &str = "epub.font_size";
const EPUB_WRITING_MODE: &str = "epub.writing_mode";
const EPUB_FONT: &str = "epub.font";
const READER_DIRECTION: &str = "reader.direction";
const READER_SPREAD_MODE: &str = "reader.spread_mode";
const READER_FIT_MODE: &str = "reader.fit_mode";
const READER_WIDE_SINGLE: &str = "reader.wide_single";
const AUTO_CONNECT: &str = "library.auto_connect";

/// Identifies a book across sessions.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BookKey(String);

impl BookKey {
    /// The key of a local book, by its canonical path.
    #[must_use]
    pub fn local(path: &Path) -> Self {
        Self(format!("local:{}", path.display()))
    }

    /// The key of a book on a server, by the id the server's catalog gives it.
    #[must_use]
    pub fn remote(server: ServerId, book_id: &str) -> Self {
        Self(format!("remote:{server}:{book_id}"))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Where a book was left and how it was being read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SavedReaderState {
    /// Counted from 0.
    pub current_page: usize,
    pub settings: BookSettings,
}

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("cannot create {}", path.display())]
    CreateDir {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("database error")]
    Database(#[source] Box<dyn std::error::Error + Send + Sync>),
}

impl From<rusqlite::Error> for StoreError {
    fn from(source: rusqlite::Error) -> Self {
        Self::Database(source.into())
    }
}

#[derive(Debug)]
pub struct Store {
    connection: Connection,
}

impl Store {
    /// Opens the database file at `path`, creating it and its directory as needed.
    ///
    /// # Errors
    ///
    /// Fails when the directory or the database cannot be created or opened.
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|source| StoreError::CreateDir {
                path: dir.to_owned(),
                source,
            })?;
        }
        Self::with_connection(Connection::open(path)?)
    }

    /// A database that lives only as long as the returned store.
    ///
    /// # Errors
    ///
    /// Fails when SQLite cannot set the database up.
    pub fn in_memory() -> Result<Self, StoreError> {
        Self::with_connection(Connection::open_in_memory()?)
    }

    fn with_connection(connection: Connection) -> Result<Self, StoreError> {
        connection.execute_batch(SCHEMA)?;
        let has_servers: bool = connection.query_row(
            "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'servers')",
            [],
            |row| row.get(0),
        )?;
        if has_servers {
            never_reuse_server_ids(&connection)?;
        } else {
            connection.execute_batch(SERVERS_TABLE)?;
        }
        Ok(Self { connection })
    }

    /// The saved state of `book`, if it was read before. Stored values this
    /// version does not know fall back to their defaults.
    ///
    /// # Errors
    ///
    /// Fails when the database cannot be read.
    pub fn reader_state(&self, book: &BookKey) -> Result<Option<SavedReaderState>, StoreError> {
        let state = self
            .connection
            .query_row(
                "SELECT current_page, direction, spread_mode, fit_mode, wide_single
                 FROM reader_states WHERE book_key = ?1",
                [book.as_str()],
                |row| {
                    let direction: String = row.get(1)?;
                    let spread_mode: String = row.get(2)?;
                    let fit_mode: String = row.get(3)?;
                    let current_page: i64 = row.get(0)?;
                    Ok(SavedReaderState {
                        current_page: usize::try_from(current_page).unwrap_or_default(),
                        settings: BookSettings {
                            direction: direction.parse().unwrap_or_default(),
                            spread_mode: spread_mode.parse().unwrap_or_default(),
                            fit_mode: fit_mode.parse().unwrap_or_default(),
                            wide_single: row.get(4)?,
                        },
                    })
                },
            )
            .optional()?;
        Ok(state)
    }

    /// Records the state of `book`, replacing what was saved before.
    ///
    /// # Errors
    ///
    /// Fails when the database cannot be written.
    pub fn save_reader_state(
        &self,
        book: &BookKey,
        state: &SavedReaderState,
    ) -> Result<(), StoreError> {
        let settings = state.settings;
        self.connection.execute(
            "INSERT INTO reader_states
                 (book_key, current_page, direction, spread_mode, fit_mode, wide_single, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT (book_key) DO UPDATE SET
                 current_page = excluded.current_page,
                 direction = excluded.direction,
                 spread_mode = excluded.spread_mode,
                 fit_mode = excluded.fit_mode,
                 wide_single = excluded.wide_single,
                 updated_at = excluded.updated_at",
            params![
                book.as_str(),
                i64::try_from(state.current_page).unwrap_or(i64::MAX),
                settings.direction.as_str(),
                settings.spread_mode.as_str(),
                settings.fit_mode.as_str(),
                settings.wide_single,
                unix_now(),
            ],
        )?;
        Ok(())
    }

    /// Where the EPUB `book` was left, if it was read before.
    ///
    /// # Errors
    ///
    /// Fails when the database cannot be read.
    pub fn epub_position(&self, book: &BookKey) -> Result<Option<EpubPosition>, StoreError> {
        let position = self
            .connection
            .query_row(
                "SELECT cfi, fraction FROM epub_positions WHERE book_key = ?1",
                [book.as_str()],
                |row| {
                    Ok(EpubPosition {
                        cfi: row.get(0)?,
                        fraction: row.get(1)?,
                    })
                },
            )
            .optional()?;
        Ok(position)
    }

    /// # Errors
    ///
    /// Fails when the database cannot be written.
    pub fn save_epub_position(
        &self,
        book: &BookKey,
        position: &EpubPosition,
    ) -> Result<(), StoreError> {
        self.connection.execute(
            "INSERT INTO epub_positions (book_key, cfi, fraction, updated_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (book_key) DO UPDATE SET
                 cfi = excluded.cfi,
                 fraction = excluded.fraction,
                 updated_at = excluded.updated_at",
            params![book.as_str(), position.cfi, position.fraction, unix_now()],
        )?;
        Ok(())
    }

    /// How EPUB text is presented. Values that were never saved, or that
    /// this version does not know, are the defaults.
    ///
    /// # Errors
    ///
    /// Fails when the database cannot be read.
    pub fn epub_settings(&self) -> Result<EpubSettings, StoreError> {
        let defaults = EpubSettings::default();
        let theme = self.setting(EPUB_THEME)?;
        let font_size = self.setting(EPUB_FONT_SIZE)?;
        let writing_mode = self.setting(EPUB_WRITING_MODE)?;
        let font = self.setting(EPUB_FONT)?;
        Ok(EpubSettings {
            theme: theme
                .and_then(|name| name.parse().ok())
                .unwrap_or(defaults.theme),
            font_size: font_size
                .and_then(|percent| percent.parse().ok())
                .map_or(defaults.font_size, FontSize::new),
            writing_mode: writing_mode
                .and_then(|name| name.parse().ok())
                .unwrap_or(defaults.writing_mode),
            font: font.map_or(defaults.font, |name| EpubFont::from(name.as_str())),
        })
    }

    /// # Errors
    ///
    /// Fails when the database cannot be written.
    pub fn save_epub_settings(&self, settings: &EpubSettings) -> Result<(), StoreError> {
        let font_size = settings.font_size.percent().to_string();
        let font = settings.font.stored_name();
        self.save_settings(&[
            (EPUB_THEME, settings.theme.as_str()),
            (EPUB_FONT_SIZE, font_size.as_str()),
            (EPUB_WRITING_MODE, settings.writing_mode.as_str()),
            (EPUB_FONT, font.as_ref()),
        ])
    }

    /// The settings a book that was never read starts with. Values that were
    /// never saved, or that this version does not know, are the defaults.
    ///
    /// # Errors
    ///
    /// Fails when the database cannot be read.
    pub fn default_book_settings(&self) -> Result<BookSettings, StoreError> {
        let defaults = BookSettings::default();
        let direction = self.setting(READER_DIRECTION)?;
        let spread_mode = self.setting(READER_SPREAD_MODE)?;
        let fit_mode = self.setting(READER_FIT_MODE)?;
        let wide_single = self.setting(READER_WIDE_SINGLE)?;
        Ok(BookSettings {
            direction: direction
                .and_then(|name| name.parse().ok())
                .unwrap_or(defaults.direction),
            spread_mode: spread_mode
                .and_then(|name| name.parse().ok())
                .unwrap_or(defaults.spread_mode),
            fit_mode: fit_mode
                .and_then(|name| name.parse().ok())
                .unwrap_or(defaults.fit_mode),
            wide_single: wide_single
                .and_then(|value| value.parse().ok())
                .unwrap_or(defaults.wide_single),
        })
    }

    /// # Errors
    ///
    /// Fails when the database cannot be written.
    pub fn save_default_book_settings(&self, settings: BookSettings) -> Result<(), StoreError> {
        let wide_single = settings.wide_single.to_string();
        self.save_settings(&[
            (READER_DIRECTION, settings.direction.as_str()),
            (READER_SPREAD_MODE, settings.spread_mode.as_str()),
            (READER_FIT_MODE, settings.fit_mode.as_str()),
            (READER_WIDE_SINGLE, wide_single.as_str()),
        ])
    }

    fn save_settings(&self, values: &[(&str, &str)]) -> Result<(), StoreError> {
        let transaction = self.connection.unchecked_transaction()?;
        for (key, value) in values {
            transaction.execute(
                "INSERT INTO app_settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                [key, value],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// A random identifier of this database, made on first use. It tells this
    /// installation's entries in a shared store, such as the keyring, from another's.
    ///
    /// # Errors
    ///
    /// Fails when the database cannot be read or written.
    pub fn installation_id(&self) -> Result<String, StoreError> {
        self.connection.execute(
            "INSERT OR IGNORE INTO app_settings (key, value)
             VALUES (?1, lower(hex(randomblob(16))))",
            params![INSTALLATION_ID],
        )?;
        let id = self.connection.query_row(
            "SELECT value FROM app_settings WHERE key = ?1",
            params![INSTALLATION_ID],
            |row| row.get(0),
        )?;
        Ok(id)
    }

    /// The registered servers, in the order they were added.
    ///
    /// # Errors
    ///
    /// Fails when the database cannot be read.
    pub fn servers(&self) -> Result<Vec<Server>, StoreError> {
        let mut statement = self.connection.prepare(
            "SELECT id, name, base_url, auth, username, accept_invalid_certs, progress_sync
             FROM servers ORDER BY id",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(ServerRow {
                id: row.get(0)?,
                name: row.get(1)?,
                base_url: row.get(2)?,
                auth: row.get(3)?,
                username: row.get(4)?,
                accept_invalid_certs: row.get(5)?,
                progress_sync: row.get(6)?,
            })
        })?;
        let mut servers = Vec::new();
        for row in rows {
            let row = row?;
            let id = row.id;
            if let Some(server) = row.into_server() {
                servers.push(server);
            } else {
                // Written by a version with rules this one does not know.
                tracing::warn!(id, "skipping a stored server that is not valid");
            }
        }
        Ok(servers)
    }

    /// # Errors
    ///
    /// Fails when the database cannot be written.
    pub fn add_server(&self, profile: &ServerProfile) -> Result<ServerId, StoreError> {
        let (auth, username) = auth_columns(profile.auth());
        self.connection.execute(
            "INSERT INTO servers (name, base_url, auth, username, accept_invalid_certs, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                profile.name(),
                profile.base_url().as_str(),
                auth,
                username,
                profile.certificates() == CertificatePolicy::AcceptInvalid,
                unix_now(),
            ],
        )?;
        Ok(ServerId::new(self.connection.last_insert_rowid()))
    }

    /// Replaces what the user entered for `server`. What was learned from the
    /// server is forgotten, since the profile may now point somewhere else.
    ///
    /// # Errors
    ///
    /// Fails when the database cannot be written.
    pub fn update_server(
        &self,
        server: ServerId,
        profile: &ServerProfile,
    ) -> Result<(), StoreError> {
        let (auth, username) = auth_columns(profile.auth());
        self.connection.execute(
            "UPDATE servers SET name = ?2, base_url = ?3, auth = ?4, username = ?5,
                 accept_invalid_certs = ?6, progress_sync = NULL
             WHERE id = ?1",
            params![
                server.value(),
                profile.name(),
                profile.base_url().as_str(),
                auth,
                username,
                profile.certificates() == CertificatePolicy::AcceptInvalid,
            ],
        )?;
        Ok(())
    }

    /// Records where `server` syncs reading progress, as its root feed says.
    ///
    /// # Errors
    ///
    /// Fails when the database cannot be written.
    pub fn set_progress_sync(
        &self,
        server: ServerId,
        template: Option<&str>,
    ) -> Result<(), StoreError> {
        self.connection.execute(
            "UPDATE servers SET progress_sync = ?2 WHERE id = ?1",
            params![server.value(), template],
        )?;
        Ok(())
    }

    /// # Errors
    ///
    /// Fails when the database cannot be written.
    pub fn delete_server(&self, server: ServerId) -> Result<(), StoreError> {
        self.connection
            .execute("DELETE FROM servers WHERE id = ?1", params![server.value()])?;
        self.connection.execute(
            "DELETE FROM app_settings WHERE key = ?1 AND value = ?2",
            params![AUTO_CONNECT, server.value().to_string()],
        )?;
        Ok(())
    }

    /// The server whose catalog opens when the library starts, if one was chosen.
    ///
    /// # Errors
    ///
    /// Fails when the database cannot be read.
    pub fn auto_connect(&self) -> Result<Option<ServerId>, StoreError> {
        let id = self.setting(AUTO_CONNECT)?;
        Ok(id.and_then(|id| id.parse().ok()).map(ServerId::new))
    }

    /// # Errors
    ///
    /// Fails when the database cannot be written.
    pub fn set_auto_connect(&self, server: Option<ServerId>) -> Result<(), StoreError> {
        match server {
            Some(server) => self.connection.execute(
                "INSERT OR REPLACE INTO app_settings (key, value) VALUES (?1, ?2)",
                params![AUTO_CONNECT, server.value().to_string()],
            )?,
            None => self
                .connection
                .execute("DELETE FROM app_settings WHERE key = ?1", [AUTO_CONNECT])?,
        };
        Ok(())
    }

    /// A preference of the user interface, by a name its owner chooses.
    ///
    /// # Errors
    ///
    /// Fails when the database cannot be read.
    pub fn preference(&self, name: &str) -> Result<Option<String>, StoreError> {
        self.setting(&format!("ui.{name}"))
    }

    /// # Errors
    ///
    /// Fails when the database cannot be written.
    pub fn set_preference(&self, name: &str, value: &str) -> Result<(), StoreError> {
        self.connection.execute(
            "INSERT OR REPLACE INTO app_settings (key, value) VALUES (?1, ?2)",
            params![format!("ui.{name}"), value],
        )?;
        Ok(())
    }

    fn setting(&self, key: &str) -> Result<Option<String>, StoreError> {
        let value = self
            .connection
            .query_row(
                "SELECT value FROM app_settings WHERE key = ?1",
                [key],
                |row| row.get(0),
            )
            .optional()?;
        Ok(value)
    }
}

const AUTH_NONE: &str = "none";
const AUTH_BASIC: &str = "basic";
const AUTH_BEARER: &str = "bearer";

fn auth_columns(auth: &Auth) -> (&'static str, Option<&str>) {
    match auth {
        Auth::None => (AUTH_NONE, None),
        Auth::Basic { username } => (AUTH_BASIC, Some(username)),
        Auth::Bearer => (AUTH_BEARER, None),
    }
}

struct ServerRow {
    id: i64,
    name: String,
    base_url: String,
    auth: String,
    username: Option<String>,
    accept_invalid_certs: bool,
    progress_sync: Option<String>,
}

impl ServerRow {
    fn into_server(self) -> Option<Server> {
        let auth = match self.auth.as_str() {
            AUTH_NONE => Auth::None,
            AUTH_BASIC => Auth::Basic {
                username: self.username?,
            },
            AUTH_BEARER => Auth::Bearer,
            _ => return None,
        };
        let certificates = if self.accept_invalid_certs {
            CertificatePolicy::AcceptInvalid
        } else {
            CertificatePolicy::Verify
        };
        let profile = ServerProfile::new(&self.name, &self.base_url, auth, certificates).ok()?;
        Some(Server {
            id: ServerId::new(self.id),
            profile,
            progress_sync: self.progress_sync,
        })
    }
}

/// Rebuilds a `servers` table made before ids were kept from being reused:
/// the cache and the keyring know servers by id, so a new server must not
/// inherit what a deleted one left.
fn never_reuse_server_ids(connection: &Connection) -> Result<(), StoreError> {
    let sql: String = connection.query_row(
        "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'servers'",
        [],
        |row| row.get(0),
    )?;
    if sql.contains("AUTOINCREMENT") {
        return Ok(());
    }
    let columns =
        "id, name, base_url, auth, username, accept_invalid_certs, progress_sync, created_at";
    connection.execute_batch(&format!(
        "BEGIN;
         ALTER TABLE servers RENAME TO servers_reused_ids;
         {servers}
         INSERT INTO servers ({columns}) SELECT {columns} FROM servers_reused_ids;
         DROP TABLE servers_reused_ids;
         COMMIT;",
        servers = SERVERS_TABLE,
    ))?;
    Ok(())
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| i64::try_from(elapsed.as_secs()).ok())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader::{FitMode, ReadingDirection, SpreadMode};

    fn state(page: usize) -> SavedReaderState {
        SavedReaderState {
            current_page: page,
            settings: BookSettings {
                direction: ReadingDirection::Ltr,
                spread_mode: SpreadMode::Auto,
                fit_mode: FitMode::Half,
                wide_single: true,
            },
        }
    }

    #[test]
    fn epub_positions_are_kept_per_book() {
        let store = Store::in_memory().expect("in-memory store");
        let book = BookKey::local(Path::new("/books/a.epub"));
        assert_eq!(store.epub_position(&book).expect("readable"), None);

        let position = |cfi: &str, fraction| EpubPosition {
            cfi: cfi.to_owned(),
            fraction,
        };
        let first = position("epubcfi(/6/2)", 0.1);
        store.save_epub_position(&book, &first).expect("writable");
        let later = position("epubcfi(/6/8!/4/2)", 0.6);
        store.save_epub_position(&book, &later).expect("writable");
        assert_eq!(store.epub_position(&book).expect("readable"), Some(later));
    }

    #[test]
    fn epub_settings_default_until_saved() {
        use crate::epub::{EpubTheme, WritingMode};

        let store = Store::in_memory().expect("in-memory store");
        assert_eq!(
            store.epub_settings().expect("readable"),
            EpubSettings::default()
        );

        let chosen = EpubSettings {
            theme: EpubTheme::Dark,
            font_size: FontSize::new(140),
            writing_mode: WritingMode::Vertical,
            font: EpubFont::Family("IPAexMincho".to_owned()),
        };
        store.save_epub_settings(&chosen).expect("writable");
        assert_eq!(store.epub_settings().expect("readable"), chosen);
    }

    #[test]
    fn default_book_settings_default_until_saved() {
        use crate::reader::{FitMode, ReadingDirection, SpreadMode};

        let store = Store::in_memory().expect("in-memory store");
        assert_eq!(
            store.default_book_settings().expect("readable"),
            BookSettings::default()
        );

        let chosen = BookSettings {
            direction: ReadingDirection::Ltr,
            spread_mode: SpreadMode::Auto,
            fit_mode: FitMode::Height,
            wide_single: true,
        };
        store.save_default_book_settings(chosen).expect("writable");
        assert_eq!(store.default_book_settings().expect("readable"), chosen);
    }

    #[test]
    fn the_installation_id_is_made_once() {
        let store = Store::in_memory().expect("store");
        let id = store.installation_id().expect("made");
        assert_eq!(id.len(), 32);
        assert_eq!(store.installation_id().expect("read"), id);
        let other = Store::in_memory().expect("store");
        assert_ne!(other.installation_id().expect("made"), id);
    }

    #[test]
    fn servers_are_added_changed_and_deleted() {
        let store = Store::in_memory().expect("store");
        let home = ServerProfile::new(
            "Home",
            "https://books.example/opds",
            Auth::Basic {
                username: "reader".to_owned(),
            },
            CertificatePolicy::AcceptInvalid,
        )
        .expect("valid");
        let work = ServerProfile::new(
            "Work",
            "http://10.0.0.2:3000/opds",
            Auth::Bearer,
            CertificatePolicy::Verify,
        )
        .expect("valid");
        let home_id = store.add_server(&home).expect("added");
        let work_id = store.add_server(&work).expect("added");
        store
            .set_progress_sync(home_id, Some("/opds/books/{bookId}/progress"))
            .expect("recorded");

        let servers = store.servers().expect("listed");
        assert_eq!(
            servers,
            [
                Server {
                    id: home_id,
                    profile: home,
                    progress_sync: Some("/opds/books/{bookId}/progress".to_owned()),
                },
                Server {
                    id: work_id,
                    profile: work.clone(),
                    progress_sync: None,
                },
            ]
        );

        let moved = ServerProfile::new(
            "Home",
            "https://other.example/opds",
            Auth::None,
            CertificatePolicy::Verify,
        )
        .expect("valid");
        store.update_server(home_id, &moved).expect("updated");
        store.delete_server(work_id).expect("deleted");
        assert_eq!(
            store.servers().expect("listed"),
            [Server {
                id: home_id,
                profile: moved,
                progress_sync: None,
            }]
        );
    }

    fn profile(name: &str) -> ServerProfile {
        ServerProfile::new(
            name,
            "https://books.example/opds",
            Auth::None,
            CertificatePolicy::Verify,
        )
        .expect("valid")
    }

    #[test]
    fn a_deleted_server_id_is_never_given_again() {
        let store = Store::in_memory().expect("store");
        let first = store.add_server(&profile("First")).expect("added");
        let second = store.add_server(&profile("Second")).expect("added");
        store.delete_server(second).expect("deleted");
        let third = store.add_server(&profile("Third")).expect("added");
        assert_ne!(third, second);
        assert_ne!(third, first);
    }

    #[test]
    fn servers_of_an_older_database_keep_their_ids_and_none_is_reused() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let path = dir.path().join("bookwall.sqlite3");
        {
            let old = Connection::open(&path).expect("opens");
            old.execute_batch(
                "CREATE TABLE servers (
                     id INTEGER PRIMARY KEY, name TEXT NOT NULL, base_url TEXT NOT NULL,
                     auth TEXT NOT NULL, username TEXT, accept_invalid_certs INTEGER NOT NULL,
                     progress_sync TEXT, created_at INTEGER NOT NULL
                 ) STRICT;
                 INSERT INTO servers VALUES
                     (1, 'Home', 'https://books.example/opds', 'none', NULL, 0, NULL, 0),
                     (2, 'Work', 'https://work.example/opds', 'none', NULL, 0, '/p', 0);",
            )
            .expect("old schema");
        }
        let store = Store::open(&path).expect("store");
        let servers = store.servers().expect("listed");
        let ids: Vec<ServerId> = servers.iter().map(|server| server.id).collect();
        assert_eq!(ids, [ServerId::new(1), ServerId::new(2)]);
        assert_eq!(servers[1].progress_sync.as_deref(), Some("/p"));

        store.delete_server(ServerId::new(2)).expect("deleted");
        let added = store.add_server(&profile("New")).expect("added");
        assert_eq!(added, ServerId::new(3));
        drop(store);
        Store::open(&path).expect("opens again without rebuilding");
    }

    #[test]
    fn the_server_to_connect_to_is_forgotten_with_the_server() {
        let store = Store::in_memory().expect("store");
        let profile = ServerProfile::new(
            "Home",
            "https://books.example/opds",
            Auth::None,
            CertificatePolicy::Verify,
        )
        .expect("valid");
        let home = store.add_server(&profile).expect("added");
        let work = store.add_server(&profile).expect("added");
        assert_eq!(store.auto_connect().expect("read"), None);

        store.set_auto_connect(Some(home)).expect("written");
        store.delete_server(work).expect("deleted");
        assert_eq!(store.auto_connect().expect("read"), Some(home));
        store.delete_server(home).expect("deleted");
        assert_eq!(store.auto_connect().expect("read"), None);

        let other = store.add_server(&profile).expect("added");
        store.set_auto_connect(Some(other)).expect("written");
        store.set_auto_connect(None).expect("written");
        assert_eq!(store.auto_connect().expect("read"), None);
    }

    #[test]
    fn unread_books_have_no_state() {
        let store = Store::in_memory().expect("in-memory store");
        let book = BookKey::local(Path::new("/books/a.cbz"));
        assert_eq!(store.reader_state(&book).expect("readable"), None);
    }

    #[test]
    fn state_is_kept_per_book_and_replaced_on_save() {
        let store = Store::in_memory().expect("in-memory store");
        let (a, b) = (
            BookKey::local(Path::new("/books/a.cbz")),
            BookKey::local(Path::new("/books/b.cbz")),
        );
        store.save_reader_state(&a, &state(3)).expect("writable");
        store.save_reader_state(&b, &state(7)).expect("writable");
        store.save_reader_state(&a, &state(4)).expect("writable");
        assert_eq!(store.reader_state(&a).expect("readable"), Some(state(4)));
        assert_eq!(store.reader_state(&b).expect("readable"), Some(state(7)));
    }

    #[test]
    fn state_survives_reopening_the_file() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let path = dir.path().join("nested/bookwall.db");
        let book = BookKey::local(Path::new("/books/a.cbz"));
        Store::open(&path)
            .expect("creates the database")
            .save_reader_state(&book, &state(12))
            .expect("writable");
        let reopened = Store::open(&path).expect("reopens the database");
        assert_eq!(
            reopened.reader_state(&book).expect("readable"),
            Some(state(12))
        );
    }
}

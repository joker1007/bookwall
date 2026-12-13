//! Durable application state in SQLite.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, params};

use crate::reader::BookSettings;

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
";

/// Identifies a book across sessions.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BookKey(String);

impl BookKey {
    /// The key of a local book, by its canonical path.
    #[must_use]
    pub fn local(path: &Path) -> Self {
        Self(format!("local:{}", path.display()))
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

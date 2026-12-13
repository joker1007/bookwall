//! Durable application state in SQLite.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, params};

use crate::epub::{EpubPosition, EpubSettings, FontSize};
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

const EPUB_THEME: &str = "epub.theme";
const EPUB_FONT_SIZE: &str = "epub.font_size";
const EPUB_WRITING_MODE: &str = "epub.writing_mode";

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
        })
    }

    /// # Errors
    ///
    /// Fails when the database cannot be written.
    pub fn save_epub_settings(&self, settings: EpubSettings) -> Result<(), StoreError> {
        let font_size = settings.font_size.percent().to_string();
        for (key, value) in [
            (EPUB_THEME, settings.theme.as_str()),
            (EPUB_FONT_SIZE, font_size.as_str()),
            (EPUB_WRITING_MODE, settings.writing_mode.as_str()),
        ] {
            self.connection.execute(
                "INSERT INTO app_settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                [key, value],
            )?;
        }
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
        };
        store.save_epub_settings(chosen).expect("writable");
        assert_eq!(store.epub_settings().expect("readable"), chosen);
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

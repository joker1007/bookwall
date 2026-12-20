//! Browsing the catalog of a server.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use serde::Deserialize;
use url::Url;

use crate::disk_cache::{CacheKey, DiskCache};
use crate::natural_order;
use crate::opds::{Acquisition, Book, Entry, Feed, SeriesLink};
use crate::remote::{Remote, RemoteError, Revalidated, Verb};
use crate::server::ServerId;
use crate::source::RemotePageSource;

/// What a book file other than an EPUB is kept as; its content tells its kind.
pub(crate) const BOOK_FILE_EXTENSION: &str = "bin";

/// How many feeds a split feed is followed through.
const MAX_FEED_PARTS: usize = 50;

/// A response kept with the `ETag` it was tagged with.
struct KeptResponse {
    etag: String,
    body: String,
}

impl KeptResponse {
    /// An `ETag` holds no line breaks, so the first line is the `ETag`.
    fn encode(etag: &str, body: &str) -> String {
        format!("{etag}\n{body}")
    }

    fn decode(bytes: Vec<u8>) -> Option<Self> {
        let mut body = String::from_utf8(bytes).ok()?;
        let end = body.find('\n')?;
        let etag = body[..end].to_owned();
        body.drain(..=end);
        Some(Self { etag, body })
    }
}

/// The reading progress of a feed's books, given apart from the feed.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FeedProgress {
    books: HashMap<i64, BookProgress>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct BookProgress {
    book_id: i64,
    /// Counted from 0.
    current_page: usize,
    last_read_at: Option<String>,
}

#[derive(Deserialize)]
struct ProgressList {
    progress: Vec<BookProgress>,
}

impl FeedProgress {
    /// Shows the progress on the books of `feed` streamed page by page; a
    /// book it leaves out has not been read.
    pub fn apply(&self, feed: &mut Feed) {
        for entry in &mut feed.entries {
            let Entry::Book(book) = entry else {
                continue;
            };
            let read = book.numeric_id().and_then(|id| self.books.get(&id));
            let Some(pages) = &mut book.pages else {
                continue;
            };
            let last_page = pages.page_count.saturating_sub(1);
            pages.last_read = read.map(|read| read.current_page.min(last_page));
            pages.last_read_date = read.and_then(|read| read.last_read_at.clone());
        }
    }
}

/// Where the progress of the books of `feed`, fetched from `url`, is given,
/// when the server gives it apart from the feed.
#[must_use]
pub fn progress_url(url: &Url, feed: &Feed) -> Option<Url> {
    url.join(feed.links.progress.as_deref()?).ok()
}

/// A server being browsed: its connection and what is kept of it on disk.
#[derive(Debug)]
pub struct Catalog {
    server: ServerId,
    remote: Remote,
    cache: Arc<DiskCache>,
}

impl Catalog {
    #[must_use]
    pub fn new(server: ServerId, remote: Remote, cache: Arc<DiskCache>) -> Self {
        Self {
            server,
            remote,
            cache,
        }
    }

    #[must_use]
    pub fn server(&self) -> ServerId {
        self.server
    }

    #[must_use]
    pub fn remote(&self) -> &Remote {
        &self.remote
    }

    #[must_use]
    pub fn cache(&self) -> &DiskCache {
        &self.cache
    }

    /// Marks `books`, by the numbers in their ids, as favorites through the
    /// link a feed gives for it.
    ///
    /// # Errors
    ///
    /// Fails when the request fails.
    pub fn add_favorites(&self, favorites: &Url, books: &[i64]) -> Result<(), RemoteError> {
        let body = serde_json::json!({ "book_ids": books });
        self.remote
            .send_json(Verb::Post, favorites, body.to_string())
    }

    /// Adds `books` to the collection whose feed is at `collection`.
    ///
    /// # Errors
    ///
    /// Fails when the request fails.
    pub fn add_to_collection(&self, collection: &Url, books: &[i64]) -> Result<(), RemoteError> {
        let mut members = collection.clone();
        let path = format!("{}/books", collection.path().trim_end_matches('/'));
        members.set_path(&path);
        let body = serde_json::json!({ "book_ids": books });
        self.remote
            .send_json(Verb::Post, &members, body.to_string())
    }

    /// Fetches the feed at `url`, whole: the feeds that continue it are
    /// appended, with their links made relative to `url`'s site as written.
    ///
    /// # Errors
    ///
    /// Fails when the first feed cannot be fetched. A continuation that fails
    /// ends the feed where it is.
    pub fn feed(&self, url: &Url) -> Result<Feed, RemoteError> {
        let mut feed: Feed = self.revalidated(url, Remote::revalidate_feed)?.parse()?;
        let mut part_url = url.clone();
        for _ in 1..MAX_FEED_PARTS {
            let Some(next) = feed.links.next.take() else {
                break;
            };
            let Ok(next_url) = part_url.join(&next) else {
                break;
            };
            match self
                .revalidated(&next_url, Remote::revalidate_feed)
                .and_then(|body| Ok(body.parse::<Feed>()?))
            {
                Ok(part) => {
                    feed.entries.extend(part.entries);
                    feed.links.next = part.links.next;
                    part_url = next_url;
                }
                Err(error) => {
                    tracing::warn!(%error, url = %next_url, "cannot fetch the rest of a feed");
                    break;
                }
            }
        }
        if let Some(progress_url) = progress_url(url, &feed) {
            match self.feed_progress(&progress_url) {
                Ok(progress) => progress.apply(&mut feed),
                Err(error) => tracing::warn!(%error, %url, "cannot fetch the progress of a feed"),
            }
        }
        Ok(feed)
    }

    /// The reading progress of a feed's books, from where the feed links to it.
    ///
    /// # Errors
    ///
    /// Fails when the progress cannot be fetched or read.
    pub fn feed_progress(&self, progress_url: &Url) -> Result<FeedProgress, RemoteError> {
        let body = self.revalidated(progress_url, Remote::revalidate)?;
        let list: ProgressList =
            serde_json::from_str(&body).map_err(|error| RemoteError::Answer(error.into()))?;
        let books = list.progress.into_iter().map(|read| (read.book_id, read));
        Ok(FeedProgress {
            books: books.collect(),
        })
    }

    /// The text at `url`, from the disk cache while the server says it is
    /// unchanged.
    fn revalidated(
        &self,
        url: &Url,
        fetch: impl Fn(&Remote, &Url, Option<&str>) -> Result<Revalidated, RemoteError>,
    ) -> Result<String, RemoteError> {
        let key = CacheKey::response(self.server, url.as_str());
        let kept = self.cache.get(&key).and_then(KeptResponse::decode);
        let etag = kept.as_ref().map(|kept| kept.etag.as_str());
        match fetch(&self.remote, url, etag)? {
            // Without a kept body no `ETag` was sent, so nothing can be unchanged.
            Revalidated::Unchanged => kept
                .map(|kept| kept.body)
                .ok_or_else(|| RemoteError::Answer("not modified, though no ETag was sent".into())),
            Revalidated::Changed { body, etag } => {
                if let Some(etag) = etag {
                    let kept = KeptResponse::encode(&etag, &body);
                    if let Err(error) = self.cache.put(&key, kept.as_bytes()) {
                        tracing::warn!(%error, %url, "cannot keep a response");
                    }
                }
                Ok(body)
            }
        }
    }

    /// The encoded cover image at `url`, from the disk cache when it is kept there.
    ///
    /// # Errors
    ///
    /// Fails when the image cannot be fetched.
    pub fn cover(&self, url: &Url) -> Result<Vec<u8>, RemoteError> {
        let key = CacheKey::cover(self.server, url.as_str());
        if let Some(bytes) = self.cache.get(&key) {
            return Ok(bytes);
        }
        let bytes = self.remote.bytes(url)?;
        if let Err(error) = self.cache.put(&key, &bytes) {
            tracing::warn!(%error, "cannot cache a cover");
        }
        Ok(bytes)
    }

    /// The pages of `book`, which the feed at `feed` listed, when the server
    /// streams them. The file of a CBZ book that fits the cache well is
    /// downloaded meanwhile, and the pages are read from it once it is on disk.
    #[must_use]
    pub fn page_source(self: &Arc<Self>, feed: &Url, book: &Book) -> Option<RemotePageSource> {
        let pages = book.pages.clone()?;
        let source = RemotePageSource::new(Arc::clone(self), feed.clone(), book.id.clone(), pages);
        let file = book.acquisition.as_ref().filter(|acquisition| {
            // A file that would push most else out of the cache is streamed only.
            is_cbz(acquisition)
                && acquisition
                    .size
                    .is_none_or(|size| size <= self.cache.capacity() / 2)
        });
        if let Some(url) = file.and_then(|acquisition| feed.join(&acquisition.href).ok()) {
            source.fetch_file(url);
        }
        Some(source)
    }

    /// Downloads the file of `book`, which the feed at `feed` listed, into the
    /// disk cache, unless it is kept there already.
    ///
    /// # Errors
    ///
    /// Fails when the book has no file to download or the download fails.
    pub fn book_file(&self, feed: &Url, book: &Book) -> Result<PathBuf, BookFileError> {
        let acquisition = book.acquisition.as_ref().ok_or(BookFileError::NoFile)?;
        let key = self.file_key(book);
        if let Some(path) = self.cache.path(&key) {
            return Ok(path);
        }
        let url = feed
            .join(&acquisition.href)
            .map_err(BookFileError::InvalidUrl)?;
        let path = self
            .cache
            .put_with(&key, |file| self.remote.download(&url, file))?;
        Ok(path)
    }

    /// Whether the whole file of `book` is kept in the disk cache.
    #[must_use]
    pub fn keeps_book_file(&self, book: &Book) -> bool {
        self.cache.contains(&self.file_key(book))
    }

    fn file_key(&self, book: &Book) -> CacheKey {
        let extension = if book.is_epub() {
            "epub"
        } else {
            BOOK_FILE_EXTENSION
        };
        CacheKey::file(self.server, &book.id, extension)
    }
}

fn is_cbz(acquisition: &Acquisition) -> bool {
    const MIMES: [&str; 3] = [
        "application/x-cbz",
        "application/vnd.comicbook+zip",
        "application/zip",
    ];
    let mime = acquisition.mime.as_deref();
    let path = acquisition
        .href
        .split(['?', '#'])
        .next()
        .unwrap_or_default();
    let extension = path.rsplit_once('.').map(|(_, extension)| extension);
    mime.is_some_and(|mime| MIMES.contains(&mime))
        || extension.is_some_and(|extension| {
            extension.eq_ignore_ascii_case("cbz") || extension.eq_ignore_ascii_case("zip")
        })
}

#[derive(Debug, thiserror::Error)]
pub enum BookFileError {
    #[error("the catalog offers no file for the book")]
    NoFile,
    #[error("the catalog links the book's file at an invalid address")]
    InvalidUrl(#[source] url::ParseError),
    #[error("cannot download the book")]
    Download(#[from] RemoteError),
}

/// The order a feed's books are shown in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortOrder {
    /// As the server lists them.
    #[default]
    Catalog,
    Title,
    /// By series name, then by title within a series; books in no series last.
    Series,
    Author,
    /// By when they were added to the library, newest first.
    Newest,
}

impl SortOrder {
    pub const ALL: [Self; 5] = [
        Self::Catalog,
        Self::Title,
        Self::Series,
        Self::Author,
        Self::Newest,
    ];
}

/// Narrows a feed's entries to those whose text holds every word of a query,
/// letter case aside.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EntryFilter {
    words: Vec<String>,
}

impl EntryFilter {
    /// Splits `query` at whitespace into words, lowercased.
    #[must_use]
    pub fn new(query: &str) -> Self {
        Self {
            words: query.split_whitespace().map(str::to_lowercase).collect(),
        }
    }

    /// Whether every entry is let through.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// Whether `text`, as [`searchable_text`] gives it, holds every word.
    #[must_use]
    pub fn matches(&self, text: &str) -> bool {
        self.words.iter().all(|word| text.contains(word.as_str()))
    }

    /// Whether this lets through only entries that `other` lets through.
    #[must_use]
    pub fn narrows(&self, other: &Self) -> bool {
        other
            .words
            .iter()
            .all(|wider| self.words.iter().any(|word| word.contains(wider.as_str())))
    }
}

/// What an [`EntryFilter`] looks through for an entry: the title, authors and
/// tags of a book, the title and summary of a link to another feed.
#[must_use]
pub fn searchable_text(entry: &Entry) -> String {
    let mut text = String::new();
    let mut add = |part: &str| {
        if !text.is_empty() {
            text.push('\n');
        }
        text.extend(part.chars().flat_map(char::to_lowercase));
    };
    match entry {
        Entry::Book(book) => {
            add(&book.title);
            book.authors.iter().for_each(|author| add(&author.name));
            book.tags.iter().for_each(|tag| add(tag));
        }
        Entry::Navigation(navigation) => {
            add(&navigation.title);
            navigation.summary.iter().for_each(|summary| add(summary));
        }
    }
    text
}

/// The positions of `feed`'s entries in the order to show them: links to
/// other feeds first, as listed, then the books in `order`.
#[must_use]
pub fn arrange(feed: &Feed, order: SortOrder) -> Vec<usize> {
    let (mut books, mut arranged): (Vec<usize>, Vec<usize>) =
        (0..feed.entries.len()).partition(|&index| matches!(feed.entries[index], Entry::Book(_)));
    let book = |index: usize| match &feed.entries[index] {
        Entry::Book(book) => book,
        Entry::Navigation(_) => unreachable!("only books were kept"),
    };
    let by_title = |a: &Book, b: &Book| natural_order::compare(&a.title, &b.title);
    // The sort is stable, so books that compare equal stay as the server lists them.
    match order {
        SortOrder::Catalog => {}
        SortOrder::Title => books.sort_by(|&a, &b| by_title(book(a), book(b))),
        SortOrder::Series => books.sort_by(|&a, &b| {
            let (a, b) = (book(a), book(b));
            let (a_series, b_series) = (a.series.as_ref(), b.series.as_ref());
            missing_last(a_series.map(series_name), b_series.map(series_name))
                .then_with(|| missing_last(a_series.map(|s| &*s.href), b_series.map(|s| &*s.href)))
                .then_with(|| by_title(a, b))
        }),
        SortOrder::Author => books.sort_by(|&a, &b| {
            let (a, b) = (book(a), book(b));
            let authors = missing_last(
                a.authors.first().map(|author| author.name.as_str()),
                b.authors.first().map(|author| author.name.as_str()),
            );
            authors.then_with(|| by_title(a, b))
        }),
        // ISO 8601 timestamps of one server compare as text.
        SortOrder::Newest => books.sort_by(|&a, &b| book(b).added.cmp(&book(a).added)),
    }
    arranged.extend(books);
    arranged
}

fn series_name(series: &SeriesLink) -> &str {
    series.name.as_deref().unwrap_or(&series.href)
}

fn missing_last(a: Option<&str>, b: Option<&str>) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) => natural_order::compare(a, b),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

#[cfg(test)]
mod tests {
    use crate::opds::{Author, Navigation, PageStream};

    use super::*;

    fn book(title: &str, author: Option<&str>, added: &str) -> Entry {
        Entry::Book(Book {
            title: title.to_owned(),
            authors: author.into_iter().map(Author::named).collect(),
            added: Some(added.to_owned()),
            pages: Some(PageStream::new("/p/{pageNumber}".to_owned(), 1)),
            ..Book::default()
        })
    }

    fn in_series(entry: Entry, series: &str) -> Entry {
        let Entry::Book(book) = entry else {
            unreachable!("a book is given")
        };
        Entry::Book(Book {
            series: Some(SeriesLink {
                href: format!("/opds/series/{series}"),
                name: Some(series.to_owned()),
            }),
            ..book
        })
    }

    fn titles(feed: &Feed, order: SortOrder) -> Vec<&str> {
        let arranged = arrange(feed, order);
        arranged
            .iter()
            .map(|&index| feed.entries[index].title())
            .collect()
    }

    #[test]
    fn a_filter_lets_through_entries_holding_every_word_in_any_case() {
        let comic = Entry::Book(Book {
            title: "Night Comic 3".to_owned(),
            authors: vec![Author::named("Baker")],
            tags: vec!["SF".to_owned()],
            ..Book::default()
        });
        let link = Entry::Navigation(Navigation {
            title: "Series".to_owned(),
            summary: Some("12 冊".to_owned()),
            ..Navigation::default()
        });
        let matches =
            |query: &str, entry: &Entry| EntryFilter::new(query).matches(&searchable_text(entry));
        assert!(matches("", &comic));
        assert!(matches("night", &comic));
        assert!(matches("baker  sf", &comic));
        assert!(matches("sf comic", &comic));
        assert!(!matches("baker fantasy", &comic));
        assert!(matches("12 冊", &link));
        assert!(!matches("baker", &link));
    }

    #[test]
    fn a_filter_knows_when_it_narrows_another() {
        let filter = EntryFilter::new;
        assert!(filter("nigh").narrows(&filter("nig")));
        assert!(filter("night baker").narrows(&filter("night")));
        assert!(filter("night").narrows(&filter("")));
        assert!(!filter("nig").narrows(&filter("nigh")));
        assert!(!filter("day").narrows(&filter("night")));
    }

    #[test]
    fn books_are_sorted_after_the_links_to_other_feeds() {
        let feed = Feed {
            entries: vec![
                book("Vol 10", Some("Baker"), "2026-01-03T00:00:00Z"),
                Entry::Navigation(Navigation {
                    title: "Series".to_owned(),
                    ..Navigation::default()
                }),
                book("Vol 2", None, "2026-01-05T00:00:00Z"),
                book("Vol 1", Some("Adams"), "2026-01-01T00:00:00Z"),
                book("Another", Some("Baker"), "2026-01-04T00:00:00Z"),
            ],
            ..Feed::default()
        };
        assert_eq!(
            titles(&feed, SortOrder::Catalog),
            ["Series", "Vol 10", "Vol 2", "Vol 1", "Another"]
        );
        assert_eq!(
            titles(&feed, SortOrder::Title),
            ["Series", "Another", "Vol 1", "Vol 2", "Vol 10"]
        );
        assert_eq!(
            titles(&feed, SortOrder::Author),
            ["Series", "Vol 1", "Another", "Vol 10", "Vol 2"]
        );
        assert_eq!(
            titles(&feed, SortOrder::Newest),
            ["Series", "Vol 2", "Another", "Vol 10", "Vol 1"]
        );
    }

    #[test]
    fn books_are_sorted_by_series_then_title_with_books_in_no_series_last() {
        let added = "2026-01-01T00:00:00Z";
        let feed = Feed {
            entries: vec![
                book("Loose", None, added),
                in_series(book("Beta 10", None, added), "Beta"),
                in_series(book("Alpha 2", None, added), "Alpha"),
                book("Another", None, added),
                in_series(book("Beta 9", None, added), "Beta"),
                in_series(book("Alpha 1", None, added), "Alpha"),
            ],
            ..Feed::default()
        };
        assert_eq!(
            titles(&feed, SortOrder::Series),
            [
                "Alpha 1", "Alpha 2", "Beta 9", "Beta 10", "Another", "Loose"
            ]
        );
    }
}

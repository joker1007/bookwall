//! Browsing a server's catalog: the feeds opened so far and their covers.

use std::collections::HashSet;
use std::sync::Arc;

use bookwall_core::cache::PageCache;
use bookwall_core::catalog::{Catalog, EntryFilter, SortOrder, arrange, searchable_text};
use bookwall_core::disk_cache::DiskCache;
use bookwall_core::opds::{Book, Entry, Feed, FeedLinks};
use bookwall_core::page::PageImage;
use bookwall_core::remote::Remote;
use bookwall_core::server::{SecretStore, Server};
use relm4::gtk::gdk;
use url::Url;

use super::servers::describe_remote;
use crate::reader::texture::describe;

/// Covers are scaled down to fit a square of this many pixels.
const COVER_SIDE: u32 = 320;
/// Memory spent on decoded covers, in bytes.
const COVER_BUDGET: usize = 96 * 1024 * 1024;

/// How a feed's entries are laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Layout {
    /// Covers with titles.
    #[default]
    Grid,
    /// Rows with the details of each book.
    List,
}

impl Layout {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Grid => "grid",
            Self::List => "list",
        }
    }

    pub(super) fn named(name: &str) -> Option<Self> {
        [Self::Grid, Self::List]
            .into_iter()
            .find(|layout| layout.name() == name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::large_enum_variant,
    reason = "one state per feed page opened; boxing it would gain nothing"
)]
pub enum FeedState {
    Loading,
    Loaded(Feed),
    Failed(String),
}

/// One feed of the catalog, opened from the one before it.
#[derive(Debug)]
pub struct FeedPage {
    pub(super) id: u64,
    pub(super) url: Url,
    pub(super) title: String,
    pub(super) state: FeedState,
    pub(super) sort: SortOrder,
    /// What was typed to narrow the entries shown down.
    pub(super) filter: String,
    /// Counts the changes to what the page shows.
    pub(super) revision: u64,
    /// The positions in the feed of the entries selected.
    pub(super) selected: Vec<usize>,
    /// The book the page details, when it details one.
    pub(super) detail: Option<Box<Detail>>,
}

/// A book a page details, with what it was listed with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detail {
    pub book: Book,
    /// The feed the book was listed in, which its links are relative to.
    pub source: Url,
    /// What that feed links to, such as where favorites are marked.
    pub links: FeedLinks,
    /// The feed of the book's series, which the page lists.
    pub series: Option<Url>,
}

impl FeedPage {
    #[must_use]
    pub fn title(&self) -> &str {
        &self.title
    }

    #[must_use]
    pub fn url(&self) -> &Url {
        &self.url
    }

    #[must_use]
    pub fn state(&self) -> &FeedState {
        &self.state
    }

    #[must_use]
    pub fn sort(&self) -> SortOrder {
        self.sort
    }

    #[must_use]
    pub fn id(&self) -> u64 {
        self.id
    }

    #[must_use]
    pub fn filter(&self) -> &str {
        &self.filter
    }

    /// The positions in the feed of the entries selected.
    #[must_use]
    pub fn selected(&self) -> &[usize] {
        &self.selected
    }

    #[must_use]
    pub fn detail(&self) -> Option<&Detail> {
        self.detail.as_deref()
    }

    /// The book whose details are shown, with the URL its links are relative
    /// to: the book a page details, as its series lists it when it does, or
    /// else the only entry selected, when it is a book.
    #[must_use]
    pub fn shown_book(&self) -> Option<(&Book, &Url)> {
        let feed = self.feed();
        if let Some(detail) = &self.detail {
            let listed = feed.and_then(|feed| feed.books().find(|book| book.id == detail.book.id));
            return Some(match listed {
                Some(book) => (book, &self.url),
                None => (&detail.book, &detail.source),
            });
        }
        match (self.selected.as_slice(), feed) {
            ([entry], Some(feed)) => match feed.entries.get(*entry)? {
                Entry::Book(book) => Some((book, &self.url)),
                Entry::Navigation(_) => None,
            },
            _ => None,
        }
    }

    /// What the server lets be done with books listed on this page.
    #[must_use]
    pub fn links(&self) -> Option<&FeedLinks> {
        match &self.detail {
            Some(detail) => Some(&detail.links),
            None => self.feed().map(|feed| &feed.links),
        }
    }

    /// The books selected that a Bookwall server can act on, known to it by
    /// the numbers in their ids.
    #[must_use]
    pub fn selected_books(&self) -> Vec<&Book> {
        let Some(feed) = self.feed() else {
            return Vec::new();
        };
        let books = self
            .selected
            .iter()
            .filter_map(|&entry| match feed.entries.get(entry)? {
                Entry::Book(book) => book.numeric_id().is_some().then_some(book),
                Entry::Navigation(_) => None,
            });
        books.collect()
    }

    /// The entries [`Self::entries`] gives that the filter lets through. Each
    /// call works the entries' text out again: the feed view keeps its own.
    #[must_use]
    pub fn matching_entries(&self) -> Vec<(usize, &Entry)> {
        let filter = EntryFilter::new(&self.filter);
        let mut entries = self.entries();
        entries.retain(|(_, entry)| filter.matches(&searchable_text(entry)));
        entries
    }

    #[must_use]
    pub fn feed(&self) -> Option<&Feed> {
        match &self.state {
            FeedState::Loaded(feed) => Some(feed),
            FeedState::Loading | FeedState::Failed(_) => None,
        }
    }

    /// The feed's entries in the order they are shown, each with its position in the feed.
    #[must_use]
    pub fn entries(&self) -> Vec<(usize, &Entry)> {
        let Some(feed) = self.feed() else {
            return Vec::new();
        };
        let arranged = arrange(feed, self.sort);
        arranged
            .into_iter()
            .map(|index| (index, &feed.entries[index]))
            .collect()
    }

    /// Changes the feed shown, when it has arrived.
    pub(super) fn update_feed(&mut self, update: impl FnOnce(&mut Feed)) {
        if let FeedState::Loaded(feed) = &mut self.state {
            update(feed);
            self.revision += 1;
        }
    }

    pub(super) fn set_state(&mut self, state: FeedState) {
        self.state = state;
        self.selected.clear();
        self.revision += 1;
    }
}

/// The server whose catalog is open and the feeds opened in it, the root first.
#[derive(Debug)]
pub struct Browsing {
    pub(super) server: Server,
    /// Set once the server's secret has been read.
    pub(super) catalog: Option<Arc<Catalog>>,
    pub(super) pages: Vec<FeedPage>,
}

impl Browsing {
    #[must_use]
    pub fn server(&self) -> &Server {
        &self.server
    }

    #[must_use]
    pub fn pages(&self) -> &[FeedPage] {
        &self.pages
    }
}

/// Which part of the sidebar a section belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SectionKind {
    /// The catalog's root feed.
    Top,
    /// A feed the root feed leads to.
    Feed,
    /// One of the server's libraries.
    Library,
}

/// A place of the catalog the sidebar leads to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub title: String,
    pub url: Url,
    pub icon: &'static str,
    pub kind: SectionKind,
}

/// The id a Bookwall server gives the root feed's entry for its libraries.
pub(super) const LIBRARIES_ID: &str = "urn:bookwall:libraries";

/// The sections the root feed at `url` leads to, the root first. The entries
/// Bookwall servers give are named as in its web client; the libraries are
/// left to `library_sections`.
#[must_use]
pub(super) fn root_sections(root: &Feed, url: &Url) -> Vec<Section> {
    let top = Section {
        title: "トップ".to_owned(),
        url: url.clone(),
        icon: "go-home-symbolic",
        kind: SectionKind::Top,
    };
    let feeds = root.entries.iter().filter_map(|entry| match entry {
        Entry::Navigation(navigation) if navigation.id != LIBRARIES_ID => {
            let (title, icon) = match navigation.id.as_str() {
                "urn:bookwall:recent" => ("最近追加された本", "document-new-symbolic"),
                "urn:bookwall:recent-reads" => ("最近読んだ本", "document-open-recent-symbolic"),
                "urn:bookwall:favorites" => ("お気に入り", "starred-symbolic"),
                "urn:bookwall:series" => ("シリーズ", "view-paged-symbolic"),
                "urn:bookwall:authors" => ("著者", "system-users-symbolic"),
                "urn:bookwall:tags" => ("タグ", "user-bookmarks-symbolic"),
                "urn:bookwall:collections" => ("コレクション", "folder-documents-symbolic"),
                _ => (navigation.title.as_str(), "folder-symbolic"),
            };
            Some(Section {
                title: title.to_owned(),
                url: url.join(&navigation.href).ok()?,
                icon,
                kind: SectionKind::Feed,
            })
        }
        Entry::Navigation(_) | Entry::Book(_) => None,
    });
    std::iter::once(top).chain(feeds).collect()
}

/// The libraries listed by the feed at `url`.
#[must_use]
pub(super) fn library_sections(libraries: &Feed, url: &Url) -> Vec<Section> {
    let navigations = libraries.entries.iter().filter_map(|entry| match entry {
        Entry::Navigation(navigation) => Some(navigation),
        Entry::Book(_) => None,
    });
    navigations
        .filter_map(|navigation| {
            Some(Section {
                title: navigation.title.clone(),
                url: url.join(&navigation.href).ok()?,
                icon: "folder-symbolic",
                kind: SectionKind::Library,
            })
        })
        .collect()
}

/// A collection of a server that books can be added to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Collection {
    pub title: String,
    /// The collection's feed.
    pub url: Url,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PickerState {
    Loading,
    Loaded(Vec<Collection>),
    Failed(String),
}

/// Choosing the collection books are added to.
#[derive(Debug)]
pub struct CollectionPicker {
    /// Tells this picker's dialog from those closed before.
    pub(super) dialog: u64,
    /// The numbers in the books' ids.
    pub(super) books: Vec<i64>,
    /// Names the books, as notices do.
    pub(super) title: String,
    pub(super) state: PickerState,
}

impl CollectionPicker {
    /// Names the books being added: the title of one, the count of more.
    #[must_use]
    pub fn title(&self) -> &str {
        &self.title
    }

    #[must_use]
    pub fn state(&self) -> &PickerState {
        &self.state
    }
}

/// Lists the collections of the feed at `url`.
pub(super) fn fetch_collections(catalog: &Catalog, url: &Url) -> Result<Vec<Collection>, String> {
    let feed = catalog.feed(url).map_err(|error| describe_remote(&error))?;
    let collections = feed.entries.iter().filter_map(|entry| match entry {
        Entry::Navigation(navigation) => Some(Collection {
            title: navigation.title.clone(),
            url: url.join(&navigation.href).ok()?,
        }),
        Entry::Book(_) => None,
    });
    Ok(collections.collect())
}

/// Covers fetched at once. More would not come sooner from one server, and
/// would hold back the covers in view behind those that are not.
const COVER_FETCHES: usize = 12;

/// Decoded covers by URL, and which are wanted, on their way or cannot be had.
#[derive(Debug)]
pub struct Covers {
    textures: PageCache<String, gdk::Texture>,
    /// The covers to fetch, oldest request first, with the cells that show each.
    waiting: Vec<(String, usize)>,
    loading: HashSet<String>,
    failed: HashSet<String>,
}

impl Default for Covers {
    fn default() -> Self {
        Self {
            textures: PageCache::new(COVER_BUDGET),
            waiting: Vec::new(),
            loading: HashSet::new(),
            failed: HashSet::new(),
        }
    }
}

impl Covers {
    pub(super) fn texture(&mut self, url: &str) -> Option<gdk::Texture> {
        self.textures.get(url).cloned()
    }

    #[must_use]
    pub fn is_loaded(&self, url: &str) -> bool {
        self.textures.contains(url)
    }

    /// Lets the covers that could not be fetched be tried again.
    pub(super) fn retry_failed(&mut self) {
        self.failed.clear();
    }

    /// Notes that a cell shows the cover at `url`, to fetch it unless it is
    /// loaded, on its way, or known to be missing.
    pub(super) fn want(&mut self, url: &str) {
        if self.is_loaded(url) || self.failed.contains(url) || self.loading.contains(url) {
            return;
        }
        match self.waiting.iter_mut().find(|(waiting, _)| waiting == url) {
            Some((_, cells)) => *cells += 1,
            None => self.waiting.push((url.to_owned(), 1)),
        }
    }

    /// Notes that a cell no longer shows the cover at `url`. A cover no cell
    /// shows is not fetched.
    pub(super) fn forget(&mut self, url: &str) {
        let Some(position) = self.waiting.iter().position(|(waiting, _)| waiting == url) else {
            return;
        };
        self.waiting[position].1 -= 1;
        if self.waiting[position].1 == 0 {
            self.waiting.remove(position);
        }
    }

    /// The cover to fetch next, if another fetch may start: the one `pick`
    /// chooses, by position, among those waiting.
    pub(super) fn next(&mut self, pick: impl FnOnce(&[&str]) -> usize) -> Option<String> {
        if self.loading.len() >= COVER_FETCHES || self.waiting.is_empty() {
            return None;
        }
        let waiting: Vec<&str> = self.waiting.iter().map(|(url, _)| url.as_str()).collect();
        let picked = pick(&waiting).min(waiting.len() - 1);
        let (url, _) = self.waiting.remove(picked);
        self.loading.insert(url.clone());
        Some(url)
    }

    pub(super) fn finish(&mut self, url: &str, texture: Option<(gdk::Texture, usize)>) {
        self.loading.remove(url);
        match texture {
            Some((texture, cost)) => self.textures.insert(url.to_owned(), texture, cost),
            None => {
                self.failed.insert(url.to_owned());
            }
        }
    }
}

const MIB: u64 = 1 << 20;
const GIB: u64 = 1 << 30;

/// How much of its capacity the disk cache uses, as shown in header bars.
#[must_use]
pub fn describe_cache_usage(used: u64, capacity: u64) -> String {
    format!("キャッシュ {} / {}", byte_size(used), byte_size(capacity))
}

fn byte_size(bytes: u64) -> String {
    if bytes < GIB {
        return format!("{} MiB", bytes / MIB);
    }
    let tenths = (bytes * 10 + GIB / 2) / GIB;
    if tenths.is_multiple_of(10) {
        format!("{} GiB", tenths / 10)
    } else {
        format!("{}.{} GiB", tenths / 10, tenths % 10)
    }
}

/// Connects to `server`, reading its secret, unless `catalog` is connected
/// already; then fetches the feed at `url`.
pub(super) fn fetch_feed(
    server: &Server,
    catalog: Option<Arc<Catalog>>,
    secrets: &dyn SecretStore,
    cache: &Arc<DiskCache>,
    url: &Url,
) -> (Option<Arc<Catalog>>, Result<Feed, String>) {
    let catalog = if let Some(catalog) = catalog {
        catalog
    } else {
        {
            let secret = match secrets.secret(server.id) {
                Ok(secret) => secret,
                Err(error) => {
                    tracing::warn!(
                        error = &error as &dyn std::error::Error,
                        "cannot read a secret"
                    );
                    // Going on without it would only be refused, as if the
                    // password were wrong.
                    if server.profile.auth().needs_secret() {
                        let reason = describe(&error);
                        let notice =
                            format!("キーリングからパスワードを読めませんでした: {reason}");
                        return (None, Err(notice));
                    }
                    None
                }
            };
            match Remote::new(&server.profile, secret.as_deref()) {
                Ok(remote) => Arc::new(Catalog::new(server.id, remote, Arc::clone(cache))),
                Err(error) => return (None, Err(describe_remote(&error))),
            }
        }
    };
    let feed = catalog.feed(url).map_err(|error| describe_remote(&error));
    (Some(catalog), feed)
}

/// Fetches the cover at `url` and scales it down for display.
pub(super) fn fetch_cover(catalog: &Catalog, url: &str) -> Option<PageImage> {
    let parsed = Url::parse(url).ok()?;
    let fetched = catalog.cover(&parsed);
    let bytes = fetched
        .inspect_err(|error| tracing::debug!(%error, url, "cannot fetch a cover"))
        .ok()?;
    let image = PageImage::decode(&bytes).ok()?;
    Some(image.into_thumbnail(COVER_SIDE))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn oldest(_: &[&str]) -> usize {
        0
    }

    #[test]
    fn covers_are_fetched_a_few_at_once_in_the_order_picked() {
        let mut covers = Covers::default();
        for cover in 0..COVER_FETCHES + 2 {
            covers.want(&format!("/covers/{cover}"));
        }
        let newest = |waiting: &[&str]| waiting.len() - 1;
        let last = format!("/covers/{}", COVER_FETCHES + 1);
        assert_eq!(covers.next(newest), Some(last));
        for cover in 0..COVER_FETCHES - 1 {
            assert_eq!(covers.next(oldest), Some(format!("/covers/{cover}")));
        }
        assert_eq!(covers.next(oldest), None, "no more are fetched at once");

        covers.finish("/covers/0", None);
        covers.want("/covers/0");
        covers.want("/covers/1");
        let waited = format!("/covers/{}", COVER_FETCHES - 1);
        assert_eq!(covers.next(oldest), Some(waited));
        assert_eq!(covers.next(oldest), None, "neither is fetched again");
    }

    #[test]
    fn a_cover_no_cell_shows_is_not_fetched() {
        let mut covers = Covers::default();
        covers.want("/covers/gone");
        covers.want("/covers/shared");
        covers.want("/covers/shared");
        covers.forget("/covers/gone");
        covers.forget("/covers/shared");
        covers.forget("/covers/unknown");
        assert_eq!(covers.next(oldest).as_deref(), Some("/covers/shared"));
        assert_eq!(covers.next(oldest), None);
    }

    #[test]
    fn cache_usage_is_told_in_mib_below_a_gib() {
        assert_eq!(
            describe_cache_usage(0, 10 * GIB),
            "キャッシュ 0 MiB / 10 GiB"
        );
        assert_eq!(
            describe_cache_usage(512 * MIB + 1, 10 * GIB),
            "キャッシュ 512 MiB / 10 GiB"
        );
        assert_eq!(
            describe_cache_usage(GIB + GIB / 4, 10 * GIB),
            "キャッシュ 1.3 GiB / 10 GiB"
        );
        assert_eq!(
            describe_cache_usage(3 * GIB, 20 * GIB),
            "キャッシュ 3 GiB / 20 GiB"
        );
    }
}

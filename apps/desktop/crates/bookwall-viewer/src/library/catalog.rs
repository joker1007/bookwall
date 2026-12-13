//! Browsing a server's catalog: the feeds opened so far and their covers.

use std::collections::HashSet;
use std::sync::Arc;

use bookwall_core::cache::PageCache;
use bookwall_core::catalog::{Catalog, SortOrder, arrange};
use bookwall_core::disk_cache::DiskCache;
use bookwall_core::opds::{Entry, Feed};
use bookwall_core::page::PageImage;
use bookwall_core::remote::Remote;
use bookwall_core::server::{SecretStore, Server};
use relm4::gtk::gdk;
use url::Url;

use super::servers::describe_remote;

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
    /// Counts the changes to what the page shows.
    pub(super) revision: u64,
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

    pub(super) fn set_state(&mut self, state: FeedState) {
        self.state = state;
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

/// Choosing the collection a book is added to.
#[derive(Debug)]
pub struct CollectionPicker {
    /// The number in the book's id.
    pub(super) book: i64,
    pub(super) title: String,
    pub(super) state: PickerState,
}

impl CollectionPicker {
    /// The title of the book being added.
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

/// Decoded covers by URL, and which are on their way or cannot be had.
#[derive(Debug)]
pub struct Covers {
    textures: PageCache<String, gdk::Texture>,
    loading: HashSet<String>,
    failed: HashSet<String>,
}

impl Default for Covers {
    fn default() -> Self {
        Self {
            textures: PageCache::new(COVER_BUDGET),
            loading: HashSet::new(),
            failed: HashSet::new(),
        }
    }
}

impl Covers {
    pub(super) fn texture(&mut self, url: &str) -> Option<gdk::Texture> {
        self.textures.get(&url.to_owned()).cloned()
    }

    #[must_use]
    pub fn is_loaded(&self, url: &str) -> bool {
        self.textures.contains(&url.to_owned())
    }

    /// Notes that the cover at `url` is being fetched. `false` when there
    /// is no need: it is loaded, on its way, or known to be missing.
    pub(super) fn start(&mut self, url: &str) -> bool {
        if self.is_loaded(url) || self.failed.contains(url) {
            return false;
        }
        self.loading.insert(url.to_owned())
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

/// Connects to `server`, reading its secret, unless `catalog` is connected
/// already; then fetches the feed at `url`.
pub(super) fn fetch_feed(
    server: &Server,
    catalog: Option<Arc<Catalog>>,
    secrets: &dyn SecretStore,
    cache: &Arc<DiskCache>,
    url: &Url,
) -> (Option<Arc<Catalog>>, Result<Feed, String>) {
    let catalog = match catalog {
        Some(catalog) => catalog,
        None => {
            let secret = secrets.secret(server.id).unwrap_or_else(|error| {
                tracing::warn!(
                    error = &error as &dyn std::error::Error,
                    "cannot read a secret"
                );
                None
            });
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

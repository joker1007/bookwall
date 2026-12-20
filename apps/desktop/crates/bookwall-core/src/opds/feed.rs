/// MIME type of a reflowable EPUB, which is read as a file rather than streamed page by page.
const EPUB_MIME: &str = "application/epub+zip";
/// What a page stream's href holds in place of the page number.
const PAGE_TOKEN: &str = "{pageNumber}";
const BOOK_ID_TOKEN: &str = "{bookId}";

/// A parsed OPDS feed. Its hrefs are as written in the document, to be
/// resolved against the URL the feed was fetched from.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Feed {
    pub title: String,
    pub id: String,
    pub entries: Vec<Entry>,
    pub facets: Vec<Facet>,
    pub links: FeedLinks,
}

impl Feed {
    pub fn books(&self) -> impl Iterator<Item = &Book> {
        self.entries.iter().filter_map(|entry| match entry {
            Entry::Book(book) => Some(book),
            Entry::Navigation(_) => None,
        })
    }
}

/// What a feed says about itself and about the server, beyond its entries.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FeedLinks {
    pub this: Option<String>,
    /// The feed that continues this one, when the server splits long feeds.
    pub next: Option<String>,
    /// Where a Bookwall server syncs reading progress, with a book id placeholder.
    pub progress_sync: Option<String>,
    /// Where a Bookwall server takes books to mark as favorites.
    pub favorites: Option<String>,
    /// The feed of a Bookwall server's collections.
    pub collections: Option<String>,
    /// Where a Bookwall server gives the progress of this feed's books, when
    /// the feed was asked for without it.
    pub progress: Option<String>,
}

impl FeedLinks {
    /// The progress endpoint of the book `book_id`, when the server syncs progress.
    #[must_use]
    pub fn progress_href(template: &str, book_id: i64) -> String {
        template.replace(BOOK_ID_TOKEN, &book_id.to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::large_enum_variant,
    reason = "most entries are books; boxing them would cost an allocation each"
)]
pub enum Entry {
    /// A link to another feed.
    Navigation(Navigation),
    Book(Book),
}

impl Entry {
    #[must_use]
    pub fn title(&self) -> &str {
        match self {
            Self::Navigation(navigation) => &navigation.title,
            Self::Book(book) => &book.title,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Navigation {
    pub title: String,
    pub id: String,
    pub href: String,
    pub summary: Option<String>,
    /// A representative cover, such as a series' first volume.
    pub cover: Cover,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Cover {
    pub image: Option<String>,
    pub thumbnail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Book {
    pub title: String,
    pub id: String,
    pub authors: Vec<Author>,
    pub tags: Vec<String>,
    pub summary: Option<String>,
    pub language: Option<String>,
    /// MIME type of the book's file.
    pub format: Option<String>,
    pub acquisition: Option<Acquisition>,
    pub cover: Cover,
    pub pages: Option<PageStream>,
    /// When the book was added to the library, as an ISO 8601 timestamp.
    pub added: Option<String>,
    pub series: Option<SeriesLink>,
}

impl Book {
    /// The id a Bookwall server knows the book by, from an id like `urn:bookwall:book:42`.
    #[must_use]
    pub fn numeric_id(&self) -> Option<i64> {
        self.id.rsplit(':').next()?.parse().ok()
    }

    #[must_use]
    pub fn is_epub(&self) -> bool {
        let acquired = self
            .acquisition
            .as_ref()
            .and_then(|file| file.mime.as_deref());
        self.format.as_deref() == Some(EPUB_MIME) || acquired == Some(EPUB_MIME)
    }

    /// Whether a reader can open the book: by streaming its pages or as an EPUB file.
    #[must_use]
    pub fn is_readable(&self) -> bool {
        self.pages.is_some() || (self.is_epub() && self.acquisition.is_some())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Author {
    pub name: String,
    /// The feed of the author's books, when the server gives one.
    pub href: Option<String>,
}

impl Author {
    #[must_use]
    pub fn named(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            href: None,
        }
    }
}

/// Where a book's file is downloaded from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Acquisition {
    pub href: String,
    pub mime: Option<String>,
    /// In bytes. An estimate for books the server packs on the fly.
    pub size: Option<u64>,
}

/// The pages of an image book, served one by one (OPDS Page Streaming Extension).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageStream {
    template: String,
    pub page_count: usize,
    /// The page the server knows was read last, counted from 0.
    pub last_read: Option<usize>,
    pub last_read_date: Option<String>,
}

impl PageStream {
    #[must_use]
    pub fn new(template: String, page_count: usize) -> Self {
        Self {
            template,
            page_count,
            last_read: None,
            last_read_date: None,
        }
    }

    /// The href of the page at `index`, counted from 0.
    #[must_use]
    pub fn page_href(&self, index: usize) -> String {
        self.template.replace(PAGE_TOKEN, &index.to_string())
    }
}

/// The feed of the series a book belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeriesLink {
    pub href: String,
    pub name: Option<String>,
}

/// A way to filter or sort the feed, as a link to the feed with it applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Facet {
    pub href: String,
    pub title: Option<String>,
    pub group: Option<String>,
    pub count: Option<u64>,
    pub active: bool,
}

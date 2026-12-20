use bookwall_core::book::OpenBook;
use bookwall_core::epub::EpubPosition;
use bookwall_core::local::LocalTarget;
use bookwall_core::server::ServerId;
use bookwall_core::store::BookKey;
use bookwall_core::sync::ProgressSync;

/// Where the book in a reader window comes from.
#[derive(Debug, Clone)]
pub enum BookOrigin {
    Local(LocalTarget),
    Remote(RemoteBook),
}

/// A book in the catalog of a server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteBook {
    pub server: ServerId,
    /// The id the catalog gives the book.
    pub id: String,
    pub title: String,
    /// The feed of the book's series, listing it in volume order.
    pub series: Option<url::Url>,
}

/// A book of a server's catalog, ready to be read.
#[derive(Debug)]
pub struct RemoteOpen {
    pub book: RemoteBook,
    pub content: OpenBook,
    /// The page the server knows was read last, counted from 0.
    pub server_page: Option<usize>,
    /// Where the server knows an EPUB was left.
    pub server_epub: Option<EpubPosition>,
    /// Where the server keeps the book's progress, if it does.
    pub sync: Option<ProgressSync>,
    /// The book whose reader window this one takes the place of.
    pub replaces: Option<RemoteBook>,
}

impl BookOrigin {
    /// What the book's position and settings are saved under.
    #[must_use]
    pub fn key(&self) -> BookKey {
        match self {
            Self::Local(target) => BookKey::local(&target.path),
            Self::Remote(book) => BookKey::remote(book.server, &book.id),
        }
    }

    #[must_use]
    pub fn title(&self) -> String {
        match self {
            Self::Local(target) => {
                let name = target.path.file_name();
                name.map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default()
            }
            Self::Remote(book) => book.title.clone(),
        }
    }
}

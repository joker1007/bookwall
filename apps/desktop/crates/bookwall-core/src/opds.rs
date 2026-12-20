//! OPDS catalogs: the feeds a server publishes and what they link to.

mod feed;
mod parse;

pub use feed::{
    Acquisition, Author, Book, Cover, Entry, Facet, Feed, FeedLinks, Navigation, PageStream,
    SeriesLink,
};
pub use parse::ParseFeedError;

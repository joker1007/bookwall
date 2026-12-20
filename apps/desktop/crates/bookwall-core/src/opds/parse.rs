use std::str::FromStr;

use quick_xml::Reader;
use quick_xml::escape::resolve_predefined_entity;
use quick_xml::events::{BytesStart, Event};

use super::feed::{
    Acquisition, Author, Book, Cover, Entry, Facet, Feed, Navigation, PageStream, SeriesLink,
};

const ACQUISITION_REL: &str = "http://opds-spec.org/acquisition";
const IMAGE_REL: &str = "http://opds-spec.org/image";
const THUMBNAIL_REL: &str = "http://opds-spec.org/image/thumbnail";
const PAGE_STREAM_REL: &str = "http://vaemendis.net/opds-pse/stream";
const FACET_REL: &str = "http://opds-spec.org/facet";
/// A book's link to the feed of its series; Bookwall servers use it for nothing else.
const SERIES_REL: &str = "related";
const PROGRESS_SYNC_REL: &str = "https://bookwall.joker1007.net/rel/progress-sync";
const FAVORITES_REL: &str = "https://bookwall.joker1007.net/rel/favorites";
const COLLECTIONS_REL: &str = "https://bookwall.joker1007.net/rel/collections";
const PROGRESS_REL: &str = "https://bookwall.joker1007.net/rel/progress";

/// The document is not an OPDS feed that can be read.
#[derive(Debug, thiserror::Error)]
pub enum ParseFeedError {
    #[error("malformed XML")]
    Xml(#[source] Box<dyn std::error::Error + Send + Sync>),
    #[error("the document is not a feed")]
    NotAFeed,
}

impl From<quick_xml::Error> for ParseFeedError {
    fn from(source: quick_xml::Error) -> Self {
        Self::Xml(source.into())
    }
}

impl FromStr for Feed {
    type Err = ParseFeedError;

    /// Parses an Atom feed. Elements and attributes are matched by their local
    /// names, whatever prefix the document binds their namespaces to.
    fn from_str(xml: &str) -> Result<Self, Self::Err> {
        let mut reader = Reader::from_str(xml);
        loop {
            match reader.read_event()? {
                Event::Start(start) if local(&start) == "feed" => return read_feed(&mut reader),
                Event::Start(_) | Event::Empty(_) | Event::Eof => {
                    return Err(ParseFeedError::NotAFeed);
                }
                _ => {}
            }
        }
    }
}

fn read_feed(reader: &mut Reader<&[u8]>) -> Result<Feed, ParseFeedError> {
    let mut feed = Feed::default();
    loop {
        match reader.read_event()? {
            Event::Start(start) => match local(&start) {
                "entry" => feed.entries.extend(read_entry(reader)?),
                "title" => feed.title = read_text(reader)?,
                "id" => feed.id = read_text(reader)?,
                "link" => {
                    feed_link(&mut feed, &Link::read(&start));
                    skip(reader)?;
                }
                _ => skip(reader)?,
            },
            Event::Empty(start) if local(&start) == "link" => {
                feed_link(&mut feed, &Link::read(&start));
            }
            Event::End(_) | Event::Eof => return Ok(feed),
            _ => {}
        }
    }
}

fn feed_link(feed: &mut Feed, link: &Link) {
    let Some(href) = link.href.clone() else {
        return;
    };
    match link.rel.as_deref() {
        Some("self") => feed.links.this = Some(href),
        Some("next") => feed.links.next = Some(href),
        Some(FACET_REL) => feed.facets.push(Facet {
            href,
            title: link.title.clone(),
            group: link.facet_group.clone(),
            count: link.count.as_deref().and_then(|count| count.parse().ok()),
            active: link.active_facet.as_deref() == Some("true"),
        }),
        Some(PROGRESS_SYNC_REL) => feed.links.progress_sync = Some(href),
        Some(FAVORITES_REL) => feed.links.favorites = Some(href),
        Some(COLLECTIONS_REL) => feed.links.collections = Some(href),
        Some(PROGRESS_REL) => feed.links.progress = Some(href),
        _ => {}
    }
}

/// What an entry holds before it is known to be a book or a link to a feed.
#[derive(Default)]
struct RawEntry {
    book: Book,
    /// The first link that is none of the kinds a book carries.
    navigation: Option<String>,
}

impl RawEntry {
    fn link(&mut self, link: Link) {
        let Some(href) = link.href else {
            return;
        };
        match link.rel.as_deref() {
            Some(ACQUISITION_REL) => {
                self.book.acquisition = Some(Acquisition {
                    href,
                    mime: link.mime,
                    size: link.length.and_then(|length| length.parse().ok()),
                });
            }
            Some(IMAGE_REL) => self.book.cover.image = Some(href),
            Some(THUMBNAIL_REL) => self.book.cover.thumbnail = Some(href),
            Some(PAGE_STREAM_REL) => {
                let count = link.count.and_then(|count| count.parse().ok());
                let mut pages = PageStream::new(href, count.unwrap_or(0));
                // The extension counts the last read page from 1.
                pages.last_read = link
                    .last_read
                    .and_then(|page| page.parse::<usize>().ok())
                    .and_then(|page| page.checked_sub(1));
                pages.last_read_date = link.last_read_date;
                self.book.pages = Some(pages);
            }
            Some(SERIES_REL) => {
                self.book.series = Some(SeriesLink {
                    href,
                    name: link.title,
                });
            }
            _ => {
                self.navigation.get_or_insert(href);
            }
        }
    }

    fn finish(self) -> Option<Entry> {
        let book = self.book;
        if book.acquisition.is_some() || book.pages.is_some() {
            return Some(Entry::Book(book));
        }
        Some(Entry::Navigation(Navigation {
            title: book.title,
            id: book.id,
            href: self.navigation?,
            summary: book.summary,
            cover: Cover {
                image: book.cover.image,
                thumbnail: book.cover.thumbnail,
            },
        }))
    }
}

/// Reads an entry up to its end tag. Entries that link nowhere are dropped.
fn read_entry(reader: &mut Reader<&[u8]>) -> Result<Option<Entry>, ParseFeedError> {
    let mut entry = RawEntry::default();
    loop {
        match reader.read_event()? {
            Event::Start(start) => match local(&start) {
                "title" => entry.book.title = read_text(reader)?,
                "id" => entry.book.id = read_text(reader)?,
                "published" => entry.book.added = non_empty(read_text(reader)?),
                "content" | "summary" => {
                    let text = non_empty(read_text(reader)?);
                    if entry.book.summary.is_none() {
                        entry.book.summary = text;
                    }
                }
                "language" => entry.book.language = non_empty(read_text(reader)?),
                "format" => entry.book.format = non_empty(read_text(reader)?),
                "author" => entry.book.authors.extend(read_author(reader)?),
                "link" => {
                    entry.link(Link::read(&start));
                    skip(reader)?;
                }
                _ => skip(reader)?,
            },
            Event::Empty(start) => match local(&start) {
                "link" => entry.link(Link::read(&start)),
                "category" => entry.book.tags.extend(attribute(&start, "term")),
                _ => {}
            },
            Event::End(_) | Event::Eof => return Ok(entry.finish()),
            _ => {}
        }
    }
}

fn read_author(reader: &mut Reader<&[u8]>) -> Result<Option<Author>, ParseFeedError> {
    let (mut name, mut href) = (None, None);
    loop {
        match reader.read_event()? {
            Event::Start(start) => match local(&start) {
                "name" => name = non_empty(read_text(reader)?),
                "uri" => href = non_empty(read_text(reader)?),
                _ => skip(reader)?,
            },
            Event::End(_) | Event::Eof => return Ok(name.map(|name| Author { name, href })),
            _ => {}
        }
    }
}

/// The attributes of a link that feeds use, whatever their prefixes.
#[derive(Default)]
struct Link {
    rel: Option<String>,
    href: Option<String>,
    mime: Option<String>,
    title: Option<String>,
    length: Option<String>,
    count: Option<String>,
    last_read: Option<String>,
    last_read_date: Option<String>,
    facet_group: Option<String>,
    active_facet: Option<String>,
}

impl Link {
    fn read(start: &BytesStart) -> Self {
        let mut link = Self::default();
        for attribute in start.attributes().with_checks(false).flatten() {
            let Ok(value) = attribute.normalized_value(quick_xml::XmlVersion::Implicit1_0) else {
                continue;
            };
            let slot = match attribute.key.local_name().into_inner() {
                "rel" => &mut link.rel,
                "href" => &mut link.href,
                "type" => &mut link.mime,
                "title" => &mut link.title,
                "length" => &mut link.length,
                "count" => &mut link.count,
                "lastRead" => &mut link.last_read,
                "lastReadDate" => &mut link.last_read_date,
                "facetGroup" => &mut link.facet_group,
                "activeFacet" => &mut link.active_facet,
                _ => continue,
            };
            *slot = Some(value.into_owned());
        }
        link
    }
}

fn local<'a>(start: &'a BytesStart) -> &'a str {
    start.local_name().into_inner()
}

fn attribute(start: &BytesStart, name: &str) -> Option<String> {
    start
        .attributes()
        .with_checks(false)
        .flatten()
        .find(|attribute| attribute.key.local_name().into_inner() == name)
        .and_then(|attribute| {
            let value = attribute.normalized_value(quick_xml::XmlVersion::Implicit1_0);
            value.ok().map(std::borrow::Cow::into_owned)
        })
}

fn non_empty(text: String) -> Option<String> {
    (!text.is_empty()).then_some(text)
}

/// The text of the element whose start tag was just read, without its markup, trimmed.
fn read_text(reader: &mut Reader<&[u8]>) -> Result<String, ParseFeedError> {
    let mut text = String::new();
    let mut depth = 0_usize;
    loop {
        match reader.read_event()? {
            Event::Text(part) => text.push_str(&part.xml10_content()),
            Event::CData(part) => text.push_str(&part.xml10_content()),
            Event::GeneralRef(reference) => {
                if let Some(character) = reference.resolve_char_ref()? {
                    text.push(character);
                } else if let Some(entity) = resolve_predefined_entity(&reference.xml10_content()) {
                    text.push_str(entity);
                }
            }
            Event::Start(_) => depth += 1,
            Event::End(_) if depth == 0 => break,
            Event::End(_) => depth -= 1,
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(text.trim().to_owned())
}

/// Skips the rest of the element whose start tag was just read.
fn skip(reader: &mut Reader<&[u8]>) -> Result<(), ParseFeedError> {
    let mut depth = 0_usize;
    loop {
        match reader.read_event()? {
            Event::Start(_) => depth += 1,
            Event::End(_) if depth == 0 => return Ok(()),
            Event::End(_) => depth -= 1,
            Event::Eof => return Ok(()),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom" xmlns:opds="http://opds-spec.org/2010/catalog"
      xmlns:pse="http://vaemendis.net/opds-pse/ns" xmlns:dc="http://purl.org/dc/elements/1.1/"
      xmlns:thr="http://purl.org/syndication/thread/1.0">"#;

    fn parse(body: &str) -> Feed {
        let xml = format!("{HEAD}{body}</feed>");
        xml.parse().expect("the feed parses")
    }

    #[test]
    fn a_navigation_feed_lists_its_sub_catalogs() {
        let feed = parse(
            r#"<title>Bookwall</title><id>urn:bookwall:root</id>
            <updated>2026-01-01T00:00:00Z</updated>
            <link rel="self" href="/opds" type="application/atom+xml;profile=opds-catalog;kind=navigation"/>
            <link rel="start" href="/opds/recent"/>
            <link rel="https://bookwall.joker1007.net/rel/progress-sync" href="/opds/books/{bookId}/progress" type="application/json"/>
            <entry><title>Tom &amp; Jerry &#x3042;</title><id>urn:bookwall:nav:series</id>
              <link rel="subsection" href="/opds/series" type="application/atom+xml"/>
              <content type="text">All series</content>
              <link rel="http://opds-spec.org/image" href="/covers/1.jpg"/>
              <link rel="http://opds-spec.org/image/thumbnail" href="/covers/1-thumb.jpg"/>
            </entry>
            <entry><title>Nowhere</title><id>x</id></entry>"#,
        );
        assert_eq!(feed.title, "Bookwall");
        assert_eq!(feed.id, "urn:bookwall:root");
        assert_eq!(feed.links.this.as_deref(), Some("/opds"));
        assert_eq!(
            feed.links.progress_sync.as_deref(),
            Some("/opds/books/{bookId}/progress")
        );
        assert_eq!(
            feed.entries,
            [Entry::Navigation(Navigation {
                title: "Tom & Jerry \u{3042}".to_owned(),
                id: "urn:bookwall:nav:series".to_owned(),
                href: "/opds/series".to_owned(),
                summary: Some("All series".to_owned()),
                cover: Cover {
                    image: Some("/covers/1.jpg".to_owned()),
                    thumbnail: Some("/covers/1-thumb.jpg".to_owned()),
                },
            })]
        );
    }

    #[test]
    fn an_acquisition_feed_lists_books() {
        let feed = parse(
            r#"<title>Recent</title><id>urn:bookwall:recent</id>
            <link rel="https://bookwall.joker1007.net/rel/favorites" href="/opds/favorites"/>
            <link rel="https://bookwall.joker1007.net/rel/collections" href="/opds/collections"/>
            <link rel="http://opds-spec.org/facet" href="/opds/recent?sort=title" title="Title"
                  opds:facetGroup="Sort" thr:count="12" opds:activeFacet="true"/>
            <link rel="http://opds-spec.org/facet" href="/opds/recent?sort=added" title="Added" opds:facetGroup="Sort"/>
            <entry>
              <title>Volume 2</title><id>urn:bookwall:book:42</id>
              <updated>2026-01-02T00:00:00Z</updated><published>2026-01-01T00:00:00Z</published>
              <author><name>First Author</name><uri>x</uri></author><author><name>Second</name></author>
              <dc:format>application/vnd.comicbook+zip</dc:format>
              <category term="manga"/><category term="sf"/>
              <content type="text">CBZ · 200 pages</content>
              <link rel="related" href="/opds/series/7" title="The Series"/>
              <link rel="http://opds-spec.org/acquisition" href="/opds/books/42/file.cbz"
                    type="application/vnd.comicbook+zip" length="12345"/>
              <link rel="http://opds-spec.org/image" href="/c/42.jpg" type="image/jpeg"/>
              <link rel="http://opds-spec.org/image/thumbnail" href="/c/42-t.jpg" type="image/jpeg"/>
              <pse:link rel="http://vaemendis.net/opds-pse/stream" href="/opds/books/42/pages/{pageNumber}"
                        type="image/jpeg" pse:count="200" pse:lastRead="13" pse:lastReadDate="2026-01-03T00:00:00Z"/>
            </entry>
            <entry>
              <title>A Novel</title><id>urn:bookwall:book:43</id>
              <dc:format>application/epub+zip</dc:format>
              <link rel="http://opds-spec.org/acquisition" href="/opds/books/43/file.epub" type="application/epub+zip"/>
            </entry>"#,
        );
        assert_eq!(feed.links.favorites.as_deref(), Some("/opds/favorites"));
        assert_eq!(feed.links.collections.as_deref(), Some("/opds/collections"));
        assert_eq!(
            feed.facets,
            [
                Facet {
                    href: "/opds/recent?sort=title".to_owned(),
                    title: Some("Title".to_owned()),
                    group: Some("Sort".to_owned()),
                    count: Some(12),
                    active: true,
                },
                Facet {
                    href: "/opds/recent?sort=added".to_owned(),
                    title: Some("Added".to_owned()),
                    group: Some("Sort".to_owned()),
                    count: None,
                    active: false,
                },
            ]
        );

        let books: Vec<&Book> = feed.books().collect();
        let [comic, novel] = books.as_slice() else {
            panic!("expected two books, got {books:?}");
        };
        assert_eq!(comic.title, "Volume 2");
        assert_eq!(comic.numeric_id(), Some(42));
        assert_eq!(
            comic.authors,
            [
                Author {
                    name: "First Author".to_owned(),
                    href: Some("x".to_owned()),
                },
                Author::named("Second"),
            ]
        );
        assert_eq!(comic.tags, ["manga", "sf"]);
        assert_eq!(comic.summary.as_deref(), Some("CBZ · 200 pages"));
        assert_eq!(comic.added.as_deref(), Some("2026-01-01T00:00:00Z"));
        assert_eq!(
            comic.series,
            Some(SeriesLink {
                href: "/opds/series/7".to_owned(),
                name: Some("The Series".to_owned()),
            })
        );
        assert_eq!(
            comic.acquisition,
            Some(Acquisition {
                href: "/opds/books/42/file.cbz".to_owned(),
                mime: Some("application/vnd.comicbook+zip".to_owned()),
                size: Some(12345),
            })
        );
        assert_eq!(comic.cover.thumbnail.as_deref(), Some("/c/42-t.jpg"));
        let pages = comic.pages.as_ref().expect("the comic streams its pages");
        assert_eq!(pages.page_count, 200);
        assert_eq!(pages.last_read, Some(12));
        assert_eq!(
            pages.last_read_date.as_deref(),
            Some("2026-01-03T00:00:00Z")
        );
        assert_eq!(pages.page_href(0), "/opds/books/42/pages/0");
        assert!(comic.is_readable());
        assert!(!comic.is_epub());

        assert!(novel.is_epub());
        assert!(novel.is_readable());
        assert_eq!(novel.pages, None);
    }

    #[test]
    fn documents_that_are_not_feeds_are_rejected() {
        assert!(matches!(
            "<html><body>login</body></html>".parse::<Feed>(),
            Err(ParseFeedError::NotAFeed)
        ));
        assert!(matches!("".parse::<Feed>(), Err(ParseFeedError::NotAFeed)));
        assert!(matches!(
            "<feed><entry></wrong></feed>".parse::<Feed>(),
            Err(ParseFeedError::Xml(_))
        ));
    }
}

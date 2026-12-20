//! The details of a book: beside a feed, or on a page of their own.

use std::cell::RefCell;
use std::rc::Rc;

use bookwall_core::opds::Book;
use relm4::adw::prelude::*;
use relm4::gtk::pango;
use relm4::{ComponentSender, adw, gtk};
use url::Url;

use super::catalog::Covers;
use super::window::{Books, LibraryInput, LibraryWindow};

const COVER: (i32, i32) = (200, 283);

const EMPTY: &str = "empty";
const MANY: &str = "many";
const BOOK: &str = "book";

/// What the pane shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum PaneContent {
    Empty,
    /// The count of books selected.
    Many(usize),
    One(Box<ShownBook>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ShownBook {
    pub(super) book: Book,
    /// What the book's links are relative to.
    pub(super) base: Url,
    pub(super) favorite: bool,
    pub(super) collect: bool,
    /// Whether the pane is on the book's own page.
    pub(super) detailed: bool,
}

pub(super) struct BookPane {
    pub(super) root: gtk::Stack,
    many: adw::StatusPage,
    many_favorite: gtk::Button,
    many_collect: gtk::Button,
    cover: gtk::Picture,
    placeholder: gtk::Image,
    title: gtk::Label,
    authors: gtk::FlowBox,
    series: gtk::Button,
    tags: gtk::Label,
    facts: gtk::Grid,
    summary: gtk::Label,
    favorite: gtk::Button,
    collect: gtk::Button,
    details: gtk::Button,
    shown: Option<PaneContent>,
    /// The cover the pane shows or waits for.
    cover_url: Option<String>,
    covers: Rc<RefCell<Covers>>,
    sender: ComponentSender<LibraryWindow>,
}

fn action_button(
    label: &str,
    input: impl Fn() -> LibraryInput + 'static,
    sender: &ComponentSender<LibraryWindow>,
) -> gtk::Button {
    let button = gtk::Button::builder().label(label).build();
    button.connect_clicked({
        let sender = sender.clone();
        move |_| sender.input(input())
    });
    button
}

impl BookPane {
    pub(super) fn new(
        covers: &Rc<RefCell<Covers>>,
        sender: &ComponentSender<LibraryWindow>,
    ) -> Self {
        let empty = adw::StatusPage::builder()
            .icon_name("x-office-document-symbolic")
            .title("本を選択すると詳細を表示します")
            .css_classes(["compact"])
            .build();

        let (many, many_favorite, many_collect) = many_page(sender);

        let (frame, cover, placeholder) = cover_frame();

        let (title, authors, series, tags) = heading(sender);

        let (actions, favorite, collect, details) = book_actions(sender);

        let facts = gtk::Grid::builder()
            .halign(gtk::Align::Center)
            .column_spacing(12)
            .row_spacing(4)
            .build();
        let summary = gtk::Label::builder()
            .wrap(true)
            .wrap_mode(pango::WrapMode::WordChar)
            .xalign(0.0)
            .css_classes(["dim-label"])
            .build();

        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .valign(gtk::Align::Start)
            .spacing(12)
            .margin_top(18)
            .margin_bottom(18)
            .margin_start(18)
            .margin_end(18)
            .build();
        content.append(&frame);
        content.append(&title);
        content.append(&authors);
        content.append(&series);
        content.append(&tags);
        content.append(&actions);
        content.append(&facts);
        content.append(&summary);
        let book = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(
                &adw::Clamp::builder()
                    .maximum_size(420)
                    .child(&content)
                    .build(),
            )
            .build();

        let root = gtk::Stack::builder().width_request(280).build();
        root.add_named(&empty, Some(EMPTY));
        root.add_named(&many, Some(MANY));
        root.add_named(&book, Some(BOOK));

        Self {
            root,
            many,
            many_favorite,
            many_collect,
            cover,
            placeholder,
            title,
            authors,
            series,
            tags,
            facts,
            summary,
            favorite,
            collect,
            details,
            shown: None,
            cover_url: None,
            covers: Rc::clone(covers),
            sender: sender.clone(),
        }
    }

    pub(super) fn show(&mut self, content: PaneContent, favorite: bool, collect: bool) {
        if self.shown.as_ref() == Some(&content) {
            return;
        }
        let cover = match &content {
            PaneContent::Empty => {
                self.root.set_visible_child_name(EMPTY);
                None
            }
            PaneContent::Many(count) => {
                self.many.set_title(&format!("{count} 冊を選択中"));
                self.many_favorite.set_visible(favorite);
                self.many_collect.set_visible(collect);
                self.root.set_visible_child_name(MANY);
                None
            }
            PaneContent::One(shown) => {
                self.show_book(shown);
                self.root.set_visible_child_name(BOOK);
                let cover = &shown.book.cover;
                let href = cover.thumbnail.as_ref().or(cover.image.as_ref());
                href.and_then(|href| shown.base.join(href).ok())
                    .map(String::from)
            }
        };
        self.shown = Some(content);
        self.set_cover(cover);
    }

    fn show_book(&self, shown: &ShownBook) {
        let book = &shown.book;
        self.title.set_label(&book.title);

        while let Some(child) = self.authors.first_child() {
            self.authors.remove(&child);
        }
        for (index, author) in book.authors.iter().enumerate() {
            let button = gtk::Button::builder()
                .label(&author.name)
                .css_classes(["flat"])
                .sensitive(author.href.is_some())
                .tooltip_text(format!("{} の本", author.name))
                .build();
            button.connect_clicked({
                let sender = self.sender.clone();
                move |_| sender.input(LibraryInput::OpenAuthor(index))
            });
            self.authors.append(&button);
        }
        self.authors.set_visible(!book.authors.is_empty());

        let series = book.series.as_ref();
        let name = series.map(|series| series.name.as_deref().unwrap_or("シリーズ"));
        self.series
            .set_label(&format!("シリーズ: {}", name.unwrap_or_default()));
        self.series.set_visible(series.is_some());

        self.tags.set_label(&book.tags.join(" · "));
        self.tags.set_visible(!book.tags.is_empty());

        self.favorite
            .set_visible(shown.favorite && book.numeric_id().is_some());
        self.collect
            .set_visible(shown.collect && book.numeric_id().is_some());
        self.details.set_visible(!shown.detailed);

        while let Some(child) = self.facts.first_child() {
            self.facts.remove(&child);
        }
        for (row, (name, value)) in facts(book).into_iter().enumerate() {
            let row = i32::try_from(row).unwrap_or(i32::MAX);
            let name = gtk::Label::builder()
                .label(name)
                .xalign(1.0)
                .css_classes(["dim-label"])
                .build();
            let value = gtk::Label::builder()
                .label(value)
                .xalign(0.0)
                .wrap(true)
                .build();
            self.facts.attach(&name, 0, row, 1, 1);
            self.facts.attach(&value, 1, row, 1, 1);
        }

        self.summary
            .set_label(book.summary.as_deref().unwrap_or_default());
        self.summary.set_visible(book.summary.is_some());
    }

    fn set_cover(&mut self, url: Option<String>) {
        if self.cover_url == url {
            return;
        }
        if let Some(old) = self.cover_url.take() {
            self.sender.input(LibraryInput::CoverUnneeded(old));
        }
        self.cover.set_paintable(gtk::gdk::Paintable::NONE);
        self.cover.set_visible(false);
        self.placeholder.set_visible(true);
        self.cover_url = url;
        if let Some(url) = &self.cover_url
            && !self.show_cover(url)
        {
            self.sender.input(LibraryInput::NeedCover(url.clone()));
        }
    }

    /// Shows the cover at `url` if it has arrived and is the one awaited.
    pub(super) fn cover_loaded(&self, url: &str) {
        if self.cover_url.as_deref() == Some(url) {
            self.show_cover(url);
        }
    }

    fn show_cover(&self, url: &str) -> bool {
        let Some(texture) = self.covers.borrow_mut().texture(url) else {
            return false;
        };
        self.cover.set_paintable(Some(&texture));
        self.cover.set_visible(true);
        self.placeholder.set_visible(false);
        true
    }
}

/// What the details list of a book: its format, pages, progress, when it
/// was added, its size and language, those the feed tells.
fn facts(book: &Book) -> Vec<(&'static str, String)> {
    let mut facts = Vec::new();
    let mime = book.format.as_deref().or_else(|| {
        let acquisition = book.acquisition.as_ref();
        acquisition.and_then(|acquisition| acquisition.mime.as_deref())
    });
    if let Some(mime) = mime {
        facts.push(("形式", format_name(mime).to_owned()));
    }
    if let Some(pages) = &book.pages {
        facts.push(("ページ数", pages.page_count.to_string()));
        if let Some(read) = pages.last_read {
            facts.push(("読書進捗", format!("{} / {}", read + 1, pages.page_count)));
        }
    }
    if let Some(added) = &book.added {
        let date = added.get(..10).unwrap_or(added);
        facts.push(("追加日", date.to_owned()));
    }
    if let Some(size) = book
        .acquisition
        .as_ref()
        .and_then(|acquisition| acquisition.size)
    {
        facts.push(("サイズ", byte_size(size)));
    }
    if let Some(language) = &book.language {
        facts.push(("言語", language.clone()));
    }
    facts
}

fn format_name(mime: &str) -> &str {
    match mime {
        "application/epub+zip" => "EPUB",
        "application/pdf" => "PDF",
        "application/x-cbz" | "application/vnd.comicbook+zip" | "application/zip" => "CBZ",
        other => other,
    }
}

#[expect(
    clippy::cast_precision_loss,
    reason = "a size shown to one decimal place"
)]
fn byte_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// The page shown while several books are selected, and its buttons.
fn many_page(
    sender: &ComponentSender<LibraryWindow>,
) -> (adw::StatusPage, gtk::Button, gtk::Button) {
    let many_favorite = action_button(
        "お気に入りに追加",
        || LibraryInput::AddFavorites(Books::Selected),
        sender,
    );
    let many_collect = action_button(
        "コレクションに追加…",
        || LibraryInput::PickCollection(Books::Selected),
        sender,
    );
    let many_actions = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .halign(gtk::Align::Center)
        .build();
    many_actions.append(&many_favorite);
    many_actions.append(&many_collect);
    let many = adw::StatusPage::builder()
        .icon_name("edit-select-all-symbolic")
        .css_classes(["compact"])
        .child(&many_actions)
        .build();
    (many, many_favorite, many_collect)
}

fn cover_frame() -> (gtk::Box, gtk::Picture, gtk::Image) {
    let cover = gtk::Picture::builder()
        .content_fit(gtk::ContentFit::Contain)
        .can_shrink(true)
        .width_request(COVER.0)
        .height_request(COVER.1)
        .visible(false)
        .build();
    let placeholder = gtk::Image::builder()
        .icon_name("x-office-document-symbolic")
        .pixel_size(64)
        .width_request(COVER.0)
        .height_request(COVER.1)
        .css_classes(["dim-label"])
        .build();
    let frame = gtk::Box::builder()
        .width_request(COVER.0)
        .height_request(COVER.1)
        .halign(gtk::Align::Center)
        .hexpand(false)
        .vexpand(false)
        .build();
    frame.append(&cover);
    frame.append(&placeholder);
    (frame, cover, placeholder)
}

/// What heads the pane of a book: its title, authors, series and tags.
fn heading(
    sender: &ComponentSender<LibraryWindow>,
) -> (gtk::Label, gtk::FlowBox, gtk::Button, gtk::Label) {
    let title = gtk::Label::builder()
        .name("book-title")
        .wrap(true)
        .wrap_mode(pango::WrapMode::WordChar)
        .justify(gtk::Justification::Center)
        .css_classes(["title-3"])
        .build();
    let authors = gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .halign(gtk::Align::Center)
        .max_children_per_line(4)
        .build();
    let series = gtk::Button::builder()
        .css_classes(["flat"])
        .halign(gtk::Align::Center)
        .build();
    series.connect_clicked({
        let sender = sender.clone();
        move |_| sender.input(LibraryInput::OpenSeries)
    });
    let tags = gtk::Label::builder()
        .wrap(true)
        .justify(gtk::Justification::Center)
        .css_classes(["dim-label"])
        .build();
    (title, authors, series, tags)
}

/// The buttons of the pane of a book, and the box that holds them all.
fn book_actions(
    sender: &ComponentSender<LibraryWindow>,
) -> (gtk::Box, gtk::Button, gtk::Button, gtk::Button) {
    let read = action_button("読む", || LibraryInput::ReadShown, sender);
    read.add_css_class("suggested-action");
    let favorite = action_button(
        "お気に入りに追加",
        || LibraryInput::AddFavorites(Books::Shown),
        sender,
    );
    let collect = action_button(
        "コレクションに追加…",
        || LibraryInput::PickCollection(Books::Shown),
        sender,
    );
    let details = action_button(
        "詳細ページを開く",
        || LibraryInput::ShowDetails(None),
        sender,
    );
    let actions = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .build();
    for button in [&read, &favorite, &collect, &details] {
        button.add_css_class("pill");
        actions.append(button);
    }
    (actions, favorite, collect, details)
}

#[cfg(test)]
mod tests {
    use bookwall_core::opds::{Acquisition, PageStream};

    use super::*;

    #[test]
    fn the_facts_of_a_book_are_those_the_feed_tells() {
        let mut pages = PageStream::new("/p/{pageNumber}".to_owned(), 200);
        pages.last_read = Some(9);
        let book = Book {
            format: Some("application/vnd.comicbook+zip".to_owned()),
            pages: Some(pages),
            added: Some("2026-01-02T03:04:05Z".to_owned()),
            acquisition: Some(Acquisition {
                href: "/f".to_owned(),
                mime: None,
                size: Some(3 * 1024 * 1024 + 512 * 1024),
            }),
            ..Book::default()
        };
        assert_eq!(
            facts(&book),
            [
                ("形式", "CBZ".to_owned()),
                ("ページ数", "200".to_owned()),
                ("読書進捗", "10 / 200".to_owned()),
                ("追加日", "2026-01-02".to_owned()),
                ("サイズ", "3.5 MB".to_owned()),
            ]
        );
        assert!(facts(&Book::default()).is_empty());
    }
}

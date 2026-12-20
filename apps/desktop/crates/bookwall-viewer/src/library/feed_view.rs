//! The widgets that show one feed of a catalog.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use bookwall_core::catalog::{EntryFilter, SortOrder, searchable_text};
use bookwall_core::opds::Entry;
use relm4::adw::prelude::*;
use relm4::gtk::{gio, glib, pango};
use relm4::{ComponentSender, adw, gtk};

use super::book_pane::{BookPane, PaneContent, ShownBook};
use super::catalog::{Covers, FeedPage, FeedState, Layout};
use super::window::{Books, LibraryInput, LibraryWindow};

const GRID_COVER: (i32, i32) = (160, 226);
const LIST_COVER: (i32, i32) = (64, 90);

const LOADING: &str = "loading";
const FAILED: &str = "failed";
const EMPTY: &str = "empty";
const NO_MATCH: &str = "no-match";
const ENTRIES: &str = "entries";

/// What a cell shows of an entry. Cells hold it in an `Rc`, so that one
/// can be given a new item for the same card without copying it.
struct Card {
    /// The entry's position in the feed.
    entry: usize,
    title: String,
    /// Authors, tags and the summary, for the list layout.
    details: Vec<String>,
    /// The URL of the cover.
    cover: Option<String>,
    /// The id of the book, for a book.
    book: Option<String>,
    /// The icon shown while there is no cover.
    icon: &'static str,
    /// Pages read and pages in all, when the server knows.
    progress: Option<(usize, usize)>,
    /// What filters look through, as `searchable_text` gives it.
    search: String,
    /// What the server lets the user do with the book.
    actions: BookActions,
}

#[derive(Clone, Copy, Default)]
struct BookActions {
    favorite: bool,
    collect: bool,
}

fn cards(page: &FeedPage) -> Vec<Card> {
    let resolve = |href: &Option<String>| {
        let href = href.as_deref()?;
        page.url().join(href).ok().map(String::from)
    };
    let links = page.feed().map(|feed| &feed.links);
    let offered = BookActions {
        favorite: links.is_some_and(|links| links.favorites.is_some()),
        collect: links.is_some_and(|links| links.collections.is_some()),
    };
    let entries = page.entries();
    let card = |(index, entry): (usize, &Entry)| match entry {
        Entry::Navigation(navigation) => Card {
            entry: index,
            title: navigation.title.clone(),
            details: navigation.summary.iter().cloned().collect(),
            cover: resolve(&navigation.cover.thumbnail)
                .or_else(|| resolve(&navigation.cover.image)),
            icon: "folder-symbolic",
            book: None,
            progress: None,
            search: searchable_text(entry),
            actions: BookActions::default(),
        },
        Entry::Book(book) => {
            let mut details = Vec::new();
            if !book.authors.is_empty() {
                let names: Vec<&str> = book.authors.iter().map(|a| a.name.as_str()).collect();
                details.push(names.join(", "));
            }
            if !book.tags.is_empty() {
                details.push(book.tags.join(" · "));
            }
            details.extend(book.summary.clone());
            let pages = book.pages.as_ref();
            Card {
                entry: index,
                title: book.title.clone(),
                details,
                cover: resolve(&book.cover.thumbnail).or_else(|| resolve(&book.cover.image)),
                icon: "x-office-document-symbolic",
                book: Some(book.id.clone()),
                progress: pages.and_then(|pages| Some((pages.last_read? + 1, pages.page_count))),
                search: searchable_text(entry),
                // The server knows its books by the numbers in their ids.
                actions: match book.numeric_id() {
                    Some(_) => offered,
                    None => BookActions::default(),
                },
            }
        }
    };
    entries.into_iter().map(card).collect()
}

/// The label in a header bar that tells how much the disk cache holds.
pub(super) fn cache_usage_label() -> gtk::Label {
    gtk::Label::builder()
        .css_classes(["dim-label", "caption"])
        .tooltip_text("サーバーから取得したページ、表紙、書籍のキャッシュ")
        .build()
}

fn sort_label(order: SortOrder) -> &'static str {
    match order {
        SortOrder::Catalog => "サーバーの順",
        SortOrder::Title => "タイトル順",
        SortOrder::Series => "シリーズ順",
        SortOrder::Author => "著者順",
        SortOrder::Newest => "追加が新しい順",
    }
}

pub(super) struct FeedView {
    pub(super) id: u64,
    pub(super) page: adw::NavigationPage,
    stack: gtk::Stack,
    failure: adw::StatusPage,
    grid: gtk::GridView,
    selection: gtk::MultiSelection,
    favorite: gtk::Button,
    collect: gtk::Button,
    pane: BookPane,
    /// Holds the pane beside the entries, when the page lists any.
    split: Option<adw::OverlaySplitView>,
    sender: ComponentSender<LibraryWindow>,
    /// Every card of the feed, in the order shown.
    cells: gio::ListStore,
    /// The cards the filter lets through, which the grid shows.
    matching: gtk::FilterListModel,
    filter: gtk::CustomFilter,
    query: Rc<RefCell<EntryFilter>>,
    search_bar: gtk::SearchBar,
    search: gtk::SearchEntry,
    /// The stack's page for the feed's state, before the filter is applied.
    state_page: &'static str,
    grid_cells: gtk::SignalListItemFactory,
    list_cells: gtk::SignalListItemFactory,
    sort: gtk::DropDown,
    facets: gtk::MenuButton,
    facet_rows: gtk::ListBox,
    cache_usage: gtk::Label,
    /// What is on screen, to rebuild only what changed.
    shown: Option<(u64, Layout)>,
    shown_filter: String,
    /// The cells that show each cover.
    cover_cells: HashMap<String, Vec<u32>>,
    /// The cell that shows each book.
    book_cells: HashMap<String, u32>,
    /// The cells bound to an item, to refresh in place: replacing an item in
    /// the model while the grid scrolls makes it lose its place.
    bound: Rc<RefCell<Vec<glib::WeakRef<gtk::ListItem>>>>,
    filler: CellFiller,
}

fn entry_filter(query: &Rc<RefCell<EntryFilter>>) -> gtk::CustomFilter {
    let query = Rc::clone(query);
    gtk::CustomFilter::new(move |item| {
        let query = query.borrow();
        query.is_empty()
            || item
                .downcast_ref::<glib::BoxedAnyObject>()
                .is_some_and(|card| query.matches(&card.borrow::<Rc<Card>>().search))
    })
}

fn entry_grid(
    selection: &gtk::MultiSelection,
    matching: &gtk::FilterListModel,
    sender: &ComponentSender<LibraryWindow>,
) -> gtk::GridView {
    let grid = gtk::GridView::builder().model(selection).build();
    grid.connect_activate({
        let (matching, sender) = (matching.clone(), sender.clone());
        move |_, position| {
            let cell = matching
                .item(position)
                .and_downcast::<glib::BoxedAnyObject>();
            let Some(cell) = cell else {
                return;
            };
            sender.input(LibraryInput::OpenEntry(cell.borrow::<Rc<Card>>().entry));
        }
    });
    grid
}

/// The stack that shows the entries or the feed's state in their place, and
/// the page of it that tells of a failure.
fn state_stack(
    grid: &gtk::GridView,
    sender: &ComponentSender<LibraryWindow>,
) -> (gtk::Stack, adw::StatusPage) {
    let failure = adw::StatusPage::builder()
        .icon_name("dialog-error-symbolic")
        .title("フィードを読み込めませんでした")
        .build();
    let retry = gtk::Button::builder()
        .label("再読み込み")
        .halign(gtk::Align::Center)
        .css_classes(["pill"])
        .build();
    retry.connect_clicked({
        let sender = sender.clone();
        move |_| sender.input(LibraryInput::ReloadFeed)
    });
    failure.set_child(Some(&retry));

    let spinner = gtk::Spinner::builder()
        .spinning(true)
        .width_request(32)
        .height_request(32)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .build();
    let empty = adw::StatusPage::builder()
        .icon_name("folder-symbolic")
        .title("何もありません")
        .build();
    let no_match = adw::StatusPage::builder()
        .icon_name("system-search-symbolic")
        .title("一致するものがありません")
        .build();
    let stack = gtk::Stack::new();
    stack.add_named(&spinner, Some(LOADING));
    stack.add_named(&failure, Some(FAILED));
    stack.add_named(&empty, Some(EMPTY));
    stack.add_named(&no_match, Some(NO_MATCH));
    let scrolled = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(grid)
        .build();
    stack.add_named(&scrolled, Some(ENTRIES));
    (stack, failure)
}

fn sort_drop_down(sender: &ComponentSender<LibraryWindow>) -> gtk::DropDown {
    let labels: Vec<&str> = SortOrder::ALL
        .iter()
        .map(|order| sort_label(*order))
        .collect();
    let sort = gtk::DropDown::from_strings(&labels);
    sort.set_tooltip_text(Some("並び順"));
    sort.connect_selected_notify({
        let sender = sender.clone();
        move |sort| {
            let order = SortOrder::ALL[sort.selected() as usize];
            sender.input(LibraryInput::SetSort(order));
        }
    });
    sort
}

/// The button that offers the facets of a feed, and the rows it lists them in.
fn facet_button(sender: &ComponentSender<LibraryWindow>) -> (gtk::MenuButton, gtk::ListBox) {
    let facet_rows = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .build();
    let facet_popover = gtk::Popover::builder()
        .child(
            &gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .propagate_natural_height(true)
                .max_content_height(480)
                .min_content_width(240)
                .child(&facet_rows)
                .build(),
        )
        .build();
    facet_rows.connect_row_activated({
        let (sender, popover) = (sender.clone(), facet_popover.downgrade());
        move |_, row| {
            // Rows carry the facet's position in the feed as their name.
            if let Ok(facet) = row.widget_name().parse::<usize>() {
                if let Some(popover) = popover.upgrade() {
                    popover.popdown();
                }
                sender.input(LibraryInput::OpenFacet(facet));
            }
        }
    });
    let facets = gtk::MenuButton::builder()
        .icon_name("view-more-symbolic")
        .tooltip_text("絞り込みと並び替え")
        .popover(&facet_popover)
        .visible(false)
        .build();
    (facets, facet_rows)
}

fn layout_toggle() -> gtk::Button {
    gtk::Button::builder()
        .icon_name("view-list-symbolic")
        .tooltip_text("グリッド表示とリスト表示を切り替える")
        .action_name("win.toggle-layout")
        .build()
}

fn reload_button(sender: &ComponentSender<LibraryWindow>) -> gtk::Button {
    let reload = gtk::Button::builder()
        .icon_name("view-refresh-symbolic")
        .tooltip_text("再読み込み")
        .build();
    reload.connect_clicked({
        let sender = sender.clone();
        move |_| sender.input(LibraryInput::ReloadFeed)
    });
    reload
}

fn sidebar_toggle() -> gtk::ToggleButton {
    gtk::ToggleButton::builder()
        .icon_name("sidebar-show-symbolic")
        .tooltip_text("サイドバーを表示")
        .action_name("win.show-sidebar")
        .build()
}

/// The bar that filters the entries of `page`, its entry, and the button that shows it.
fn search_widgets(
    page: u64,
    sender: &ComponentSender<LibraryWindow>,
) -> (gtk::SearchBar, gtk::SearchEntry, gtk::ToggleButton) {
    let search = gtk::SearchEntry::builder()
        .placeholder_text("タイトル、著者、タグで絞り込み")
        .hexpand(true)
        .build();
    search.connect_search_changed({
        let sender = sender.clone();
        move |search| {
            let query = search.text().to_string();
            sender.input(LibraryInput::SetFilter { page, query });
        }
    });
    let search_bar = gtk::SearchBar::builder()
        .child(
            &adw::Clamp::builder()
                .maximum_size(480)
                .child(&search)
                .build(),
        )
        .show_close_button(true)
        .build();
    search_bar.connect_entry(&search);
    search_bar.connect_search_mode_enabled_notify({
        let search = search.clone();
        move |bar| {
            if !bar.is_search_mode() {
                search.set_text("");
            }
        }
    });
    let search_toggle = gtk::ToggleButton::builder()
        .icon_name("system-search-symbolic")
        .tooltip_text("絞り込み")
        .build();
    search_toggle
        .bind_property("active", &search_bar, "search-mode-enabled")
        .bidirectional()
        .sync_create()
        .build();
    (search_bar, search, search_toggle)
}

/// A button, hidden until books are selected, that sends `input` for them.
fn selection_button(
    icon: &str,
    tooltip: &str,
    sender: &ComponentSender<LibraryWindow>,
    input: fn() -> LibraryInput,
) -> gtk::Button {
    let button = gtk::Button::builder()
        .icon_name(icon)
        .tooltip_text(tooltip)
        .visible(false)
        .build();
    button.connect_clicked({
        let sender = sender.clone();
        move |_| sender.input(input())
    });
    button
}

/// What a page shows under its header: the entries beside the pane, or the
/// pane alone for a book that is in no series.
fn page_content(
    page: &FeedPage,
    stack: &gtk::Stack,
    pane: &BookPane,
) -> (gtk::Widget, Option<adw::OverlaySplitView>) {
    let split = |content: &gtk::Widget, position| {
        adw::OverlaySplitView::builder()
            .sidebar(&pane.root)
            .content(content)
            .sidebar_position(position)
            .min_sidebar_width(300.0)
            .max_sidebar_width(400.0)
            .build()
    };
    match page.detail() {
        Some(detail) if detail.series.is_some() => {
            let series = detail.book.series.as_ref();
            let name = series.and_then(|series| series.name.as_deref());
            let heading = gtk::Label::builder()
                .label(format!("「{}」の本", name.unwrap_or("シリーズ")))
                .xalign(0.0)
                .margin_top(12)
                .margin_start(12)
                .margin_bottom(6)
                .css_classes(["title-4"])
                .build();
            stack.set_vexpand(true);
            let listing = gtk::Box::new(gtk::Orientation::Vertical, 0);
            listing.append(&heading);
            listing.append(stack);
            let split = split(listing.upcast_ref(), gtk::PackType::Start);
            (split.clone().upcast(), Some(split))
        }
        Some(_) => (pane.root.clone().upcast(), None),
        None => {
            let split = split(stack.upcast_ref(), gtk::PackType::End);
            (split.clone().upcast(), Some(split))
        }
    }
}

impl FeedView {
    pub(super) fn new(
        page: &FeedPage,
        covers: &Rc<RefCell<Covers>>,
        cached: &Rc<RefCell<HashSet<String>>>,
        sender: &ComponentSender<LibraryWindow>,
    ) -> Self {
        let cells = gio::ListStore::new::<glib::BoxedAnyObject>();
        let query = Rc::new(RefCell::new(EntryFilter::default()));
        let filter = entry_filter(&query);
        let matching = gtk::FilterListModel::new(Some(cells.clone()), Some(filter.clone()));
        let selection = gtk::MultiSelection::new(Some(matching.clone()));
        selection.connect_selection_changed({
            let (sender, page) = (sender.clone(), page.id);
            move |selection, _, _| report_selection(selection, page, &sender)
        });
        let grid = entry_grid(&selection, &matching, sender);
        let (stack, failure) = state_stack(&grid, sender);
        let sort = sort_drop_down(sender);
        let (facets, facet_rows) = facet_button(sender);
        let (search_bar, search, search_toggle) = search_widgets(page.id, sender);
        let favorite = selection_button(
            "starred-symbolic",
            "選択した本をお気に入りに追加",
            sender,
            || LibraryInput::AddFavorites(Books::Selected),
        );
        let collect = selection_button(
            "folder-documents-symbolic",
            "選択した本をコレクションに追加",
            sender,
            || LibraryInput::PickCollection(Books::Selected),
        );

        let cache_usage = cache_usage_label();
        let header = adw::HeaderBar::new();
        header.pack_start(&sidebar_toggle());
        header.pack_start(&cache_usage);
        header.pack_end(&crate::reader::preferences_button());
        header.pack_end(&crate::shortcuts::shortcuts_button());
        if page.detail().is_none() {
            header.pack_end(
                &gtk::ToggleButton::builder()
                    .icon_name("sidebar-show-right-symbolic")
                    .tooltip_text("詳細パネルを表示")
                    .action_name("win.show-details-pane")
                    .build(),
            );
        }
        header.pack_end(&facets);
        header.pack_end(&layout_toggle());
        header.pack_end(&sort);
        header.pack_end(&search_toggle);
        header.pack_end(&reload_button(sender));
        header.pack_end(&collect);
        header.pack_end(&favorite);
        let view = adw::ToolbarView::new();
        view.add_top_bar(&header);
        view.add_top_bar(&search_bar);
        let pane = BookPane::new(covers, sender);
        let (content, split) = page_content(page, &stack, &pane);
        view.set_content(Some(&content));
        search_bar.set_key_capture_widget(Some(&view));

        let filler = CellFiller {
            covers: Rc::clone(covers),
            cached: Rc::clone(cached),
        };
        let bound = Rc::default();
        Self {
            id: page.id,
            page: adw::NavigationPage::new(&view, page.title()),
            stack,
            failure,
            grid,
            selection: selection.clone(),
            favorite,
            collect,
            pane,
            split,
            sender: sender.clone(),
            cells,
            matching,
            filter,
            query,
            search_bar,
            search,
            state_page: LOADING,
            grid_cells: cell_factory(Layout::Grid, &filler, &bound, &selection, sender),
            list_cells: cell_factory(Layout::List, &filler, &bound, &selection, sender),
            sort,
            facets,
            facet_rows,
            cache_usage,
            shown: None,
            shown_filter: String::new(),
            cover_cells: HashMap::new(),
            book_cells: HashMap::new(),
            bound,
            filler,
        }
    }

    pub(super) fn show_cache_usage(&self, usage: &str) {
        self.cache_usage.set_label(usage);
    }

    pub(super) fn sync(&mut self, page: &FeedPage, layout: Layout, details_pane: bool) {
        let showing = (page.revision, layout);
        if self.shown != Some(showing) {
            self.show_cards(page, layout);
        }
        if self.shown_filter != page.filter() {
            self.apply_filter(page.filter(), page.id);
        }
        self.sync_pane(page, details_pane);
        let links = page.feed().map(|feed| &feed.links);
        let selected = !page.selected_books().is_empty();
        self.favorite
            .set_visible(links.is_some_and(|links| links.favorites.is_some()));
        self.favorite.set_sensitive(selected);
        self.collect
            .set_visible(links.is_some_and(|links| links.collections.is_some()));
        self.collect.set_sensitive(selected);
    }

    fn sync_pane(&mut self, page: &FeedPage, details_pane: bool) {
        let detailed = page.detail().is_some();
        if let Some(split) = &self.split {
            split.set_show_sidebar(detailed || details_pane);
        }
        let links = page.links();
        let favorite = links.is_some_and(|links| links.favorites.is_some());
        let collect = links.is_some_and(|links| links.collections.is_some());
        let content = match page.shown_book() {
            _ if !detailed && !details_pane => PaneContent::Empty,
            Some((book, base)) => PaneContent::One(Box::new(ShownBook {
                book: book.clone(),
                base: base.clone(),
                favorite,
                collect,
                detailed,
            })),
            None if page.selected().len() > 1 => match page.selected_books().len() {
                0 => PaneContent::Empty,
                count => PaneContent::Many(count),
            },
            None => PaneContent::Empty,
        };
        self.pane.show(content, favorite, collect);
    }

    fn show_cards(&mut self, page: &FeedPage, layout: Layout) {
        if self.shown.map(|(_, shown)| shown) != Some(layout) {
            let (factory, columns) = match layout {
                Layout::Grid => (&self.grid_cells, (2, 12)),
                Layout::List => (&self.list_cells, (1, 1)),
            };
            self.grid.set_factory(Some(factory));
            self.grid.set_min_columns(columns.0);
            self.grid.set_max_columns(columns.1);
        }
        if self.shown.map(|(revision, _)| revision) != Some(page.revision) {
            self.show(page);
        }
        self.shown = Some((page.revision, layout));
    }

    /// Shows the field to narrow the entries down with, and moves to it.
    pub(super) fn start_search(&self) {
        self.search_bar.set_search_mode(true);
        self.search.grab_focus();
    }

    /// Lets through only the cards that hold every word of `query`. The cards
    /// stay as they are: only which of them are shown is worked out again.
    fn apply_filter(&mut self, query: &str, page: u64) {
        let next = EntryFilter::new(query);
        let change = {
            let current = self.query.borrow();
            if next == *current {
                None
            } else if next.narrows(&current) {
                Some(gtk::FilterChange::MoreStrict)
            } else if current.narrows(&next) {
                Some(gtk::FilterChange::LessStrict)
            } else {
                Some(gtk::FilterChange::Different)
            }
        };
        self.shown_filter = query.to_owned();
        if let Some(change) = change {
            *self.query.borrow_mut() = next;
            self.filter.changed(change);
            if self.matching.n_items() > 0 {
                self.grid.scroll_to(0, gtk::ListScrollFlags::NONE, None);
            }
            // Entries filtered out leave the selection without a word.
            report_selection(&self.selection, page, &self.sender);
        }
        self.show_stack_page();
    }

    fn show_stack_page(&self) {
        let page = if self.state_page == ENTRIES && self.matching.n_items() == 0 {
            NO_MATCH
        } else {
            self.state_page
        };
        self.stack.set_visible_child_name(page);
    }

    fn show(&mut self, page: &FeedPage) {
        let position = SortOrder::ALL
            .iter()
            .position(|order| *order == page.sort());
        self.sort.set_selected(position.unwrap_or(0) as u32);
        let cards = cards(page);
        self.cover_cells.clear();
        self.book_cells.clear();
        for (position, card) in cards.iter().enumerate() {
            if let Some(cover) = &card.cover {
                let cells = self.cover_cells.entry(cover.clone()).or_default();
                cells.push(position as u32);
            }
            if let Some(book) = &card.book {
                self.book_cells.insert(book.clone(), position as u32);
            }
        }
        let visible = match page.state() {
            FeedState::Loading => LOADING,
            FeedState::Failed(reason) => {
                self.failure
                    .set_description(Some(&glib::markup_escape_text(reason)));
                FAILED
            }
            FeedState::Loaded(_) if cards.is_empty() => EMPTY,
            FeedState::Loaded(_) => ENTRIES,
        };
        self.state_page = visible;
        let cells: Vec<glib::BoxedAnyObject> = cards
            .into_iter()
            .map(|card| glib::BoxedAnyObject::new(Rc::new(card)))
            .collect();
        self.cells.splice(0, self.cells.n_items(), &cells);
        self.restore_selection(page);
        self.show_stack_page();
        self.show_facets(page);
    }

    /// Selects again the entries the page had selected, once its cards are new.
    fn restore_selection(&self, page: &FeedPage) {
        if page.selected().is_empty() {
            return;
        }
        let selected = gtk::Bitset::new_empty();
        for position in 0..self.matching.n_items() {
            let entry = card_at(&self.matching, position).map(|card| card.entry);
            if entry.is_some_and(|entry| page.selected().contains(&entry)) {
                selected.add(position);
            }
        }
        let all = gtk::Bitset::new_range(0, self.matching.n_items());
        self.selection.set_selection(&selected, &all);
    }

    fn show_facets(&self, page: &FeedPage) {
        self.facet_rows.remove_all();
        let facets = page.feed().map_or(&[][..], |feed| &feed.facets);
        self.facets.set_visible(!facets.is_empty());
        let mut group = None;
        for (index, facet) in facets.iter().enumerate() {
            if facet.group != group {
                group.clone_from(&facet.group);
                let heading = gtk::Label::builder()
                    .label(facet.group.as_deref().unwrap_or_default())
                    .xalign(0.0)
                    .margin_top(6)
                    .margin_start(6)
                    .css_classes(["caption-heading", "dim-label"])
                    .build();
                let row = gtk::ListBoxRow::builder()
                    .child(&heading)
                    .activatable(false)
                    .selectable(false)
                    .build();
                self.facet_rows.append(&row);
            }
            let title = facet.title.as_deref().unwrap_or(&facet.href);
            let label = match facet.count {
                Some(count) => format!("{title} ({count})"),
                None => title.to_owned(),
            };
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            let name = gtk::Label::builder()
                .label(label)
                .xalign(0.0)
                .hexpand(true)
                .build();
            line.append(&name);
            if facet.active {
                line.append(&gtk::Image::from_icon_name("object-select-symbolic"));
            }
            let row = gtk::ListBoxRow::builder()
                .child(&line)
                .name(index.to_string())
                .build();
            self.facet_rows.append(&row);
        }
    }

    /// Which of the covers `waiting` to fetch first: the one shown nearest
    /// to the top of what is on screen, the oldest request among equals.
    pub(super) fn nearest(&self, waiting: &[&str]) -> usize {
        let top = self
            .grid
            .vadjustment()
            .filter(|scroll| scroll.upper() > 0.0)
            .map_or(0.0, |scroll| {
                scroll.value() / scroll.upper() * f64::from(self.matching.n_items())
            });
        // Covers are waited for only while a cell shows them.
        let shown: Vec<(u32, Rc<Card>)> = self
            .bound
            .borrow()
            .iter()
            .filter_map(glib::WeakRef::upgrade)
            .filter_map(|item| {
                let card = item.item().and_downcast::<glib::BoxedAnyObject>()?;
                let card = Rc::clone(&card.borrow::<Rc<Card>>());
                Some((item.position(), card))
            })
            .collect();
        let distance = |url: &str| {
            let cells = shown
                .iter()
                .filter(|(_, card)| card.cover.as_deref() == Some(url));
            cells
                .map(|&(cell, _)| (f64::from(cell) - top).abs() as u64)
                .min()
                .unwrap_or(u64::MAX)
        };
        let nearest = waiting
            .iter()
            .enumerate()
            .min_by_key(|(_, url)| distance(url));
        nearest.map_or(0, |(position, _)| position)
    }

    /// Redraws the cells that show the cover at `url`, which has arrived.
    pub(super) fn cover_loaded(&self, url: &str) {
        for &position in self.cover_cells.get(url).into_iter().flatten() {
            self.redraw(position);
        }
        self.pane.cover_loaded(url);
    }

    /// Redraws the cells of `books`, whose files came into the cache or left it.
    pub(super) fn cache_changed<'a>(&self, books: impl IntoIterator<Item = &'a String>) {
        for book in books {
            if let Some(&position) = self.book_cells.get(book) {
                self.redraw(position);
            }
        }
    }

    /// Redraws the cells that show the card at `position` among all the cards.
    fn redraw(&self, position: u32) {
        let (Some((_, layout)), Some(card)) = (self.shown, self.cells.item(position)) else {
            return;
        };
        let items: Vec<gtk::ListItem> = self
            .bound
            .borrow()
            .iter()
            .filter_map(glib::WeakRef::upgrade)
            .filter(|item| item.item().as_ref() == Some(&card))
            .collect();
        for item in items {
            self.filler.fill(&item, layout);
        }
    }
}

/// Fills a cell in with the card of its item.
#[derive(Clone)]
struct CellFiller {
    covers: Rc<RefCell<Covers>>,
    cached: Rc<RefCell<HashSet<String>>>,
}

impl CellFiller {
    /// The cover the cell is still waiting for, if any.
    fn fill(&self, item: &gtk::ListItem, layout: Layout) -> Option<String> {
        let (Some(cell), Some(card)) = (
            item.child().and_then(|root| Cell::of(&root, layout)),
            item.item().and_downcast::<glib::BoxedAnyObject>(),
        ) else {
            return None;
        };
        cell.reserve_height();
        let card = card.borrow::<Rc<Card>>();
        let kept = card
            .book
            .as_ref()
            .is_some_and(|book| self.cached.borrow().contains(book));
        cell.show(&card, kept);
        let url = card.cover.as_ref()?;
        let texture = self.covers.borrow_mut().texture(url);
        match texture {
            Some(texture) => {
                cell.show_cover(&texture);
                None
            }
            None => Some(url.clone()),
        }
    }
}

fn card_at(model: &impl IsA<gio::ListModel>, position: u32) -> Option<Rc<Card>> {
    let card = model
        .item(position)
        .and_downcast::<glib::BoxedAnyObject>()?;
    Some(Rc::clone(&card.borrow::<Rc<Card>>()))
}

/// Tells the library which entries of the feed `page` are selected now.
fn report_selection(
    selection: &gtk::MultiSelection,
    page: u64,
    sender: &ComponentSender<LibraryWindow>,
) {
    let selected = selection.selection();
    let entries = (0..selected.size())
        .filter_map(|index| u32::try_from(index).ok())
        .filter_map(|index| card_at(selection, selected.nth(index)))
        .map(|card| card.entry)
        .collect();
    sender.input(LibraryInput::Select { page, entries });
}

fn cell_factory(
    layout: Layout,
    filler: &CellFiller,
    bound: &Rc<RefCell<Vec<glib::WeakRef<gtk::ListItem>>>>,
    selection: &gtk::MultiSelection,
    sender: &ComponentSender<LibraryWindow>,
) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup({
        let (sender, selection) = (sender.clone(), selection.downgrade());
        move |_, item| {
            let item = item
                .downcast_ref::<gtk::ListItem>()
                .expect("a grid view hands out list items");
            let cell = Cell::new(layout);
            let menu = gtk::GestureClick::builder()
                .button(gtk::gdk::BUTTON_SECONDARY)
                .build();
            menu.connect_pressed({
                let (item, root, sender, selection) = (
                    item.downgrade(),
                    cell.root.downgrade(),
                    sender.clone(),
                    selection.clone(),
                );
                move |gesture, _, x, y| {
                    let (Some(item), Some(root), Some(selection)) =
                        (item.upgrade(), root.upgrade(), selection.upgrade())
                    else {
                        return;
                    };
                    let card = item.item().and_downcast::<glib::BoxedAnyObject>();
                    let Some(card) = card else {
                        return;
                    };
                    let card = card.borrow::<Rc<Card>>();
                    if card.book.is_some() {
                        gesture.set_state(gtk::EventSequenceState::Claimed);
                        // The menu acts on the selection, which takes in the cell clicked.
                        if !item.is_selected() {
                            selection.select_item(item.position(), true);
                        }
                        let count = selection.selection().size();
                        show_book_menu(&root, (x, y), &card, count, &sender);
                    }
                }
            });
            cell.root.add_controller(menu);
            cell.root.connect_map(move |root| {
                if let Some(cell) = Cell::of(root.upcast_ref(), layout) {
                    cell.reserve_height();
                }
            });
            item.set_child(Some(&cell.root));
        }
    });
    factory.connect_bind({
        let (filler, bound, sender) = (filler.clone(), Rc::clone(bound), sender.clone());
        move |_, item| {
            let item = item
                .downcast_ref::<gtk::ListItem>()
                .expect("a grid view hands out list items");
            bound.borrow_mut().push(item.downgrade());
            if let Some(url) = filler.fill(item, layout) {
                sender.input(LibraryInput::NeedCover(url));
            }
        }
    });
    factory.connect_unbind({
        let (bound, sender) = (Rc::clone(bound), sender.clone());
        move |_, item| {
            let item = item.downcast_ref::<gtk::ListItem>();
            bound
                .borrow_mut()
                .retain(|bound| bound.upgrade().is_some_and(|bound| Some(&bound) != item));
            let card = item
                .and_then(gtk::ListItem::item)
                .and_downcast::<glib::BoxedAnyObject>();
            let cover = card.and_then(|card| card.borrow::<Rc<Card>>().cover.clone());
            if let Some(url) = cover {
                sender.input(LibraryInput::CoverUnneeded(url));
            }
        }
    });
    factory
}

type MenuInput = Box<dyn Fn() -> LibraryInput>;

/// Pops up what can be done with the book of `card`, at a point of its cell.
fn show_book_menu(
    cell: &gtk::Box,
    at: (f64, f64),
    card: &Card,
    selected: u64,
    sender: &ComponentSender<LibraryWindow>,
) {
    let items = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let popover = gtk::Popover::builder()
        .child(&items)
        .has_arrow(false)
        .halign(gtk::Align::Start)
        .pointing_to(&gtk::gdk::Rectangle::new(at.0 as i32, at.1 as i32, 1, 1))
        .build();
    let (favorite, collect) = if selected > 1 {
        (
            format!("選択した {selected} 件をお気に入りに追加"),
            format!("選択した {selected} 件をコレクションに追加…"),
        )
    } else {
        (
            "お気に入りに追加".to_owned(),
            "コレクションに追加…".to_owned(),
        )
    };
    let entry = card.entry;
    let offered: [(bool, String, MenuInput); 3] = [
        (
            true,
            "詳細を表示".to_owned(),
            Box::new(move || LibraryInput::ShowDetails(Some(entry))),
        ),
        (
            card.actions.favorite,
            favorite,
            Box::new(|| LibraryInput::AddFavorites(Books::Selected)),
        ),
        (
            card.actions.collect,
            collect,
            Box::new(|| LibraryInput::PickCollection(Books::Selected)),
        ),
    ];
    for (_, label, input) in offered.into_iter().filter(|(offered, ..)| *offered) {
        let item = gtk::Button::builder().css_classes(["flat"]).build();
        item.set_child(Some(
            &gtk::Label::builder().label(label).xalign(0.0).build(),
        ));
        item.connect_clicked({
            let (popover, sender) = (popover.downgrade(), sender.clone());
            move |_| {
                if let Some(popover) = popover.upgrade() {
                    popover.popdown();
                }
                sender.input(input());
            }
        });
        items.append(&item);
    }
    popover.set_parent(cell);
    // The popover lives for one showing; its cell may be reused for another book.
    popover.connect_closed(|popover| {
        let popover = popover.clone();
        glib::idle_add_local_once(move || popover.unparent());
    });
    popover.popup();
}

/// The widgets of one cell.
struct Cell {
    root: gtk::Box,
    cover: gtk::Picture,
    /// Stands in for the cover while there is none.
    placeholder: gtk::Image,
    /// Marks a book whose file is kept in the cache.
    kept: gtk::Box,
    title: gtk::Label,
    progress: gtk::ProgressBar,
    /// Only in the list layout.
    details: Option<gtk::Label>,
}

impl Cell {
    fn new(layout: Layout) -> Self {
        let ((width, height), icon_size) = match layout {
            Layout::Grid => (GRID_COVER, 64),
            Layout::List => (LIST_COVER, 32),
        };
        let (frame, cover, placeholder) = cover_frame(width, height, icon_size);
        let kept = kept_badge();
        let framed = gtk::Overlay::builder()
            .child(&frame)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .build();
        framed.add_overlay(&kept);
        let progress = gtk::ProgressBar::new();
        let title = gtk::Label::builder()
            .wrap(true)
            .wrap_mode(pango::WrapMode::WordChar)
            .lines(3)
            .ellipsize(pango::EllipsizeMode::End)
            .build();
        match layout {
            Layout::Grid => {
                title.set_justify(gtk::Justification::Center);
                title.set_max_width_chars(16);
                let root = gtk::Box::builder()
                    .orientation(gtk::Orientation::Vertical)
                    .spacing(6)
                    .margin_top(4)
                    .margin_bottom(4)
                    .margin_start(8)
                    .margin_end(8)
                    .build();
                root.append(&framed);
                root.append(&progress);
                root.append(&title);
                Self {
                    root,
                    cover,
                    placeholder,
                    kept,
                    title,
                    progress,
                    details: None,
                }
            }
            Layout::List => {
                title.set_xalign(0.0);
                title.add_css_class("heading");
                let details = gtk::Label::builder()
                    .xalign(0.0)
                    .wrap(true)
                    .wrap_mode(pango::WrapMode::WordChar)
                    .lines(3)
                    .ellipsize(pango::EllipsizeMode::End)
                    .css_classes(["dim-label"])
                    .build();
                let text = gtk::Box::builder()
                    .orientation(gtk::Orientation::Vertical)
                    .spacing(2)
                    .hexpand(true)
                    .valign(gtk::Align::Center)
                    .build();
                text.append(&title);
                text.append(&details);
                text.append(&progress);
                let root = gtk::Box::builder()
                    .orientation(gtk::Orientation::Horizontal)
                    .spacing(12)
                    .margin_top(1)
                    .margin_bottom(1)
                    .margin_start(12)
                    .margin_end(12)
                    .build();
                root.append(&framed);
                root.append(&text);
                Self {
                    root,
                    cover,
                    placeholder,
                    kept,
                    title,
                    progress,
                    details: Some(details),
                }
            }
        }
    }

    /// Finds the widgets of a cell made by [`Self::new`] from its root.
    fn of(root: &gtk::Widget, layout: Layout) -> Option<Self> {
        let root = root.clone().downcast::<gtk::Box>().ok()?;
        let framed = root.first_child()?;
        let frame = framed.first_child()?;
        let kept = frame.next_sibling()?.downcast().ok()?;
        let cover = frame.first_child()?;
        let placeholder = cover.next_sibling()?.downcast().ok()?;
        let cover = cover.downcast().ok()?;
        let frame = framed;
        match layout {
            Layout::Grid => {
                let progress = frame.next_sibling()?;
                let title = progress.next_sibling()?.downcast().ok()?;
                Some(Self {
                    root,
                    cover,
                    placeholder,
                    kept,
                    title,
                    progress: progress.downcast().ok()?,
                    details: None,
                })
            }
            Layout::List => {
                let title = frame.next_sibling()?.first_child()?;
                let details = title.next_sibling()?;
                let progress = details.next_sibling()?.downcast().ok()?;
                Some(Self {
                    root,
                    cover,
                    placeholder,
                    kept,
                    title: title.downcast().ok()?,
                    progress,
                    details: Some(details.downcast().ok()?),
                })
            }
        }
    }

    /// Makes the cell as tall as the tallest card would make it. The grid
    /// estimates the rows it has not laid out from those it has, so cells of
    /// one height keep its scrollbar steady.
    fn reserve_height(&self) {
        // Measured once styled, which it is only in a window.
        if self.root.height_request() >= 0 || !self.root.is_mapped() {
            return;
        }
        let title = self.title.label();
        let progress = self.progress.is_visible();
        let details = self
            .details
            .as_ref()
            .map(|details| (details.label(), details.is_visible()));
        self.title.set_label("M\nM\nM");
        self.progress.set_visible(true);
        if let Some(details) = &self.details {
            details.set_label("M\nM\nM");
            details.set_visible(true);
        }
        let (_, natural, _, _) = self.root.measure(gtk::Orientation::Vertical, -1);
        let margins = self.root.margin_top() + self.root.margin_bottom();
        self.root.set_height_request(natural - margins);
        self.title.set_label(&title);
        self.progress.set_visible(progress);
        if let (Some(label), Some((text, visible))) = (&self.details, details) {
            label.set_label(&text);
            label.set_visible(visible);
        }
    }

    fn show(&self, card: &Card, kept: bool) {
        self.kept.set_visible(kept);
        self.title.set_label(&card.title);
        self.title.set_tooltip_text(Some(&card.title));
        self.cover.set_paintable(gtk::gdk::Paintable::NONE);
        self.cover.set_visible(false);
        self.placeholder.set_icon_name(Some(card.icon));
        self.placeholder.set_visible(true);
        self.progress.set_visible(card.progress.is_some());
        if let Some((read, count)) = card.progress {
            self.progress
                .set_fraction(read as f64 / count.max(1) as f64);
            self.progress
                .set_tooltip_text(Some(&format!("{read} / {count} ページ")));
        }
        if let Some(details) = &self.details {
            let progress = card
                .progress
                .map(|(read, count)| format!("{read} / {count} ページ"));
            let lines: Vec<&str> = card
                .details
                .iter()
                .map(String::as_str)
                .chain(progress.as_deref())
                .collect();
            details.set_label(&lines.join("\n"));
            details.set_visible(!lines.is_empty());
        }
    }

    fn show_cover(&self, texture: &gtk::gdk::Texture) {
        self.cover.set_paintable(Some(texture));
        self.cover.set_visible(true);
        self.placeholder.set_visible(false);
    }
}

/// The frame that keeps a cell's shape, with the cover and what stands in for it.
fn cover_frame(width: i32, height: i32, icon_size: i32) -> (gtk::Box, gtk::Picture, gtk::Image) {
    let cover = gtk::Picture::builder()
        .content_fit(gtk::ContentFit::Contain)
        .can_shrink(true)
        .hexpand(true)
        .vexpand(true)
        .visible(false)
        .build();
    let placeholder = gtk::Image::builder()
        .pixel_size(icon_size)
        .hexpand(true)
        .vexpand(true)
        .css_classes(["dim-label"])
        .build();
    // Keeps the cell's shape whatever it shows, and the picture from
    // stretching to the width of its column.
    let frame = gtk::Box::builder()
        .width_request(width)
        .height_request(height)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .hexpand(false)
        .vexpand(false)
        .build();
    frame.append(&cover);
    frame.append(&placeholder);
    (frame, cover, placeholder)
}

/// The mark on the cover of a book that is kept on disk.
fn kept_badge() -> gtk::Box {
    let kept = gtk::Box::builder()
        .tooltip_text("ダウンロード済み")
        .halign(gtk::Align::End)
        .valign(gtk::Align::Start)
        .margin_top(4)
        .margin_end(4)
        .css_classes(["osd", "circular"])
        .visible(false)
        .build();
    kept.append(
        &gtk::Image::builder()
            .icon_name("object-select-symbolic")
            .pixel_size(14)
            .css_classes(["accent"])
            .margin_top(4)
            .margin_bottom(4)
            .margin_start(4)
            .margin_end(4)
            .build(),
    );
    kept
}

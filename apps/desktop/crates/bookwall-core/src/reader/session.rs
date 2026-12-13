use std::collections::{BTreeSet, HashMap};

use super::action::{ReaderAction, half_target_slot, target_page};
use super::layout::{self, Align, Placement, Rect, Size};
use super::settings::{BookSettings, FitMode, ReadingDirection};
use super::spreads::{
    HalfPart, HalfSlot, Slot, build_half_slots, build_spreads, slot_index_for_page,
};

const MAX_ZOOM: f32 = 8.0;
const ZOOM_EPSILON: f32 = 0.01;
/// Share of the viewport width a page turn pans a height-fitted page that is
/// wider than the viewport, leaving some overlap to keep one's place.
const PAN_STEP: f32 = 0.9;

/// What is on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown {
    Pages(Slot),
    Half(HalfSlot),
}

/// What performing an action did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The view changed: another page, half or part of the page is shown.
    Moved,
    Unchanged,
    /// A forward action at the end of the book.
    PastEnd,
    ToggleMenu,
}

/// The position in an open book, the settings it is read with and the view
/// state that follows from them.
#[derive(Debug, Clone)]
pub struct ReaderSession {
    page_count: usize,
    current_page: usize,
    settings: BookSettings,
    /// Shifts spread pairing by one page. Not saved with the book.
    offset: bool,
    viewport: Size,
    /// Pixel sizes of the pages loaded so far.
    page_sizes: HashMap<usize, Size>,
    /// In the half-page fit, whether the second half of the page is shown.
    second_half: bool,
    /// Horizontal position of a height-fitted page: -1 shows its left edge, 1 its right.
    pan: f32,
    zoom: f32,
    zoom_offset: (f32, f32),
}

impl ReaderSession {
    /// Starts reading a book of `page_count` pages at `start_page`, counted
    /// from 0 and clamped to the book.
    #[must_use]
    pub fn new(page_count: usize, start_page: usize, settings: BookSettings) -> Self {
        let mut session = Self {
            page_count,
            current_page: start_page.min(page_count.saturating_sub(1)),
            settings,
            offset: false,
            viewport: Size::default(),
            page_sizes: HashMap::new(),
            second_half: false,
            pan: 0.0,
            zoom: 1.0,
            zoom_offset: (0.0, 0.0),
        };
        session.reset_view(true);
        session
    }

    #[must_use]
    pub fn page_count(&self) -> usize {
        self.page_count
    }

    #[must_use]
    pub fn current_page(&self) -> usize {
        self.current_page
    }

    #[must_use]
    pub fn settings(&self) -> BookSettings {
        self.settings
    }

    pub fn set_settings(&mut self, settings: BookSettings) {
        self.settings = settings;
        self.second_half = false;
        self.reset_view(true);
    }

    #[must_use]
    pub fn offset(&self) -> bool {
        self.offset
    }

    /// Shifts spread pairing by one page, to realign mismatched spreads.
    pub fn toggle_offset(&mut self) {
        self.offset = !self.offset;
    }

    #[must_use]
    pub fn viewport(&self) -> Size {
        self.viewport
    }

    pub fn set_viewport(&mut self, viewport: Size) {
        self.viewport = viewport;
        self.clamp_zoom_offset();
    }

    /// Records the pixel size of a page once it is loaded. Its orientation
    /// decides whether it is paired in a spread or split in the half-page fit.
    pub fn set_page_size(&mut self, page: usize, size: Size) {
        self.page_sizes.insert(page, size);
        if page == self.current_page && !size.is_landscape() {
            self.second_half = false;
        }
    }

    /// Whether pages are paired, given the settings and the viewport's orientation.
    #[must_use]
    pub fn spread_enabled(&self) -> bool {
        self.settings
            .spread_mode
            .is_enabled(self.viewport.is_landscape())
    }

    /// The fit in effect: spreads always show whole pages.
    #[must_use]
    pub fn fit_mode(&self) -> FitMode {
        if self.spread_enabled() {
            FitMode::Width
        } else {
            self.settings.fit_mode
        }
    }

    #[must_use]
    pub fn shown(&self) -> Shown {
        if self.fit_mode() == FitMode::Half {
            let slots = self.half_slots();
            let slot = slots.get(self.current_half_slot(&slots)).copied();
            Shown::Half(slot.unwrap_or(HalfSlot {
                page: self.current_page,
                part: HalfPart::Whole,
            }))
        } else {
            let slots = self.slots();
            let slot = slots
                .get(slot_index_for_page(&slots, self.current_page))
                .copied();
            Shown::Pages(slot.unwrap_or(Slot::Single(self.current_page)))
        }
    }

    /// The pages on screen, in reading order.
    #[must_use]
    pub fn visible_pages(&self) -> Vec<usize> {
        match self.shown() {
            Shown::Pages(slot) => slot.pages().collect(),
            Shown::Half(slot) => vec![slot.page],
        }
    }

    /// Moves to `page`, clamped to the book. Returns whether the page changed.
    pub fn go_to(&mut self, page: usize) -> bool {
        let target = page.min(self.page_count.saturating_sub(1));
        if target == self.current_page {
            return false;
        }
        let forward = target > self.current_page;
        self.current_page = target;
        self.second_half = false;
        self.reset_view(forward);
        true
    }

    /// Performs an action against the current view.
    pub fn perform(&mut self, action: ReaderAction) -> Outcome {
        match action {
            ReaderAction::None => return Outcome::Unchanged,
            ReaderAction::ToggleMenu => return Outcome::ToggleMenu,
            _ => {}
        }
        let stuck = if action.is_forward() {
            Outcome::PastEnd
        } else {
            Outcome::Unchanged
        };

        if self.fit_mode() == FitMode::Half {
            let slots = self.half_slots();
            let current = self.current_half_slot(&slots);
            let Some(target) = half_target_slot(action, current, &slots) else {
                return Outcome::Unchanged;
            };
            if target == current {
                return stuck;
            }
            let slot = slots[target];
            self.current_page = slot.page;
            self.second_half = slot.part == HalfPart::Second;
            self.reset_view(target > current);
            return Outcome::Moved;
        }

        let turn = match action {
            ReaderAction::Next => Some(true),
            ReaderAction::Previous => Some(false),
            _ => None,
        };
        if let Some(forward) = turn
            && self.pan_within_page(forward)
        {
            return Outcome::Moved;
        }
        let Some(target) = target_page(action, &self.slots(), self.current_page) else {
            return Outcome::Unchanged;
        };
        if self.go_to(target) {
            Outcome::Moved
        } else {
            stuck
        }
    }

    #[must_use]
    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    #[must_use]
    pub fn is_zoomed(&self) -> bool {
        self.zoom > 1.0 + ZOOM_EPSILON
    }

    /// Horizontal position of a height-fitted page: -1 shows its left edge, 1 its right.
    #[must_use]
    pub fn pan(&self) -> f32 {
        self.pan
    }

    /// Multiplies the zoom by `factor`, keeping the point at `anchor` (in
    /// viewport coordinates) where it is.
    pub fn zoom_at(&mut self, factor: f32, anchor: (f32, f32)) {
        let zoom = (self.zoom * factor).clamp(1.0, MAX_ZOOM);
        if zoom <= 1.0 + ZOOM_EPSILON {
            self.reset_zoom();
            return;
        }
        let ratio = zoom / self.zoom;
        let from_center = (
            anchor.0 - self.viewport.width / 2.0,
            anchor.1 - self.viewport.height / 2.0,
        );
        self.zoom_offset = (
            from_center.0 - (from_center.0 - self.zoom_offset.0) * ratio,
            from_center.1 - (from_center.1 - self.zoom_offset.1) * ratio,
        );
        self.zoom = zoom;
        self.clamp_zoom_offset();
    }

    pub fn reset_zoom(&mut self) {
        self.zoom = 1.0;
        self.zoom_offset = (0.0, 0.0);
    }

    /// Drags the view by a distance in viewport units: a zoomed view moves
    /// freely, a height-fitted page wider than the viewport moves sideways.
    /// Returns whether the view moved.
    pub fn drag(&mut self, dx: f32, dy: f32) -> bool {
        if self.is_zoomed() {
            let before = self.zoom_offset;
            self.zoom_offset = (before.0 + dx, before.1 + dy);
            self.clamp_zoom_offset();
            return self.zoom_offset != before;
        }
        let overflow = self.height_overflow();
        if overflow <= 0.0 {
            return false;
        }
        let before = self.pan;
        self.pan = (before - 2.0 * dx / overflow).clamp(-1.0, 1.0);
        self.pan != before
    }

    /// Where the pages on screen go in the viewport. Pages whose size is not
    /// known yet are left out.
    #[must_use]
    pub fn layout(&self) -> Vec<Placement> {
        let viewport = self.viewport;
        let whole_area = Rect::new(0.0, 0.0, viewport.width, viewport.height);
        let whole = |page: usize, bounds: Option<Rect>| {
            bounds.map(|bounds| Placement {
                page,
                source_left: 0.0,
                source_right: 1.0,
                bounds,
            })
        };
        let contained = |page: usize, area: Rect, align: Align| {
            let size = self.page_sizes.get(&page).copied()?;
            whole(page, layout::contain(size, area, align))
        };

        let placements: Vec<Option<Placement>> = match self.shown() {
            Shown::Half(HalfSlot { page, part }) => vec![match part {
                HalfPart::Whole => contained(page, whole_area, Align::Center),
                HalfPart::First | HalfPart::Second => self.page_sizes.get(&page).and_then(|size| {
                    // The half read first is on the side reading starts from.
                    let right = (part == HalfPart::First)
                        == (self.settings.direction == ReadingDirection::Rtl);
                    let half = Size::new(size.width / 2.0, size.height);
                    let (source_left, source_right) = if right { (0.5, 1.0) } else { (0.0, 0.5) };
                    layout::contain(half, whole_area, Align::Center).map(|bounds| Placement {
                        page,
                        source_left,
                        source_right,
                        bounds,
                    })
                }),
            }],
            Shown::Pages(Slot::Single(page)) => vec![if self.fit_mode() == FitMode::Height {
                let size = self.page_sizes.get(&page).copied();
                size.and_then(|size| whole(page, layout::fill_height(size, viewport, self.pan)))
            } else {
                contained(page, whole_area, Align::Center)
            }],
            Shown::Pages(Slot::Pair(first, second)) => {
                let (left, right) = match self.settings.direction {
                    ReadingDirection::Ltr => (first, second),
                    ReadingDirection::Rtl => (second, first),
                };
                let half_width = viewport.width / 2.0;
                let left_area = Rect::new(0.0, 0.0, half_width, viewport.height);
                let right_area = Rect::new(half_width, 0.0, half_width, viewport.height);
                // The pages hug the center so they join like an open book.
                vec![
                    contained(left, left_area, Align::End),
                    contained(right, right_area, Align::Start),
                ]
            }
        };
        placements
            .into_iter()
            .flatten()
            .map(|placement| Placement {
                bounds: layout::zoomed(placement.bounds, viewport, self.zoom, self.zoom_offset),
                ..placement
            })
            .collect()
    }

    fn slots(&self) -> Vec<Slot> {
        let spread = self.spread_enabled();
        let wide: BTreeSet<usize> = if spread && self.settings.wide_single {
            self.pages_where(|size| size.is_landscape())
        } else {
            BTreeSet::new()
        };
        build_spreads(self.page_count, spread, self.offset, &wide)
    }

    fn half_slots(&self) -> Vec<HalfSlot> {
        build_half_slots(
            self.page_count,
            &self.pages_where(|size| !size.is_landscape()),
        )
    }

    fn pages_where(&self, predicate: impl Fn(Size) -> bool) -> BTreeSet<usize> {
        self.page_sizes
            .iter()
            .filter(|(_, size)| predicate(**size))
            .map(|(page, _)| *page)
            .collect()
    }

    fn current_half_slot(&self, slots: &[HalfSlot]) -> usize {
        let first = slots
            .iter()
            .position(|slot| slot.page == self.current_page)
            .unwrap_or(0);
        let has_second = slots
            .get(first + 1)
            .is_some_and(|slot| slot.page == self.current_page);
        if self.second_half && has_second {
            first + 1
        } else {
            first
        }
    }

    /// The pan that shows the side of a page reading starts from.
    fn start_pan(&self) -> f32 {
        match self.settings.direction {
            ReadingDirection::Ltr => -1.0,
            ReadingDirection::Rtl => 1.0,
        }
    }

    /// Resets zoom and pan for a newly shown page. Arriving backward shows
    /// the end of the page, where reading it would have stopped.
    fn reset_view(&mut self, forward: bool) {
        self.reset_zoom();
        self.pan = if forward {
            self.start_pan()
        } else {
            -self.start_pan()
        };
    }

    fn height_overflow(&self) -> f32 {
        if self.fit_mode() != FitMode::Height {
            return 0.0;
        }
        self.page_sizes.get(&self.current_page).map_or(0.0, |size| {
            layout::height_fit_overflow(*size, self.viewport)
        })
    }

    /// Pans a height-fitted page that is wider than the viewport one step in
    /// the reading direction (or against it). Returns false at its edge,
    /// where the page should turn instead.
    fn pan_within_page(&mut self, forward: bool) -> bool {
        let overflow = self.height_overflow();
        if overflow <= 0.0 || self.is_zoomed() {
            return false;
        }
        let edge = if forward {
            -self.start_pan()
        } else {
            self.start_pan()
        };
        if (self.pan - edge).abs() < ZOOM_EPSILON {
            return false;
        }
        let step = 2.0 * PAN_STEP * self.viewport.width / overflow;
        self.pan = if edge > self.pan {
            (self.pan + step).min(edge)
        } else {
            (self.pan - step).max(edge)
        };
        true
    }

    /// Keeps the zoomed view from being dragged past the viewport's edges.
    fn clamp_zoom_offset(&mut self) {
        let max_x = (self.viewport.width * (self.zoom - 1.0) / 2.0).max(0.0);
        let max_y = (self.viewport.height * (self.zoom - 1.0) / 2.0).max(0.0);
        self.zoom_offset = (
            self.zoom_offset.0.clamp(-max_x, max_x),
            self.zoom_offset.1.clamp(-max_y, max_y),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader::SpreadMode;

    const PORTRAIT: Size = Size {
        width: 100.0,
        height: 200.0,
    };
    const LANDSCAPE: Size = Size {
        width: 400.0,
        height: 200.0,
    };

    fn session(page_count: usize, settings: BookSettings) -> ReaderSession {
        let mut session = ReaderSession::new(page_count, 0, settings);
        session.set_viewport(Size::new(400.0, 200.0));
        session
    }

    fn spread(direction: ReadingDirection) -> BookSettings {
        BookSettings {
            direction,
            spread_mode: SpreadMode::On,
            ..BookSettings::default()
        }
    }

    fn fit(fit_mode: FitMode) -> BookSettings {
        BookSettings {
            fit_mode,
            ..BookSettings::default()
        }
    }

    #[test]
    fn start_page_is_clamped_to_the_book() {
        let start =
            |count, page| ReaderSession::new(count, page, BookSettings::default()).current_page();
        assert_eq!(start(10, 3), 3);
        assert_eq!(start(10, 99), 9);
        assert_eq!(start(0, 5), 0);
    }

    #[test]
    fn single_pages_step_one_at_a_time_and_report_the_end() {
        let mut session = session(3, BookSettings::default());
        assert_eq!(session.perform(ReaderAction::Previous), Outcome::Unchanged);
        assert_eq!(session.perform(ReaderAction::Next), Outcome::Moved);
        assert_eq!(session.perform(ReaderAction::Next), Outcome::Moved);
        assert_eq!(session.perform(ReaderAction::Next), Outcome::PastEnd);
        assert_eq!(session.current_page(), 2);
        assert_eq!(session.perform(ReaderAction::First), Outcome::Moved);
        assert_eq!(session.current_page(), 0);
        assert_eq!(session.perform(ReaderAction::Last), Outcome::Moved);
        assert_eq!(session.current_page(), 2);
        assert_eq!(session.perform(ReaderAction::Last), Outcome::Unchanged);
        assert_eq!(
            session.perform(ReaderAction::ToggleMenu),
            Outcome::ToggleMenu
        );
    }

    #[test]
    fn spreads_step_two_pages_and_single_steps_realign() {
        let mut session = session(6, spread(ReadingDirection::Rtl));
        assert_eq!(session.shown(), Shown::Pages(Slot::Pair(0, 1)));
        session.perform(ReaderAction::Next);
        assert_eq!(session.shown(), Shown::Pages(Slot::Pair(2, 3)));
        session.perform(ReaderAction::NextSingle);
        assert_eq!(session.current_page(), 3);
        assert_eq!(session.visible_pages(), [2, 3]);
        session.toggle_offset();
        assert_eq!(session.shown(), Shown::Pages(Slot::Pair(3, 4)));
    }

    #[test]
    fn auto_spread_follows_the_viewport_orientation() {
        let mut session = session(
            4,
            BookSettings {
                spread_mode: SpreadMode::Auto,
                ..BookSettings::default()
            },
        );
        assert_eq!(session.shown(), Shown::Pages(Slot::Pair(0, 1)));
        session.set_viewport(Size::new(200.0, 400.0));
        assert_eq!(session.shown(), Shown::Pages(Slot::Single(0)));
    }

    #[test]
    fn wide_pages_are_shown_alone_when_asked() {
        let mut session = session(
            4,
            BookSettings {
                wide_single: true,
                ..spread(ReadingDirection::Rtl)
            },
        );
        session.set_page_size(0, PORTRAIT);
        session.set_page_size(1, LANDSCAPE);
        assert_eq!(session.shown(), Shown::Pages(Slot::Single(0)));
        session.perform(ReaderAction::Next);
        assert_eq!(session.shown(), Shown::Pages(Slot::Single(1)));
        session.perform(ReaderAction::Next);
        assert_eq!(session.shown(), Shown::Pages(Slot::Pair(2, 3)));
    }

    #[test]
    fn spread_pages_hug_the_center_in_reading_order() {
        let x_of = |direction| {
            let mut session = session(2, spread(direction));
            session.set_page_size(0, PORTRAIT);
            session.set_page_size(1, PORTRAIT);
            let layout = session.layout();
            let x = |page| layout.iter().find(|p| p.page == page).map(|p| p.bounds.x);
            (x(0), x(1))
        };
        // Each page is 100x200 in a 200x200 half: page widths meet at x = 200.
        assert_eq!(x_of(ReadingDirection::Ltr), (Some(100.0), Some(200.0)));
        assert_eq!(x_of(ReadingDirection::Rtl), (Some(200.0), Some(100.0)));
    }

    #[test]
    fn pages_without_a_known_size_are_not_placed() {
        let mut session = session(2, spread(ReadingDirection::Ltr));
        assert!(session.layout().is_empty());
        session.set_page_size(1, PORTRAIT);
        let pages: Vec<usize> = session.layout().iter().map(|p| p.page).collect();
        assert_eq!(pages, [1]);
    }

    #[test]
    fn half_fit_splits_landscape_pages_starting_on_the_reading_side() {
        let mut session = session(3, fit(FitMode::Half));
        session.set_viewport(Size::new(200.0, 200.0));
        session.set_page_size(0, LANDSCAPE);
        session.set_page_size(1, PORTRAIT);

        let strip = |session: &ReaderSession| {
            let placement = session.layout()[0];
            (
                placement.page,
                placement.source_left,
                placement.source_right,
            )
        };
        // Right-to-left reading starts with the right half.
        assert_eq!(strip(&session), (0, 0.5, 1.0));
        assert_eq!(
            session.layout()[0].bounds,
            Rect::new(0.0, 0.0, 200.0, 200.0)
        );
        assert_eq!(session.perform(ReaderAction::Next), Outcome::Moved);
        assert_eq!(strip(&session), (0, 0.0, 0.5));
        assert_eq!(session.current_page(), 0);
        assert_eq!(session.perform(ReaderAction::Next), Outcome::Moved);
        assert_eq!(strip(&session), (1, 0.0, 1.0));
        assert_eq!(session.perform(ReaderAction::Previous), Outcome::Moved);
        assert_eq!(strip(&session), (0, 0.0, 0.5));
    }

    #[test]
    fn a_page_found_to_be_portrait_is_no_longer_split() {
        let mut session = session(2, fit(FitMode::Half));
        session.perform(ReaderAction::Next);
        assert_eq!(
            session.shown(),
            Shown::Half(HalfSlot {
                page: 0,
                part: HalfPart::Second
            })
        );
        session.set_page_size(0, PORTRAIT);
        assert_eq!(
            session.shown(),
            Shown::Half(HalfSlot {
                page: 0,
                part: HalfPart::Whole
            })
        );
    }

    #[test]
    fn height_fit_pans_across_a_wide_page_before_turning_it() {
        let mut session = session(2, fit(FitMode::Height));
        session.set_viewport(Size::new(100.0, 200.0));
        // 400x200 at full height is 300 wider than the viewport.
        session.set_page_size(0, LANDSCAPE);
        assert_eq!(
            session.pan(),
            1.0,
            "right-to-left reading starts at the right edge"
        );
        assert_eq!(session.layout()[0].bounds.x, -300.0);

        let mut steps = 0;
        while session.current_page() == 0 {
            assert_eq!(session.perform(ReaderAction::Next), Outcome::Moved);
            steps += 1;
            assert!(steps < 10, "the page should turn after a few pans");
        }
        assert_eq!(steps, 5, "four pans of 90 px across 300 px, then the turn");

        // Going back lands on the end of the previous page.
        assert_eq!(session.perform(ReaderAction::Previous), Outcome::Moved);
        assert_eq!((session.current_page(), session.pan()), (0, -1.0));
    }

    #[test]
    fn dragging_pans_a_height_fitted_page_within_its_edges() {
        let mut session = session(1, fit(FitMode::Height));
        session.set_viewport(Size::new(100.0, 200.0));
        session.set_page_size(0, LANDSCAPE);
        assert!(session.drag(150.0, 0.0));
        assert_eq!(session.pan(), 0.0);
        assert!(session.drag(1000.0, 0.0));
        assert_eq!(session.pan(), -1.0);
        assert!(!session.drag(10.0, 0.0), "already at the left edge");
    }

    #[test]
    fn zoom_keeps_the_anchor_in_place_and_resets_on_page_turn() {
        let mut session = session(2, BookSettings::default());
        session.set_page_size(0, LANDSCAPE);
        // The page fills the 400x200 viewport; zoom in on its top-left corner.
        session.zoom_at(2.0, (0.0, 0.0));
        assert!(session.is_zoomed());
        assert_eq!(
            session.layout()[0].bounds,
            Rect::new(0.0, 0.0, 800.0, 400.0)
        );

        assert!(session.drag(-100.0, -50.0));
        assert_eq!(session.layout()[0].bounds.x, -100.0);
        session.drag(-10_000.0, -10_000.0);
        assert_eq!(
            session.layout()[0].bounds,
            Rect::new(-400.0, -200.0, 800.0, 400.0)
        );

        session.perform(ReaderAction::Next);
        assert!(!session.is_zoomed());
    }

    #[test]
    fn zoom_is_limited_and_snaps_back_to_fit() {
        let mut session = session(1, BookSettings::default());
        session.zoom_at(100.0, (200.0, 100.0));
        assert_eq!(session.zoom(), MAX_ZOOM);
        session.zoom_at(0.001, (200.0, 100.0));
        assert_eq!(session.zoom(), 1.0);
        assert!(!session.drag(10.0, 10.0), "nothing to pan at fit size");
    }
}

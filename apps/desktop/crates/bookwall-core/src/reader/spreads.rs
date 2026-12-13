use std::collections::BTreeSet;

/// The pages shown together: one page, or two as a spread in reading order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Single(usize),
    Pair(usize, usize),
}

impl Slot {
    /// The page read first.
    #[must_use]
    pub fn first(self) -> usize {
        match self {
            Self::Single(page) | Self::Pair(page, _) => page,
        }
    }

    #[must_use]
    pub fn contains(self, page: usize) -> bool {
        match self {
            Self::Single(only) => only == page,
            Self::Pair(first, second) => first == page || second == page,
        }
    }

    /// The pages in reading order.
    pub fn pages(self) -> impl Iterator<Item = usize> {
        let (first, second) = match self {
            Self::Single(page) => (page, None),
            Self::Pair(first, second) => (first, Some(second)),
        };
        std::iter::once(first).chain(second)
    }
}

/// Groups pages into slots. Without spreads every page is its own slot; with
/// them, pages are paired. `offset` makes the first page a lone slot, shifting
/// the pairing by one to realign mismatched spreads. `wide_pages` (landscape
/// images, usually a spread scanned as one page) are never paired.
#[must_use]
pub fn build_spreads(
    page_count: usize,
    spread_enabled: bool,
    offset: bool,
    wide_pages: &BTreeSet<usize>,
) -> Vec<Slot> {
    if !spread_enabled {
        return (0..page_count).map(Slot::Single).collect();
    }
    let mut slots = Vec::with_capacity(page_count / 2 + 1);
    let mut page = 0;
    if offset && page_count > 0 {
        slots.push(Slot::Single(0));
        page = 1;
    }
    while page < page_count {
        let next = page + 1;
        if next < page_count && !wide_pages.contains(&page) && !wide_pages.contains(&next) {
            slots.push(Slot::Pair(page, next));
            page += 2;
        } else {
            slots.push(Slot::Single(page));
            page += 1;
        }
    }
    slots
}

/// Index of the slot that contains `page`, or 0 when none does.
#[must_use]
pub fn slot_index_for_page(slots: &[Slot], page: usize) -> usize {
    slots
        .iter()
        .position(|slot| slot.contains(page))
        .unwrap_or(0)
}

/// Which part of a page a half-page slot shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HalfPart {
    Whole,
    /// The half read first.
    First,
    Second,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HalfSlot {
    pub page: usize,
    pub part: HalfPart,
}

/// Slots for the half-page fit: a page takes two consecutive slots, the half
/// read first and then the other one. `whole_pages` (those known to be
/// portrait) take a single slot instead.
#[must_use]
pub fn build_half_slots(page_count: usize, whole_pages: &BTreeSet<usize>) -> Vec<HalfSlot> {
    (0..page_count)
        .flat_map(|page| {
            let parts: &[HalfPart] = if whole_pages.contains(&page) {
                &[HalfPart::Whole]
            } else {
                &[HalfPart::First, HalfPart::Second]
            };
            parts.iter().map(move |&part| HalfSlot { page, part })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::Slot::{Pair, Single};
    use super::*;

    fn none() -> BTreeSet<usize> {
        BTreeSet::new()
    }

    #[test]
    fn single_mode_yields_one_page_per_slot() {
        assert_eq!(
            build_spreads(3, false, false, &none()),
            [Single(0), Single(1), Single(2)]
        );
    }

    #[test]
    fn spread_mode_pairs_pages() {
        assert_eq!(
            build_spreads(6, true, false, &none()),
            [Pair(0, 1), Pair(2, 3), Pair(4, 5)]
        );
    }

    #[test]
    fn spread_mode_leaves_a_trailing_lone_page_for_odd_counts() {
        assert_eq!(
            build_spreads(5, true, false, &none()),
            [Pair(0, 1), Pair(2, 3), Single(4)]
        );
    }

    #[test]
    fn offset_shifts_pairing_by_one_page() {
        assert_eq!(
            build_spreads(5, true, true, &none()),
            [Single(0), Pair(1, 2), Pair(3, 4)]
        );
    }

    #[test]
    fn slot_index_for_page_finds_the_containing_slot() {
        let slots = build_spreads(6, true, false, &none());
        assert_eq!(slot_index_for_page(&slots, 0), 0);
        assert_eq!(slot_index_for_page(&slots, 1), 0);
        assert_eq!(slot_index_for_page(&slots, 5), 2);
        assert_eq!(slot_index_for_page(&slots, 99), 0);
    }

    #[test]
    fn wide_pages_are_never_paired() {
        // Page 1 is wide, so page 0 stays alone and pairing resumes after it.
        assert_eq!(
            build_spreads(5, true, false, &BTreeSet::from([1])),
            [Single(0), Single(1), Pair(2, 3), Single(4)]
        );
        assert_eq!(
            build_spreads(5, true, false, &BTreeSet::from([2])),
            [Pair(0, 1), Single(2), Pair(3, 4)]
        );
    }

    #[test]
    fn wide_pages_do_not_matter_without_spreads() {
        assert_eq!(
            build_spreads(3, false, false, &BTreeSet::from([1])),
            [Single(0), Single(1), Single(2)]
        );
    }

    #[test]
    fn empty_when_no_pages() {
        assert!(build_spreads(0, true, false, &none()).is_empty());
        assert!(build_spreads(0, true, true, &none()).is_empty());
    }

    #[test]
    fn half_slots_give_every_page_two_consecutive_slots() {
        let slot = |page, part| HalfSlot { page, part };
        assert_eq!(
            build_half_slots(2, &none()),
            [
                slot(0, HalfPart::First),
                slot(0, HalfPart::Second),
                slot(1, HalfPart::First),
                slot(1, HalfPart::Second),
            ]
        );
        assert!(build_half_slots(0, &none()).is_empty());
    }

    #[test]
    fn half_slots_keep_portrait_pages_whole() {
        let slot = |page, part| HalfSlot { page, part };
        assert_eq!(
            build_half_slots(3, &BTreeSet::from([0, 2])),
            [
                slot(0, HalfPart::Whole),
                slot(1, HalfPart::First),
                slot(1, HalfPart::Second),
                slot(2, HalfPart::Whole),
            ]
        );
    }
}

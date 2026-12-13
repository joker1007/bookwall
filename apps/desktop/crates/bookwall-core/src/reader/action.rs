use std::str::FromStr;

use super::settings::{ParseSettingError, ReadingDirection};
use super::spreads::{HalfSlot, Slot, slot_index_for_page};

/// Pages jumped by the "continuous" actions.
pub const CONTINUOUS_PAGE_STEP: usize = 5;

/// What an input (a key, a click zone) makes the reader do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReaderAction {
    None,
    ToggleMenu,
    /// Step one slot: a page, a spread or a half page.
    Previous,
    Next,
    /// Step exactly one page, even in a spread, to realign it.
    PreviousSingle,
    NextSingle,
    /// Jump several pages at once.
    PreviousContinuous,
    NextContinuous,
    First,
    Last,
}

impl ReaderAction {
    /// The actions a click zone can be assigned.
    pub const ASSIGNABLE: [Self; 8] = [
        Self::None,
        Self::ToggleMenu,
        Self::Previous,
        Self::Next,
        Self::PreviousSingle,
        Self::NextSingle,
        Self::PreviousContinuous,
        Self::NextContinuous,
    ];

    /// Whether the action advances through the book, which at the last page
    /// means reading past its end.
    #[must_use]
    pub fn is_forward(self) -> bool {
        matches!(self, Self::Next | Self::NextSingle | Self::NextContinuous)
    }

    /// The name the action is stored under in the configuration.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::ToggleMenu => "toggle-menu",
            Self::Previous => "previous",
            Self::Next => "next",
            Self::PreviousSingle => "previous-single",
            Self::NextSingle => "next-single",
            Self::PreviousContinuous => "previous-continuous",
            Self::NextContinuous => "next-continuous",
            Self::First => "first",
            Self::Last => "last",
        }
    }
}

impl FromStr for ReaderAction {
    type Err = ParseSettingError;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        const ALL: [ReaderAction; 10] = [
            ReaderAction::None,
            ReaderAction::ToggleMenu,
            ReaderAction::Previous,
            ReaderAction::Next,
            ReaderAction::PreviousSingle,
            ReaderAction::NextSingle,
            ReaderAction::PreviousContinuous,
            ReaderAction::NextContinuous,
            ReaderAction::First,
            ReaderAction::Last,
        ];
        ALL.into_iter()
            .find(|action| action.as_str() == name)
            .ok_or_else(|| ParseSettingError::new(name))
    }
}

/// How far a directional key moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepSize {
    Slot,
    Single,
    Continuous,
}

/// A horizontal side of the window, as named by an arrow key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

impl Side {
    /// The movement toward this side: the reading direction decides which
    /// side is forward.
    #[must_use]
    pub fn action(self, direction: ReadingDirection, step: StepSize) -> ReaderAction {
        let forward = matches!(
            (self, direction),
            (Self::Right, ReadingDirection::Ltr) | (Self::Left, ReadingDirection::Rtl)
        );
        match (forward, step) {
            (true, StepSize::Slot) => ReaderAction::Next,
            (true, StepSize::Single) => ReaderAction::NextSingle,
            (true, StepSize::Continuous) => ReaderAction::NextContinuous,
            (false, StepSize::Slot) => ReaderAction::Previous,
            (false, StepSize::Single) => ReaderAction::PreviousSingle,
            (false, StepSize::Continuous) => ReaderAction::PreviousContinuous,
        }
    }
}

/// Horizontal thirds of the page area that receive clicks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClickZone {
    Left,
    Center,
    Right,
}

impl ClickZone {
    /// The zone a click at `x` falls in, in an area `width` wide.
    #[must_use]
    pub fn at(x: f64, width: f64) -> Self {
        if x < width / 3.0 {
            Self::Left
        } else if x > width * 2.0 / 3.0 {
            Self::Right
        } else {
            Self::Center
        }
    }

    /// Swaps left and right, so a right-to-left reader advances on the physical left.
    #[must_use]
    pub fn flipped_for_rtl(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
            Self::Center => Self::Center,
        }
    }
}

/// The actions of the left and right click zones, as laid out for
/// left-to-right reading; right-to-left reading swaps them. The center zone
/// always toggles the menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClickZoneConfig {
    pub left: ReaderAction,
    pub right: ReaderAction,
}

impl Default for ClickZoneConfig {
    fn default() -> Self {
        Self {
            left: ReaderAction::Previous,
            right: ReaderAction::Next,
        }
    }
}

impl ClickZoneConfig {
    /// The action of a click in the physical `zone` while reading in `direction`.
    #[must_use]
    pub fn action_for(self, zone: ClickZone, direction: ReadingDirection) -> ReaderAction {
        let logical = match direction {
            ReadingDirection::Ltr => zone,
            ReadingDirection::Rtl => zone.flipped_for_rtl(),
        };
        match logical {
            ClickZone::Left => self.left,
            ClickZone::Right => self.right,
            ClickZone::Center => ReaderAction::ToggleMenu,
        }
    }
}

/// The page `action` moves to from `current`, or `None` when it does not move
/// pages. The result may lie past the last page; callers clamp it.
#[must_use]
pub fn target_page(action: ReaderAction, slots: &[Slot], current: usize) -> Option<usize> {
    let slot = slot_index_for_page(slots, current);
    let first_of = |index: Option<usize>| {
        index
            .and_then(|index| slots.get(index))
            .map_or(current, |slot| slot.first())
    };
    match action {
        ReaderAction::Next => Some(first_of(slot.checked_add(1))),
        ReaderAction::Previous => Some(first_of(slot.checked_sub(1))),
        ReaderAction::NextSingle => Some(current.saturating_add(1)),
        ReaderAction::PreviousSingle => Some(current.saturating_sub(1)),
        ReaderAction::NextContinuous => Some(current.saturating_add(CONTINUOUS_PAGE_STEP)),
        ReaderAction::PreviousContinuous => Some(current.saturating_sub(CONTINUOUS_PAGE_STEP)),
        ReaderAction::First => Some(0),
        ReaderAction::Last => Some(usize::MAX),
        ReaderAction::ToggleMenu | ReaderAction::None => None,
    }
}

/// The half-page slot `action` moves to from `current_slot`. Plain next and
/// previous step one slot; the other actions step whole pages and land on the
/// page's first slot. `None` when the action does not move pages.
#[must_use]
pub fn half_target_slot(
    action: ReaderAction,
    current_slot: usize,
    slots: &[HalfSlot],
) -> Option<usize> {
    let page = slots.get(current_slot)?.page;
    let last = slots.len() - 1;
    let first_slot_of = |target: usize| {
        slots
            .iter()
            .position(|slot| slot.page >= target)
            .unwrap_or(last)
    };
    let target = match action {
        ReaderAction::Next => current_slot + 1,
        ReaderAction::Previous => current_slot.saturating_sub(1),
        ReaderAction::NextSingle => first_slot_of(page + 1),
        ReaderAction::PreviousSingle => first_slot_of(page.saturating_sub(1)),
        ReaderAction::NextContinuous => first_slot_of(page + CONTINUOUS_PAGE_STEP),
        ReaderAction::PreviousContinuous => {
            first_slot_of(page.saturating_sub(CONTINUOUS_PAGE_STEP))
        }
        ReaderAction::First => 0,
        ReaderAction::Last => last,
        ReaderAction::ToggleMenu | ReaderAction::None => return None,
    };
    Some(target.min(last))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::reader::spreads::{build_half_slots, build_spreads};

    fn single_slots() -> Vec<Slot> {
        build_spreads(10, false, false, &BTreeSet::new())
    }

    fn spread_slots() -> Vec<Slot> {
        build_spreads(10, true, false, &BTreeSet::new())
    }

    #[test]
    fn default_zones_are_previous_menu_next() {
        let config = ClickZoneConfig::default();
        let ltr = |zone| config.action_for(zone, ReadingDirection::Ltr);
        assert_eq!(ltr(ClickZone::Left), ReaderAction::Previous);
        assert_eq!(ltr(ClickZone::Center), ReaderAction::ToggleMenu);
        assert_eq!(ltr(ClickZone::Right), ReaderAction::Next);
    }

    #[test]
    fn right_to_left_reading_swaps_the_side_zones() {
        let config = ClickZoneConfig {
            left: ReaderAction::PreviousContinuous,
            right: ReaderAction::NextSingle,
        };
        let rtl = |zone| config.action_for(zone, ReadingDirection::Rtl);
        assert_eq!(rtl(ClickZone::Left), ReaderAction::NextSingle);
        assert_eq!(rtl(ClickZone::Center), ReaderAction::ToggleMenu);
        assert_eq!(rtl(ClickZone::Right), ReaderAction::PreviousContinuous);
    }

    #[test]
    fn clicks_fall_into_thirds() {
        assert_eq!(ClickZone::at(10.0, 300.0), ClickZone::Left);
        assert_eq!(ClickZone::at(150.0, 300.0), ClickZone::Center);
        assert_eq!(ClickZone::at(290.0, 300.0), ClickZone::Right);
    }

    #[test]
    fn arrow_keys_resolve_through_the_reading_direction() {
        use ReadingDirection::{Ltr, Rtl};
        assert_eq!(Side::Left.action(Rtl, StepSize::Slot), ReaderAction::Next);
        assert_eq!(
            Side::Right.action(Rtl, StepSize::Single),
            ReaderAction::PreviousSingle
        );
        assert_eq!(
            Side::Right.action(Ltr, StepSize::Continuous),
            ReaderAction::NextContinuous
        );
        assert_eq!(
            Side::Left.action(Ltr, StepSize::Slot),
            ReaderAction::Previous
        );
    }

    #[test]
    fn next_and_previous_step_one_slot() {
        assert_eq!(target_page(ReaderAction::Next, &single_slots(), 3), Some(4));
        assert_eq!(
            target_page(ReaderAction::Previous, &single_slots(), 3),
            Some(2)
        );
        // In a spread, a slot is two pages.
        assert_eq!(target_page(ReaderAction::Next, &spread_slots(), 2), Some(4));
        assert_eq!(target_page(ReaderAction::Next, &spread_slots(), 3), Some(4));
        assert_eq!(
            target_page(ReaderAction::Previous, &spread_slots(), 4),
            Some(2)
        );
    }

    #[test]
    fn next_and_previous_stay_put_at_the_ends() {
        assert_eq!(
            target_page(ReaderAction::Previous, &spread_slots(), 1),
            Some(1)
        );
        assert_eq!(target_page(ReaderAction::Next, &spread_slots(), 8), Some(8));
    }

    #[test]
    fn single_actions_step_exactly_one_page_in_a_spread() {
        assert_eq!(
            target_page(ReaderAction::NextSingle, &spread_slots(), 2),
            Some(3)
        );
        assert_eq!(
            target_page(ReaderAction::PreviousSingle, &spread_slots(), 2),
            Some(1)
        );
        assert_eq!(
            target_page(ReaderAction::PreviousSingle, &spread_slots(), 0),
            Some(0)
        );
    }

    #[test]
    fn continuous_actions_jump_several_pages() {
        assert_eq!(
            target_page(ReaderAction::NextContinuous, &single_slots(), 2),
            Some(7)
        );
        assert_eq!(
            target_page(ReaderAction::PreviousContinuous, &single_slots(), 2),
            Some(0)
        );
    }

    #[test]
    fn menu_and_none_do_not_move() {
        assert_eq!(
            target_page(ReaderAction::ToggleMenu, &single_slots(), 2),
            None
        );
        assert_eq!(target_page(ReaderAction::None, &single_slots(), 2), None);
    }

    #[test]
    fn half_slots_step_by_halves_and_jump_by_pages() {
        // Page 1 is portrait: slots are 0a 0b 1 2a 2b 3a 3b.
        let slots = build_half_slots(4, &BTreeSet::from([1]));
        assert_eq!(half_target_slot(ReaderAction::Next, 0, &slots), Some(1));
        assert_eq!(half_target_slot(ReaderAction::Next, 1, &slots), Some(2));
        assert_eq!(half_target_slot(ReaderAction::Previous, 3, &slots), Some(2));
        assert_eq!(half_target_slot(ReaderAction::Previous, 0, &slots), Some(0));
        assert_eq!(half_target_slot(ReaderAction::Next, 6, &slots), Some(6));
        assert_eq!(
            half_target_slot(ReaderAction::NextSingle, 0, &slots),
            Some(2)
        );
        assert_eq!(
            half_target_slot(ReaderAction::PreviousSingle, 4, &slots),
            Some(2)
        );
        assert_eq!(
            half_target_slot(ReaderAction::NextContinuous, 0, &slots),
            Some(6)
        );
        assert_eq!(
            half_target_slot(ReaderAction::PreviousContinuous, 6, &slots),
            Some(0)
        );
        assert_eq!(half_target_slot(ReaderAction::ToggleMenu, 0, &slots), None);
    }

    #[test]
    fn stored_names_round_trip() {
        for action in ReaderAction::ASSIGNABLE {
            assert_eq!(action.as_str().parse(), Ok(action));
        }
        assert!("teleport".parse::<ReaderAction>().is_err());
    }

    #[test]
    fn forward_actions_are_the_next_family() {
        assert!(ReaderAction::NextContinuous.is_forward());
        assert!(!ReaderAction::Previous.is_forward());
        assert!(!ReaderAction::Last.is_forward());
    }
}

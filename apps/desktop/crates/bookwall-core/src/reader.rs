//! Reader behavior that does not depend on a GUI toolkit.

mod action;
mod layout;
mod prefetch;
mod session;
mod settings;
mod spreads;

pub use action::{
    CONTINUOUS_PAGE_STEP, ClickZone, ClickZoneConfig, ReaderAction, Side, StepSize,
    half_target_slot, target_page,
};
pub use layout::{Placement, Rect, Size};
pub use prefetch::prefetch_order;
pub use session::{Outcome, ReaderSession, Shown};
pub use settings::{BookSettings, FitMode, ParseSettingError, ReadingDirection, SpreadMode};
pub use spreads::{HalfPart, HalfSlot, Slot, build_half_slots, build_spreads, slot_index_for_page};

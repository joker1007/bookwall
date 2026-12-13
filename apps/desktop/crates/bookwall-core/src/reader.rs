//! Reader behavior that does not depend on a GUI toolkit.

mod prefetch;
mod session;
mod settings;

pub use prefetch::prefetch_order;
pub use session::{NavAction, ReaderSession, Side};
pub use settings::{BookSettings, FitMode, ParseSettingError, ReadingDirection, SpreadMode};

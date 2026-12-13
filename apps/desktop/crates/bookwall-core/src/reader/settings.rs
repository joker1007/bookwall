use std::str::FromStr;

/// The order pages are read in, which decides the side "next" is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ReadingDirection {
    Ltr,
    #[default]
    Rtl,
}

/// Two-page spread setting. `Auto` follows the window: a spread only when it is landscape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SpreadMode {
    #[default]
    Off,
    Auto,
    On,
}

/// How a single page is fitted to the window. Spreads always show whole pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FitMode {
    /// The whole page is visible.
    #[default]
    Width,
    /// The page fills the height; the overflowing width is panned.
    Height,
    /// A landscape page is split down the middle and each half is shown as a
    /// page of its own. Portrait pages are shown whole.
    Half,
}

/// Reader settings kept per book.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BookSettings {
    pub direction: ReadingDirection,
    pub spread_mode: SpreadMode,
    pub fit_mode: FitMode,
    /// In a spread, show landscape pages alone instead of pairing them.
    pub wide_single: bool,
}

/// A stored setting value that names no known variant.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown setting value: {0}")]
pub struct ParseSettingError(String);

impl ParseSettingError {
    pub(super) fn new(value: &str) -> Self {
        Self(value.to_owned())
    }
}

/// Gives an enum a stable textual form for storage, shared with the Android
/// app's column values.
macro_rules! stored_names {
    ($type:ty { $($variant:ident => $name:literal),+ $(,)? }) => {
        impl $type {
            #[must_use]
            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $name),+
                }
            }
        }

        impl FromStr for $type {
            type Err = ParseSettingError;

            fn from_str(value: &str) -> Result<Self, Self::Err> {
                match value {
                    $($name => Ok(Self::$variant),)+
                    other => Err(ParseSettingError::new(other)),
                }
            }
        }
    };
}

stored_names!(ReadingDirection { Ltr => "LTR", Rtl => "RTL" });
stored_names!(SpreadMode { Off => "OFF", Auto => "AUTO", On => "ON" });
stored_names!(FitMode { Width => "WIDTH", Height => "HEIGHT", Half => "HALF" });

impl SpreadMode {
    /// Whether pages are paired in a window of the given orientation.
    #[must_use]
    pub fn is_enabled(self, landscape: bool) -> bool {
        match self {
            Self::Off => false,
            Self::On => true,
            Self::Auto => landscape,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_names_round_trip() {
        for mode in [SpreadMode::Off, SpreadMode::Auto, SpreadMode::On] {
            assert_eq!(mode.as_str().parse(), Ok(mode));
        }
        for fit in [FitMode::Width, FitMode::Height, FitMode::Half] {
            assert_eq!(fit.as_str().parse(), Ok(fit));
        }
        assert_eq!("RTL".parse(), Ok(ReadingDirection::Rtl));
        assert!("sideways".parse::<ReadingDirection>().is_err());
    }

    #[test]
    fn auto_spread_follows_the_window_orientation() {
        assert!(SpreadMode::Auto.is_enabled(true));
        assert!(!SpreadMode::Auto.is_enabled(false));
        assert!(SpreadMode::On.is_enabled(false));
        assert!(!SpreadMode::Off.is_enabled(true));
    }
}

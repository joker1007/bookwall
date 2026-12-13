use std::str::FromStr;

use crate::reader::ParseSettingError;

macro_rules! stored_names {
    ($type:ident { $($variant:ident => $name:literal),+ $(,)? }) => {
        impl $type {
            pub const ALL: [Self; [$(Self::$variant),+].len()] = [$(Self::$variant),+];

            /// The name the value is stored under, and that the glue knows it by.
            #[must_use]
            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $name),+
                }
            }
        }

        impl FromStr for $type {
            type Err = ParseSettingError;

            fn from_str(name: &str) -> Result<Self, Self::Err> {
                match name {
                    $($name => Ok(Self::$variant),)+
                    _ => Err(ParseSettingError::new(name)),
                }
            }
        }
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EpubTheme {
    #[default]
    Light,
    Sepia,
    Dark,
}

stored_names!(EpubTheme {
    Light => "light",
    Sepia => "sepia",
    Dark => "dark",
});

impl EpubTheme {
    /// The page color around the text, as `(red, green, blue)`; matches
    /// `pageBackground` in the glue's styles.
    #[must_use]
    pub fn background(self) -> (u8, u8, u8) {
        match self {
            Self::Light => (0xff, 0xff, 0xff),
            Self::Sepia => (0xf4, 0xec, 0xd8),
            Self::Dark => (0x1a, 0x1a, 0x1a),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WritingMode {
    /// As the book's own styles say.
    #[default]
    Auto,
    Vertical,
    Horizontal,
}

stored_names!(WritingMode {
    Auto => "auto",
    Vertical => "vertical",
    Horizontal => "horizontal",
});

/// Font size relative to the book's own, in percent, within the supported range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct FontSize(u32);

impl FontSize {
    pub const MIN: Self = Self(50);
    pub const MAX: Self = Self(300);
    /// How much one step of the size controls changes it.
    pub const STEP: u32 = 10;

    /// The size nearest to `percent` that is supported.
    #[must_use]
    pub fn new(percent: u32) -> Self {
        Self(percent.clamp(Self::MIN.0, Self::MAX.0))
    }

    #[must_use]
    pub fn percent(self) -> u32 {
        self.0
    }

    #[must_use]
    pub fn larger(self) -> Self {
        Self::new(self.0.saturating_add(Self::STEP))
    }

    #[must_use]
    pub fn smaller(self) -> Self {
        Self::new(self.0.saturating_sub(Self::STEP))
    }
}

impl Default for FontSize {
    fn default() -> Self {
        Self(100)
    }
}

/// How EPUB text is presented, for every book.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EpubSettings {
    pub theme: EpubTheme,
    pub font_size: FontSize,
    pub writing_mode: WritingMode,
}

impl EpubSettings {
    /// The payload of the glue's `setStyles`.
    #[must_use]
    pub fn styles_json(self) -> String {
        serde_json::json!({
            "fontSize": self.font_size.percent(),
            "theme": self.theme.as_str(),
            "writingMode": self.writing_mode.as_str(),
        })
        .to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn styles_match_what_the_glue_reads() {
        let settings = EpubSettings {
            theme: EpubTheme::Sepia,
            font_size: FontSize::new(130),
            writing_mode: WritingMode::Vertical,
        };
        let json: serde_json::Value =
            serde_json::from_str(&settings.styles_json()).expect("valid JSON");
        assert_eq!(
            json,
            serde_json::json!({"fontSize": 130, "theme": "sepia", "writingMode": "vertical"})
        );
    }

    #[test]
    fn font_size_stays_in_range() {
        assert_eq!(FontSize::new(10), FontSize::MIN);
        assert_eq!(FontSize::new(1000), FontSize::MAX);
        assert_eq!(FontSize::default().larger().percent(), 110);
        assert_eq!(FontSize::default().smaller().percent(), 90);
        assert_eq!(FontSize::MAX.larger(), FontSize::MAX);
        assert_eq!(FontSize::MIN.smaller(), FontSize::MIN);
    }

    #[test]
    fn names_round_trip() {
        for theme in EpubTheme::ALL {
            assert_eq!(theme.as_str().parse::<EpubTheme>(), Ok(theme));
        }
        for mode in WritingMode::ALL {
            assert_eq!(mode.as_str().parse::<WritingMode>(), Ok(mode));
        }
        assert!("purple".parse::<EpubTheme>().is_err());
    }
}

use std::borrow::Cow;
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

/// The typeface EPUB text is set in.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum EpubFont {
    /// As the book's own styles say.
    #[default]
    Book,
    Serif,
    SansSerif,
    /// A font family installed on the system, by its name.
    Family(String),
}

impl EpubFont {
    const FAMILY_PREFIX: &str = "family:";

    /// The name the font is stored under.
    #[must_use]
    pub fn stored_name(&self) -> Cow<'static, str> {
        match self {
            Self::Book => Cow::Borrowed("book"),
            Self::Serif => Cow::Borrowed("serif"),
            Self::SansSerif => Cow::Borrowed("sans-serif"),
            Self::Family(name) => Cow::Owned(format!("{}{name}", Self::FAMILY_PREFIX)),
        }
    }

    /// The CSS `font-family` value, or `None` to keep the book's.
    #[must_use]
    pub fn css(&self) -> Option<String> {
        match self {
            Self::Book => None,
            Self::Serif => Some("serif".to_owned()),
            Self::SansSerif => Some("sans-serif".to_owned()),
            Self::Family(name) => {
                let mut quoted = String::with_capacity(name.len() + 2);
                quoted.push('"');
                for c in name.chars().filter(|c| !c.is_control()) {
                    if matches!(c, '"' | '\\') {
                        quoted.push('\\');
                    }
                    quoted.push(c);
                }
                quoted.push('"');
                Some(quoted)
            }
        }
    }
}

/// The font stored under a name; one this version does not know is the book's.
impl From<&str> for EpubFont {
    fn from(stored_name: &str) -> Self {
        match stored_name {
            "serif" => Self::Serif,
            "sans-serif" => Self::SansSerif,
            _ => match stored_name.strip_prefix(Self::FAMILY_PREFIX) {
                Some(family) if !family.is_empty() => Self::Family(family.to_owned()),
                _ => Self::Book,
            },
        }
    }
}

/// How EPUB text is presented, for every book.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EpubSettings {
    pub theme: EpubTheme,
    pub font_size: FontSize,
    pub writing_mode: WritingMode,
    pub font: EpubFont,
}

impl EpubSettings {
    /// The payload of the glue's `setStyles`.
    #[must_use]
    pub fn styles_json(&self) -> String {
        serde_json::json!({
            "fontFamily": self.font.css(),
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
            font: EpubFont::Serif,
        };
        let json: serde_json::Value =
            serde_json::from_str(&settings.styles_json()).expect("valid JSON");
        assert_eq!(
            json,
            serde_json::json!({
                "fontFamily": "serif",
                "fontSize": 130,
                "theme": "sepia",
                "writingMode": "vertical",
            })
        );
        let book = EpubSettings::default().styles_json();
        let json: serde_json::Value = serde_json::from_str(&book).expect("valid JSON");
        assert_eq!(json["fontFamily"], serde_json::Value::Null);
    }

    #[test]
    fn a_font_family_is_quoted_for_css() {
        let family = EpubFont::Family("Noto Serif CJK JP".to_owned());
        assert_eq!(family.css().as_deref(), Some(r#""Noto Serif CJK JP""#));
        let hostile = EpubFont::Family("a\"; } body { color: red\n".to_owned());
        assert_eq!(
            hostile.css().as_deref(),
            Some(r#""a\"; } body { color: red""#)
        );
    }

    #[test]
    fn fonts_round_trip_through_their_stored_names() {
        for font in [
            EpubFont::Book,
            EpubFont::Serif,
            EpubFont::SansSerif,
            EpubFont::Family("IPAexMincho".to_owned()),
        ] {
            assert_eq!(EpubFont::from(font.stored_name().as_ref()), font);
        }
        assert_eq!(EpubFont::from("cursive"), EpubFont::Book);
        assert_eq!(EpubFont::from("family:"), EpubFont::Book);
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

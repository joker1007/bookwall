use serde::Deserialize;
use serde_json::Value;

use super::settings::EpubSettings;
use crate::reader::{ClickZone, Side};

/// A call into `window.foliateGlue`.
#[derive(Debug, Clone, PartialEq)]
pub enum EpubCommand {
    SetStyles(EpubSettings),
    /// Fetch the book at `url` and show it at `cfi`, or at its start.
    Open {
        url: String,
        cfi: Option<String>,
    },
    Next,
    Previous,
    /// Go to a target of the table of contents.
    GoToHref(String),
    /// Go to a point of the book, from 0 to 1.
    GoToFraction(f64),
}

impl EpubCommand {
    /// The JavaScript that performs the command.
    #[must_use]
    pub fn to_script(&self) -> String {
        let call = match self {
            Self::SetStyles(settings) => format!("setStyles({})", literal(&settings.styles_json())),
            Self::Open { url, cfi } => {
                let cfi = cfi.as_deref().map_or_else(|| "null".to_owned(), literal);
                format!("open({}, {cfi})", literal(url))
            }
            Self::Next => "next()".to_owned(),
            Self::Previous => "prev()".to_owned(),
            Self::GoToHref(href) => format!("goTo({})", literal(href)),
            Self::GoToFraction(fraction) => {
                format!("goToFraction({})", fraction.clamp(0.0, 1.0))
            }
        };
        format!("window.foliateGlue.{call}")
    }
}

/// Line separators that JSON leaves bare inside strings but that older
/// JavaScript engines reject there.
const LINE_SEPARATORS: [char; 2] = ['\u{2028}', '\u{2029}'];

/// A JavaScript string literal holding `text`.
fn literal(text: &str) -> String {
    let mut literal = Value::from(text).to_string();
    for separator in LINE_SEPARATORS {
        if literal.contains(separator) {
            let escaped = format!("\\u{:04x}", u32::from(separator));
            literal = literal.replace(separator, &escaped);
        }
    }
    literal
}

/// An entry of an EPUB's table of contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EpubTocEntry {
    pub title: String,
    /// Where the entry leads, for [`EpubCommand::GoToHref`].
    pub href: Option<String>,
    /// How deeply the entry is nested; top-level entries are at 0.
    pub depth: usize,
}

/// A call from the glue to the host's bridge.
#[derive(Debug, Clone, PartialEq)]
pub enum EpubEvent {
    /// The glue is loaded and waits for a book.
    Ready,
    BookOpened {
        toc: Vec<EpubTocEntry>,
        /// Whether the book's pages progress right to left.
        rtl: bool,
    },
    Relocated {
        cfi: String,
        fraction: f64,
    },
    /// The book's text turned out to be vertical, so it reads right to left.
    VerticalDetected,
    Tap(ClickZone),
    /// The content was dragged toward a side.
    Swipe(Side),
    /// "Next" was asked for on the last page.
    ReachedEnd,
    Error(String),
}

#[derive(Debug, thiserror::Error)]
pub enum EpubEventError {
    #[error("the bridge message is not valid JSON")]
    Json(#[from] serde_json::Error),
    #[error("unknown bridge call {0:?}")]
    UnknownCall(String),
    #[error("bad arguments for bridge call {0:?}")]
    BadArguments(String),
}

#[derive(Deserialize)]
struct Message {
    name: String,
    #[serde(default)]
    args: Vec<Value>,
}

#[derive(Deserialize)]
struct TocItem {
    #[serde(default)]
    label: String,
    #[serde(default)]
    href: Option<String>,
    #[serde(default)]
    subitems: Vec<TocItem>,
}

impl EpubEvent {
    /// Reads a bridge message: `{"name": <method>, "args": [...]}`, with the
    /// methods and arguments of Android's `AndroidBridge`.
    ///
    /// # Errors
    ///
    /// Fails when the message is not one the glue sends.
    pub fn parse(message: &str) -> Result<Self, EpubEventError> {
        let Message { name, args } = serde_json::from_str(message)?;
        let text = |index: usize| args.get(index).and_then(Value::as_str);
        let event = match name.as_str() {
            "onReady" => Some(Self::Ready),
            "onBookOpened" => text(0).zip(text(1)).and_then(|(toc, dir)| {
                let items: Vec<TocItem> = serde_json::from_str(toc).ok()?;
                let mut toc = Vec::new();
                flatten(items, 0, &mut toc);
                Some(Self::BookOpened {
                    toc,
                    rtl: dir == "rtl",
                })
            }),
            "onRelocate" => {
                text(0)
                    .zip(args.get(1).and_then(Value::as_f64))
                    .map(|(cfi, fraction)| Self::Relocated {
                        cfi: cfi.to_owned(),
                        fraction: fraction.clamp(0.0, 1.0),
                    })
            }
            // "vertical" is the only mode the glue reports.
            "onWritingModeDetected" => text(0).map(|_| Self::VerticalDetected),
            "onTap" => text(0).and_then(|zone| match zone {
                "left" => Some(Self::Tap(ClickZone::Left)),
                "center" => Some(Self::Tap(ClickZone::Center)),
                "right" => Some(Self::Tap(ClickZone::Right)),
                _ => None,
            }),
            "onSwipe" => text(0).and_then(|direction| match direction {
                "left" => Some(Self::Swipe(Side::Left)),
                "right" => Some(Self::Swipe(Side::Right)),
                _ => None,
            }),
            "onReachedEnd" => Some(Self::ReachedEnd),
            "onError" => Some(Self::Error(text(0).unwrap_or_default().to_owned())),
            _ => return Err(EpubEventError::UnknownCall(name)),
        };
        event.ok_or(EpubEventError::BadArguments(name))
    }
}

fn flatten(items: Vec<TocItem>, depth: usize, toc: &mut Vec<EpubTocEntry>) {
    for item in items {
        let title = item.label.trim();
        if !title.is_empty() {
            toc.push(EpubTocEntry {
                title: title.to_owned(),
                href: item.href.filter(|href| !href.is_empty()),
                depth,
            });
        }
        flatten(item.subitems, depth + 1, toc);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::epub::EpubTheme;

    fn parse(message: &str) -> EpubEvent {
        EpubEvent::parse(message).unwrap_or_else(|error| panic!("{message}: {error}"))
    }

    #[test]
    fn commands_become_glue_calls() {
        assert_eq!(EpubCommand::Next.to_script(), "window.foliateGlue.next()");
        assert_eq!(
            EpubCommand::Previous.to_script(),
            "window.foliateGlue.prev()"
        );
        assert_eq!(
            EpubCommand::GoToFraction(1.5).to_script(),
            "window.foliateGlue.goToFraction(1)"
        );
        assert_eq!(
            EpubCommand::Open {
                url: "bookwall://reader/book.epub".to_owned(),
                cfi: None,
            }
            .to_script(),
            r#"window.foliateGlue.open("bookwall://reader/book.epub", null)"#
        );
        assert_eq!(
            EpubCommand::Open {
                url: "u".to_owned(),
                cfi: Some("epubcfi(/6/4!/4/2[it's \"x\"])".to_owned()),
            }
            .to_script(),
            r#"window.foliateGlue.open("u", "epubcfi(/6/4!/4/2[it's \"x\"])")"#
        );
    }

    #[test]
    fn hostile_text_cannot_leave_its_string_literal() {
        let href = format!("a\"); alert(1); (\"\n{}</script>\\", LINE_SEPARATORS[0]);
        let script = EpubCommand::GoToHref(href.clone()).to_script();
        let literal = script
            .strip_prefix("window.foliateGlue.goTo(")
            .and_then(|rest| rest.strip_suffix(')'))
            .expect("one call");
        assert!(
            !literal.contains('\n') && !literal.contains(LINE_SEPARATORS),
            "{literal}"
        );
        let decoded: String = serde_json::from_str(literal).expect("one string literal");
        assert_eq!(decoded, href);
    }

    #[test]
    fn styles_are_passed_as_a_json_string() {
        let settings = EpubSettings {
            theme: EpubTheme::Dark,
            ..EpubSettings::default()
        };
        let script = EpubCommand::SetStyles(settings.clone()).to_script();
        let literal = script
            .strip_prefix("window.foliateGlue.setStyles(")
            .and_then(|rest| rest.strip_suffix(')'))
            .expect("one call");
        let payload: String = serde_json::from_str(literal).expect("a string literal");
        assert_eq!(payload, settings.styles_json());
    }

    #[test]
    fn bridge_calls_are_read() {
        assert_eq!(parse(r#"{"name":"onReady","args":[]}"#), EpubEvent::Ready);
        assert_eq!(
            parse(r#"{"name":"onRelocate","args":["epubcfi(/6/2)",0.25]}"#),
            EpubEvent::Relocated {
                cfi: "epubcfi(/6/2)".to_owned(),
                fraction: 0.25,
            }
        );
        assert_eq!(
            parse(r#"{"name":"onWritingModeDetected","args":["vertical"]}"#),
            EpubEvent::VerticalDetected
        );
        assert_eq!(
            parse(r#"{"name":"onTap","args":["center"]}"#),
            EpubEvent::Tap(ClickZone::Center)
        );
        assert_eq!(
            parse(r#"{"name":"onSwipe","args":["left"]}"#),
            EpubEvent::Swipe(Side::Left)
        );
        assert_eq!(parse(r#"{"name":"onReachedEnd"}"#), EpubEvent::ReachedEnd);
        assert_eq!(
            parse(r#"{"name":"onError","args":["HTTP 404"]}"#),
            EpubEvent::Error("HTTP 404".to_owned())
        );
    }

    #[test]
    fn the_table_of_contents_is_flattened() {
        let toc = r#"[
            {"label":" Part I ","href":"p1.xhtml","subitems":[
                {"label":"Chapter 1","href":"c1.xhtml#a","subitems":[]},
                {"label":"","href":"skipped.xhtml","subitems":[
                    {"label":"Deep","href":null,"subitems":[]}
                ]}
            ]},
            {"label":"Part II","href":"","subitems":[]}
        ]"#;
        let message = serde_json::json!({"name": "onBookOpened", "args": [toc, "rtl", 7]});
        let entry = |title: &str, href: Option<&str>, depth| EpubTocEntry {
            title: title.to_owned(),
            href: href.map(str::to_owned),
            depth,
        };
        assert_eq!(
            parse(&message.to_string()),
            EpubEvent::BookOpened {
                toc: vec![
                    entry("Part I", Some("p1.xhtml"), 0),
                    entry("Chapter 1", Some("c1.xhtml#a"), 1),
                    entry("Deep", None, 2),
                    entry("Part II", None, 0),
                ],
                rtl: true,
            }
        );
    }

    #[test]
    fn unexpected_messages_are_errors() {
        for (message, unknown) in [
            (r#"{"name":"onLaunchMissiles","args":[]}"#, true),
            (r#"{"name":"onTap","args":["top"]}"#, false),
            (r#"{"name":"onRelocate","args":["cfi"]}"#, false),
            (
                r#"{"name":"onBookOpened","args":["not json","ltr",1]}"#,
                false,
            ),
        ] {
            let error = EpubEvent::parse(message).expect_err(message);
            assert_eq!(
                matches!(error, EpubEventError::UnknownCall(_)),
                unknown,
                "{message}: {error}"
            );
        }
        assert!(matches!(
            EpubEvent::parse("onReady"),
            Err(EpubEventError::Json(_))
        ));
    }
}

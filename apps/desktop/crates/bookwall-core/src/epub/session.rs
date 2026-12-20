use super::EpubPosition;
use super::protocol::{EpubCommand, EpubEvent, EpubTocEntry};
use super::settings::EpubSettings;
use crate::reader::{ClickZoneConfig, ReaderAction, ReadingDirection, Side, StepSize};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EpubStatus {
    Loading,
    Ready,
    Failed(String),
}

/// What the host must do after the session handled something.
#[derive(Debug, Clone, PartialEq)]
pub enum EpubEffect {
    Run(EpubCommand),
    ToggleMenu,
    /// The position changed and should be saved.
    PositionChanged,
    /// The reader asked to go past the end of the book.
    ReachedEnd,
}

/// The state of one EPUB being read.
#[derive(Debug, Clone)]
pub struct EpubSession {
    book_url: String,
    /// Where to open the book, until it has been opened.
    start: Option<String>,
    settings: EpubSettings,
    status: EpubStatus,
    toc: Vec<EpubTocEntry>,
    rtl: bool,
    position: Option<EpubPosition>,
}

impl EpubSession {
    /// A session for the book the web view can fetch at `book_url`,
    /// to be opened where it was `saved`.
    #[must_use]
    pub fn new(book_url: String, settings: EpubSettings, saved: Option<EpubPosition>) -> Self {
        Self {
            book_url,
            start: saved.as_ref().map(|position| position.cfi.clone()),
            settings,
            status: EpubStatus::Loading,
            toc: Vec::new(),
            rtl: false,
            position: saved,
        }
    }

    #[must_use]
    pub fn settings(&self) -> EpubSettings {
        self.settings.clone()
    }

    #[must_use]
    pub fn status(&self) -> &EpubStatus {
        &self.status
    }

    #[must_use]
    pub fn toc(&self) -> &[EpubTocEntry] {
        &self.toc
    }

    /// The direction pages progress in: right to left for vertical text.
    #[must_use]
    pub fn direction(&self) -> ReadingDirection {
        if self.rtl {
            ReadingDirection::Rtl
        } else {
            ReadingDirection::Ltr
        }
    }

    #[must_use]
    pub fn position(&self) -> Option<&EpubPosition> {
        self.position.as_ref()
    }

    /// How far through the book the reader is, from 0 to 1.
    #[must_use]
    pub fn fraction(&self) -> f64 {
        let position = self.position.as_ref();
        position.map_or(0.0, |position| position.fraction)
    }

    /// Takes in a call from the glue.
    pub fn handle(&mut self, event: EpubEvent, zones: ClickZoneConfig) -> Vec<EpubEffect> {
        match event {
            EpubEvent::Ready => vec![
                // Styles go first so the first section is rendered with them.
                EpubEffect::Run(EpubCommand::SetStyles(self.settings.clone())),
                EpubEffect::Run(EpubCommand::Open {
                    url: self.book_url.clone(),
                    cfi: self.start.take(),
                }),
            ],
            EpubEvent::BookOpened { toc, rtl } => {
                self.toc = toc;
                self.rtl |= rtl;
                self.status = EpubStatus::Ready;
                Vec::new()
            }
            EpubEvent::Relocated { cfi, fraction } => {
                let position = EpubPosition { cfi, fraction };
                if self.position.as_ref() == Some(&position) {
                    return Vec::new();
                }
                self.position = Some(position);
                vec![EpubEffect::PositionChanged]
            }
            EpubEvent::VerticalDetected => {
                self.rtl = true;
                Vec::new()
            }
            EpubEvent::Tap(zone) => self.perform(zones.action_for(zone, self.direction())),
            // Dragging the content toward a side shows what lies on the other.
            EpubEvent::Swipe(side) => {
                let toward = match side {
                    Side::Left => Side::Right,
                    Side::Right => Side::Left,
                };
                self.perform(toward.action(self.direction(), StepSize::Slot))
            }
            EpubEvent::ReachedEnd => vec![EpubEffect::ReachedEnd],
            EpubEvent::Error(message) => {
                self.status = EpubStatus::Failed(message);
                Vec::new()
            }
        }
    }

    /// Performs a reader action. Reflowed text has no fixed pages, so every
    /// forward action turns one page, as does every backward one.
    pub fn perform(&mut self, action: ReaderAction) -> Vec<EpubEffect> {
        let command = match action {
            ReaderAction::None => return Vec::new(),
            ReaderAction::ToggleMenu => return vec![EpubEffect::ToggleMenu],
            ReaderAction::Next | ReaderAction::NextSingle | ReaderAction::NextContinuous => {
                EpubCommand::Next
            }
            ReaderAction::Previous
            | ReaderAction::PreviousSingle
            | ReaderAction::PreviousContinuous => EpubCommand::Previous,
            ReaderAction::First => EpubCommand::GoToFraction(0.0),
            ReaderAction::Last => EpubCommand::GoToFraction(1.0),
        };
        self.run(command)
    }

    /// Jumps to a point of the book, from 0 to 1.
    pub fn seek(&mut self, fraction: f64) -> Vec<EpubEffect> {
        self.run(EpubCommand::GoToFraction(fraction))
    }

    /// Follows an entry of the table of contents, by its position.
    pub fn open_toc_entry(&mut self, index: usize) -> Vec<EpubEffect> {
        let href = self.toc.get(index).and_then(|entry| entry.href.clone());
        href.map_or_else(Vec::new, |href| self.run(EpubCommand::GoToHref(href)))
    }

    pub fn set_settings(&mut self, settings: EpubSettings) -> Vec<EpubEffect> {
        if self.settings == settings {
            return Vec::new();
        }
        self.settings = settings.clone();
        // Sent even before the glue is ready: it keeps the last styles it was given.
        vec![EpubEffect::Run(EpubCommand::SetStyles(settings))]
    }

    /// Navigation only makes sense once the book is open.
    fn run(&self, command: EpubCommand) -> Vec<EpubEffect> {
        if self.status == EpubStatus::Ready {
            vec![EpubEffect::Run(command)]
        } else {
            Vec::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::epub::EpubTheme;
    use crate::reader::ClickZone;

    const URL: &str = "bookwall://reader/book.epub";

    fn zones() -> ClickZoneConfig {
        ClickZoneConfig::default()
    }

    fn opened(rtl: bool) -> EpubSession {
        let mut session = EpubSession::new(URL.to_owned(), EpubSettings::default(), None);
        session.handle(EpubEvent::Ready, zones());
        let toc = vec![
            EpubTocEntry {
                title: "One".to_owned(),
                href: Some("one.xhtml".to_owned()),
                depth: 0,
            },
            EpubTocEntry {
                title: "Unlinked".to_owned(),
                href: None,
                depth: 0,
            },
        ];
        session.handle(EpubEvent::BookOpened { toc, rtl }, zones());
        session
    }

    fn run(command: EpubCommand) -> Vec<EpubEffect> {
        vec![EpubEffect::Run(command)]
    }

    #[test]
    fn the_book_is_opened_where_it_was_left_once_the_glue_is_ready() {
        let saved = EpubPosition {
            cfi: "epubcfi(/6/8)".to_owned(),
            fraction: 0.4,
        };
        let settings = EpubSettings::default();
        let mut session = EpubSession::new(URL.to_owned(), settings.clone(), Some(saved));
        assert_eq!(session.fraction(), 0.4);
        assert_eq!(
            session.perform(ReaderAction::Next),
            [],
            "nothing to turn yet"
        );

        let effects = session.handle(EpubEvent::Ready, zones());
        assert_eq!(
            effects,
            [
                EpubEffect::Run(EpubCommand::SetStyles(settings)),
                EpubEffect::Run(EpubCommand::Open {
                    url: URL.to_owned(),
                    cfi: Some("epubcfi(/6/8)".to_owned()),
                }),
            ]
        );
        assert_eq!(*session.status(), EpubStatus::Loading);
    }

    #[test]
    fn relocation_updates_the_position_once() {
        let mut session = opened(false);
        let moved = || EpubEvent::Relocated {
            cfi: "epubcfi(/6/2)".to_owned(),
            fraction: 0.5,
        };
        assert_eq!(
            session.handle(moved(), zones()),
            [EpubEffect::PositionChanged]
        );
        assert_eq!(session.handle(moved(), zones()), []);
        assert_eq!(session.fraction(), 0.5);
        let cfi = session.position().map(|position| position.cfi.as_str());
        assert_eq!(cfi, Some("epubcfi(/6/2)"));
    }

    #[test]
    fn taps_and_swipes_follow_the_reading_direction() {
        let tap = EpubEvent::Tap;
        let mut ltr = opened(false);
        assert_eq!(
            ltr.handle(tap(ClickZone::Right), zones()),
            run(EpubCommand::Next)
        );
        assert_eq!(
            ltr.handle(tap(ClickZone::Left), zones()),
            run(EpubCommand::Previous)
        );
        assert_eq!(
            ltr.handle(tap(ClickZone::Center), zones()),
            [EpubEffect::ToggleMenu]
        );
        assert_eq!(
            ltr.handle(EpubEvent::Swipe(Side::Left), zones()),
            run(EpubCommand::Next)
        );

        let mut rtl = opened(true);
        assert_eq!(rtl.direction(), ReadingDirection::Rtl);
        assert_eq!(
            rtl.handle(tap(ClickZone::Left), zones()),
            run(EpubCommand::Next)
        );
        assert_eq!(
            rtl.handle(EpubEvent::Swipe(Side::Left), zones()),
            run(EpubCommand::Previous)
        );

        let mut vertical = opened(false);
        vertical.handle(EpubEvent::VerticalDetected, zones());
        assert_eq!(
            vertical.handle(tap(ClickZone::Left), zones()),
            run(EpubCommand::Next)
        );
    }

    #[test]
    fn click_zones_are_configurable() {
        let mut session = opened(false);
        let zones = ClickZoneConfig {
            left: ReaderAction::ToggleMenu,
            right: ReaderAction::None,
        };
        assert_eq!(
            session.handle(EpubEvent::Tap(ClickZone::Left), zones),
            [EpubEffect::ToggleMenu]
        );
        assert_eq!(session.handle(EpubEvent::Tap(ClickZone::Right), zones), []);
    }

    #[test]
    fn actions_map_to_glue_commands() {
        let mut session = opened(false);
        assert_eq!(
            session.perform(ReaderAction::NextContinuous),
            run(EpubCommand::Next)
        );
        assert_eq!(
            session.perform(ReaderAction::First),
            run(EpubCommand::GoToFraction(0.0))
        );
        assert_eq!(session.seek(0.75), run(EpubCommand::GoToFraction(0.75)));
        assert_eq!(
            session.open_toc_entry(0),
            run(EpubCommand::GoToHref("one.xhtml".to_owned()))
        );
        assert_eq!(session.open_toc_entry(1), []);
        assert_eq!(session.open_toc_entry(9), []);
    }

    #[test]
    fn settings_are_sent_when_they_change() {
        let mut session = opened(false);
        let dark = EpubSettings {
            theme: EpubTheme::Dark,
            ..EpubSettings::default()
        };
        assert_eq!(
            session.set_settings(dark.clone()),
            run(EpubCommand::SetStyles(dark.clone()))
        );
        assert_eq!(session.set_settings(dark.clone()), []);
        assert_eq!(session.settings(), dark);
    }

    #[test]
    fn errors_and_the_end_are_reported() {
        let mut session = opened(false);
        assert_eq!(
            session.handle(EpubEvent::ReachedEnd, zones()),
            [EpubEffect::ReachedEnd]
        );
        session.handle(EpubEvent::Error("HTTP 404".to_owned()), zones());
        assert_eq!(*session.status(), EpubStatus::Failed("HTTP 404".to_owned()));
        assert_eq!(session.perform(ReaderAction::Next), []);
    }
}

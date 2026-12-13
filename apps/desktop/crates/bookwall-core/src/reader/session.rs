use super::settings::{BookSettings, ReadingDirection};

/// A page movement, independent of the input that asked for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavAction {
    Next,
    Previous,
    First,
    Last,
}

/// A horizontal side of the window, as hit by an arrow key or a click.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

impl Side {
    /// The movement this side stands for: the reading direction decides which
    /// side is forward.
    #[must_use]
    pub fn action(self, direction: ReadingDirection) -> NavAction {
        match (self, direction) {
            (Self::Right, ReadingDirection::Ltr) | (Self::Left, ReadingDirection::Rtl) => {
                NavAction::Next
            }
            (Self::Left, ReadingDirection::Ltr) | (Self::Right, ReadingDirection::Rtl) => {
                NavAction::Previous
            }
        }
    }
}

/// The position in an open book and the settings it is read with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReaderSession {
    page_count: usize,
    current_page: usize,
    settings: BookSettings,
}

impl ReaderSession {
    /// Starts reading a book of `page_count` pages at `start_page`, counted
    /// from 0 and clamped to the book.
    #[must_use]
    pub fn new(page_count: usize, start_page: usize, settings: BookSettings) -> Self {
        let mut session = Self {
            page_count,
            current_page: 0,
            settings,
        };
        session.current_page = session.clamp(start_page);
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
    }

    /// Moves to `page`, clamped to the book. Returns whether the page changed.
    pub fn go_to(&mut self, page: usize) -> bool {
        let target = self.clamp(page);
        let changed = target != self.current_page;
        self.current_page = target;
        changed
    }

    /// Performs a page movement. Returns whether the page changed.
    pub fn navigate(&mut self, action: NavAction) -> bool {
        let target = match action {
            NavAction::Next => self.current_page.saturating_add(1),
            NavAction::Previous => self.current_page.saturating_sub(1),
            NavAction::First => 0,
            NavAction::Last => usize::MAX,
        };
        self.go_to(target)
    }

    fn clamp(&self, page: usize) -> usize {
        page.min(self.page_count.saturating_sub(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(page_count: usize, start: usize) -> ReaderSession {
        ReaderSession::new(page_count, start, BookSettings::default())
    }

    #[test]
    fn start_page_is_clamped_to_the_book() {
        assert_eq!(session(10, 3).current_page(), 3);
        assert_eq!(session(10, 99).current_page(), 9);
        assert_eq!(session(0, 5).current_page(), 0);
    }

    #[test]
    fn navigation_stops_at_both_ends() {
        let mut session = session(3, 0);
        assert!(!session.navigate(NavAction::Previous));
        assert!(session.navigate(NavAction::Next));
        assert!(session.navigate(NavAction::Next));
        assert!(!session.navigate(NavAction::Next));
        assert_eq!(session.current_page(), 2);
        assert!(session.navigate(NavAction::First));
        assert_eq!(session.current_page(), 0);
        assert!(session.navigate(NavAction::Last));
        assert_eq!(session.current_page(), 2);
    }

    #[test]
    fn forward_side_follows_the_reading_direction() {
        assert_eq!(Side::Left.action(ReadingDirection::Rtl), NavAction::Next);
        assert_eq!(
            Side::Right.action(ReadingDirection::Rtl),
            NavAction::Previous
        );
        assert_eq!(Side::Right.action(ReadingDirection::Ltr), NavAction::Next);
        assert_eq!(
            Side::Left.action(ReadingDirection::Ltr),
            NavAction::Previous
        );
    }
}

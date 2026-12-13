//! Where pages go inside the viewport.

/// A size in viewport units or page pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Size {
    pub width: f32,
    pub height: f32,
}

impl Size {
    #[must_use]
    pub fn new(width: f32, height: f32) -> Self {
        Self { width, height }
    }

    #[must_use]
    pub fn is_landscape(self) -> bool {
        self.width > self.height
    }

    fn is_empty(self) -> bool {
        self.width <= 0.0 || self.height <= 0.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    #[must_use]
    pub fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

/// Where one page, or a vertical strip of it, is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub page: usize,
    /// The strip of the page that is shown, as fractions of its width: the
    /// whole page is `0.0..1.0`, its right half `0.5..1.0`.
    pub source_left: f32,
    pub source_right: f32,
    /// Where the strip goes in the viewport. It may extend past the viewport
    /// when the view is zoomed or panned.
    pub bounds: Rect,
}

/// Horizontal position of content narrower than its area.
#[derive(Debug, Clone, Copy)]
pub(super) enum Align {
    Start,
    Center,
    End,
}

/// The largest rectangle with the proportions of `content` that fits in `area`.
pub(super) fn contain(content: Size, area: Rect, align: Align) -> Option<Rect> {
    if content.is_empty() || area.width <= 0.0 || area.height <= 0.0 {
        return None;
    }
    let scale = (area.width / content.width).min(area.height / content.height);
    let (width, height) = (content.width * scale, content.height * scale);
    let slack = area.width - width;
    let x = match align {
        Align::Start => 0.0,
        Align::Center => slack / 2.0,
        Align::End => slack,
    };
    Some(Rect::new(
        area.x + x,
        area.y + (area.height - height) / 2.0,
        width,
        height,
    ))
}

/// How much wider than the viewport `content` is once scaled to its height.
pub(super) fn height_fit_overflow(content: Size, viewport: Size) -> f32 {
    if content.is_empty() || viewport.is_empty() {
        return 0.0;
    }
    (content.width * viewport.height / content.height - viewport.width).max(0.0)
}

/// `content` scaled to the viewport's height. When that makes it wider than
/// the viewport, `pan` picks the visible part: -1 shows its left edge, 1 its
/// right edge.
pub(super) fn fill_height(content: Size, viewport: Size, pan: f32) -> Option<Rect> {
    if content.is_empty() || viewport.is_empty() {
        return None;
    }
    let width = content.width * viewport.height / content.height;
    let overflow = width - viewport.width;
    let x = if overflow > 0.0 {
        -overflow * (pan + 1.0) / 2.0
    } else {
        -overflow / 2.0
    };
    Some(Rect::new(x, 0.0, width, viewport.height))
}

/// Scales `rect` about the center of the viewport and shifts it by `offset`.
pub(super) fn zoomed(rect: Rect, viewport: Size, zoom: f32, offset: (f32, f32)) -> Rect {
    let (center_x, center_y) = (viewport.width / 2.0, viewport.height / 2.0);
    Rect::new(
        center_x + (rect.x - center_x) * zoom + offset.0,
        center_y + (rect.y - center_y) * zoom + offset.1,
        rect.width * zoom,
        rect.height * zoom,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contain_fits_the_limiting_dimension() {
        let area = Rect::new(0.0, 0.0, 200.0, 100.0);
        let tall = contain(Size::new(50.0, 100.0), area, Align::Center);
        assert_eq!(tall, Some(Rect::new(75.0, 0.0, 50.0, 100.0)));
        let wide = contain(Size::new(400.0, 100.0), area, Align::Center);
        assert_eq!(wide, Some(Rect::new(0.0, 25.0, 200.0, 50.0)));
    }

    #[test]
    fn alignment_decides_which_side_the_slack_goes() {
        let area = Rect::new(100.0, 0.0, 200.0, 100.0);
        let page = Size::new(50.0, 100.0);
        assert_eq!(contain(page, area, Align::Start).map(|r| r.x), Some(100.0));
        assert_eq!(contain(page, area, Align::End).map(|r| r.x), Some(250.0));
    }

    #[test]
    fn height_fit_pans_between_the_edges_of_a_wide_page() {
        let viewport = Size::new(100.0, 100.0);
        let page = Size::new(300.0, 100.0);
        assert_eq!(height_fit_overflow(page, viewport), 200.0);
        assert_eq!(fill_height(page, viewport, -1.0).map(|r| r.x), Some(0.0));
        assert_eq!(fill_height(page, viewport, 1.0).map(|r| r.x), Some(-200.0));
        // A page narrower than the viewport is centered whatever the pan.
        let narrow = fill_height(Size::new(50.0, 100.0), viewport, 1.0);
        assert_eq!(narrow, Some(Rect::new(25.0, 0.0, 50.0, 100.0)));
    }

    #[test]
    fn zoom_scales_about_the_viewport_center() {
        let viewport = Size::new(200.0, 100.0);
        let rect = zoomed(
            Rect::new(50.0, 0.0, 100.0, 100.0),
            viewport,
            2.0,
            (10.0, -5.0),
        );
        assert_eq!(rect, Rect::new(10.0, -55.0, 200.0, 200.0));
    }
}

//! The vertical scrolling of the Windows settings windows (the client's, G-36, and the server's): the window is no taller
//! than the work area of the screen it opens on, so a page that is taller than the window scrolls. Everything is in pixels
//! of the window's client area; each app's `settings_window` moves the controls and drives the scroll bar from these
//! numbers.

/// How far a page is scrolled: `content` pixels of page shown through a window `page` pixels high, scrolled `pos` down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scroll {
    pub content: i32,
    pub page: i32,
    pub pos: i32,
}

impl Scroll {
    /// A page of `content` pixels in a window of `page` pixels, at `pos` (kept in range).
    pub fn new(content: i32, page: i32, pos: i32) -> Self {
        Self { content, page, pos }.clamped()
    }

    /// The largest position: the end of the page is at the bottom of the window.
    pub fn max_pos(&self) -> i32 {
        (self.content - self.page).max(0)
    }

    /// Whether the page is taller than the window (the scroll bar is needed).
    pub fn is_needed(&self) -> bool {
        self.content > self.page
    }

    pub fn clamped(mut self) -> Self {
        self.pos = self.pos.clamp(0, self.max_pos());
        self
    }

    pub fn scrolled_to(self, pos: i32) -> Self {
        Self { pos, ..self }.clamped()
    }

    pub fn scrolled_by(self, delta: i32) -> Self {
        self.scrolled_to(self.pos.saturating_add(delta))
    }

    /// The position at which the part of the page from `top` to `bottom` (in pixels from the top of the page) is in
    /// view, moving as little as possible; a part taller than the window shows its top.
    pub fn revealing(self, top: i32, bottom: i32) -> Self {
        if top < self.pos || bottom - top > self.page {
            self.scrolled_to(top)
        } else if bottom > self.pos + self.page {
            self.scrolled_to(bottom - self.page)
        } else {
            self
        }
    }
}

/// The height of a window that wants `wanted` pixels, on a screen whose work area is `work` pixels high.
pub fn fit_height(wanted: i32, work: i32) -> i32 {
    if work > 0 { wanted.min(work) } else { wanted }
}

/// The step of the mouse wheel: `lines` lines of `line` pixels for each notch of `delta` (120 is one notch).
pub fn wheel_pixels(delta: i32, lines: i32, line: i32) -> i32 {
    -(delta * lines * line) / 120
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_that_fits_does_not_scroll() {
        let scroll = Scroll::new(600, 800, 50);
        assert!(!scroll.is_needed());
        assert_eq!(scroll.pos, 0);
        assert_eq!(scroll.scrolled_by(100).pos, 0);
    }

    #[test]
    fn scrolling_stays_within_the_page() {
        let scroll = Scroll::new(1000, 400, 0);
        assert!(scroll.is_needed());
        assert_eq!(scroll.max_pos(), 600);
        assert_eq!(scroll.scrolled_by(250).pos, 250);
        assert_eq!(scroll.scrolled_by(10_000).pos, 600);
        assert_eq!(scroll.scrolled_by(-5).pos, 0);
        assert_eq!(scroll.scrolled_to(i32::MAX).pos, 600);
    }

    #[test]
    fn a_taller_window_pulls_the_page_back() {
        // The window grows while scrolled to the end: the position follows the new maximum.
        let scroll = Scroll::new(1000, 400, 600);
        let grown = Scroll::new(scroll.content, 700, scroll.pos);
        assert_eq!(grown.pos, 300);
        assert_eq!(Scroll::new(1000, 1200, grown.pos).pos, 0);
    }

    #[test]
    fn revealing_moves_as_little_as_possible() {
        let scroll = Scroll::new(1000, 400, 300);
        // Already in view.
        assert_eq!(scroll.revealing(320, 360), scroll);
        // Above the window: its top is brought to the top.
        assert_eq!(scroll.revealing(100, 140).pos, 100);
        // Below the window: its bottom is brought to the bottom.
        assert_eq!(scroll.revealing(680, 720).pos, 320);
        // Taller than the window: the top is shown.
        assert_eq!(scroll.revealing(500, 1000).pos, 500);
    }

    #[test]
    fn the_window_fits_the_work_area() {
        assert_eq!(fit_height(1100, 1032), 1032);
        assert_eq!(fit_height(700, 1032), 700);
        // An unknown work area changes nothing.
        assert_eq!(fit_height(700, 0), 700);
    }

    #[test]
    fn the_wheel_scrolls_down_when_turned_toward_the_user() {
        // A negative delta (wheel turned toward the user) scrolls the page down.
        assert_eq!(wheel_pixels(-120, 3, 16), 48);
        assert_eq!(wheel_pixels(120, 3, 16), -48);
        assert_eq!(wheel_pixels(-60, 3, 16), 24);
    }
}

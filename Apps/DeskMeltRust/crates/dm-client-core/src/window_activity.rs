//! How much of a window's stream this PC uses (`setStreamActivity`, protocol 24): the Windows client's windows are on screen
//! whenever they are visible, so a window is either watched (`Active`) or not at all (`Suspended`). The server holds back
//! the frames of a stream that is not watched and sends the latest picture at once when it is watched again, so a window
//! should be called hidden only when it certainly is; every doubt is `Active`. A window the Mac client's
//! `RemoteWindowController.activity(for:)` calls hidden is covered, on another Space, or minimized: the same things.

use dm_protocol::StreamActivity;

/// What is known about whether a window can be seen. Each flag is true only when it is known to be so.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Visibility {
    pub is_minimized: bool,
    /// On another virtual desktop (DWM cloaks the window).
    pub is_cloaked: bool,
    /// The user's session is locked.
    pub is_session_locked: bool,
    /// The monitors are off (the console display state).
    pub is_display_off: bool,
    /// Other windows cover all of it (see [`is_fully_covered`] and [`CoverTracker`]).
    pub is_covered: bool,
}

impl Visibility {
    pub fn activity(self) -> StreamActivity {
        if self.is_minimized || self.is_cloaked || self.is_session_locked || self.is_display_off || self.is_covered {
            StreamActivity::Suspended
        } else {
            StreamActivity::Active
        }
    }
}

/// A rectangle in screen pixels: `left`/`top` are inside, `right`/`bottom` are not (the Win32 `RECT`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self { left, top, right, bottom }
    }

    /// No pixel in it (or a negative size).
    pub fn is_empty(self) -> bool {
        self.right <= self.left || self.bottom <= self.top
    }

    /// What of `self` is left when `cover` is taken away: up to four rectangles (above, below, left and right of the cover),
    /// none that is empty.
    fn minus(self, cover: Rect) -> Vec<Rect> {
        let overlap = Rect::new(self.left.max(cover.left), self.top.max(cover.top), self.right.min(cover.right), self.bottom.min(cover.bottom));
        if overlap.is_empty() {
            return vec![self];
        }
        [
            Rect::new(self.left, self.top, self.right, overlap.top),
            Rect::new(self.left, overlap.bottom, self.right, self.bottom),
            Rect::new(self.left, overlap.top, overlap.left, overlap.bottom),
            Rect::new(overlap.right, overlap.top, self.right, overlap.bottom),
        ]
        .into_iter()
        .filter(|piece| !piece.is_empty())
        .collect()
    }
}

/// Whether `covers` (the windows above one, each known to hide what is behind it) hide every pixel of `window`. A window with
/// no area is never called covered: nothing is known about it.
pub fn is_fully_covered(window: Rect, covers: &[Rect]) -> bool {
    if window.is_empty() {
        return false;
    }
    let mut remaining = vec![window];
    for cover in covers {
        remaining = remaining.into_iter().flat_map(|piece| piece.minus(*cover)).collect();
        if remaining.is_empty() {
            return true;
        }
    }
    false
}

/// Keeps a window from being called covered for a moment: it has to be covered in `REQUIRED` looks in a row (a window being
/// dragged across, an app that redraws, the Alt+Tab list). It is called watched again at the first look that finds it
/// uncovered, because a picture that is late is worse than one that is not needed.
#[derive(Clone, Copy, Debug, Default)]
pub struct CoverTracker {
    covered_looks: u32,
}

impl CoverTracker {
    /// How many looks in a row (at the timer's pace) find it covered before it is called covered.
    pub const REQUIRED: u32 = 2;

    /// Takes one look; returns whether the window is to be called covered now.
    pub fn look(&mut self, is_covered: bool) -> bool {
        if is_covered {
            self.covered_looks = (self.covered_looks + 1).min(Self::REQUIRED);
        } else {
            self.covered_looks = 0;
        }
        self.covered_looks >= Self::REQUIRED
    }
}

/// The console display state in a `GUID_CONSOLE_DISPLAY_STATE` notification: 0 off, 1 on, 2 dimmed. Only "off" hides the
/// windows; a dimmed screen shows them.
pub fn is_display_off(state: u8) -> bool {
    state == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_nothing_is_known_against_is_watched() {
        assert_eq!(Visibility::default().activity(), StreamActivity::Active);
    }

    #[test]
    fn any_certain_reason_hides_it() {
        let reasons = [
            Visibility { is_minimized: true, ..Default::default() },
            Visibility { is_cloaked: true, ..Default::default() },
            Visibility { is_session_locked: true, ..Default::default() },
            Visibility { is_display_off: true, ..Default::default() },
            Visibility { is_covered: true, ..Default::default() },
        ];
        for visibility in reasons {
            assert_eq!(visibility.activity(), StreamActivity::Suspended, "{visibility:?}");
        }
    }

    #[test]
    fn only_a_screen_that_is_off_hides_the_windows() {
        assert!(is_display_off(0));
        assert!(!is_display_off(1));
        assert!(!is_display_off(2));
    }

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> Rect {
        Rect::new(left, top, right, bottom)
    }

    #[test]
    fn nothing_above_covers_nothing() {
        assert!(!is_fully_covered(rect(0, 0, 100, 100), &[]));
    }

    #[test]
    fn a_window_that_is_as_big_as_it_or_bigger_covers_it() {
        let window = rect(10, 10, 110, 90);
        assert!(is_fully_covered(window, &[rect(10, 10, 110, 90)]));
        assert!(is_fully_covered(window, &[rect(0, 0, 500, 500)]));
        assert!(is_fully_covered(window, &[rect(-50, 5, 111, 91)]));
    }

    #[test]
    fn one_missing_pixel_is_not_covered() {
        let window = rect(10, 10, 110, 90);
        assert!(!is_fully_covered(window, &[rect(11, 10, 110, 90)]), "a column at the left");
        assert!(!is_fully_covered(window, &[rect(10, 10, 109, 90)]), "a column at the right");
        assert!(!is_fully_covered(window, &[rect(10, 11, 110, 90)]), "a row at the top");
        assert!(!is_fully_covered(window, &[rect(10, 10, 110, 89)]), "a row at the bottom");
    }

    #[test]
    fn windows_side_by_side_cover_it_together_and_a_gap_does_not() {
        let window = rect(0, 0, 100, 100);
        assert!(is_fully_covered(window, &[rect(0, 0, 50, 100), rect(50, 0, 100, 100)]));
        assert!(!is_fully_covered(window, &[rect(0, 0, 50, 100), rect(51, 0, 100, 100)]), "a gap of one column");
        // Four tiles, one corner short.
        assert!(!is_fully_covered(window, &[rect(0, 0, 50, 50), rect(50, 0, 100, 50), rect(0, 50, 50, 100), rect(50, 50, 99, 100)]));
        assert!(is_fully_covered(window, &[rect(0, 0, 50, 50), rect(50, 0, 100, 50), rect(0, 50, 50, 100), rect(50, 50, 100, 100)]));
    }

    #[test]
    fn overlapping_windows_and_ones_that_only_touch_the_edge() {
        let window = rect(0, 0, 100, 100);
        // Two that overlap in the middle cover all of it; the order does not matter.
        assert!(is_fully_covered(window, &[rect(0, 0, 70, 100), rect(30, 0, 100, 100)]));
        assert!(is_fully_covered(window, &[rect(30, 0, 100, 100), rect(0, 0, 70, 100)]));
        // Windows outside it, or only touching its edge, cover nothing of it.
        assert!(!is_fully_covered(window, &[rect(100, 0, 200, 100), rect(-50, 0, 0, 100), rect(0, 100, 100, 200)]));
    }

    #[test]
    fn a_window_with_no_area_is_never_called_covered() {
        assert!(!is_fully_covered(rect(5, 5, 5, 50), &[rect(0, 0, 100, 100)]));
        assert!(!is_fully_covered(rect(5, 5, 4, 4), &[rect(0, 0, 100, 100)]));
    }

    #[test]
    fn a_cover_with_no_area_changes_nothing() {
        assert!(!is_fully_covered(rect(0, 0, 10, 10), &[rect(0, 0, 0, 10), rect(3, 3, 3, 3)]));
        assert!(is_fully_covered(rect(0, 0, 10, 10), &[rect(3, 3, 3, 3), rect(0, 0, 10, 10)]));
    }

    #[test]
    fn covered_only_after_two_looks_in_a_row_and_watched_at_the_first_look_that_finds_it_free() {
        let mut tracker = CoverTracker::default();
        assert!(!tracker.look(true), "the first look: not yet");
        assert!(tracker.look(true), "the second: covered");
        assert!(tracker.look(true));
        assert!(!tracker.look(false), "free at once");
        assert!(!tracker.look(true), "and counting again from one");
        assert!(!tracker.look(false));
        assert!(!tracker.look(true));
        assert!(tracker.look(true));
    }

    #[test]
    fn a_covered_window_is_not_watched() {
        assert_eq!(Visibility { is_covered: true, ..Default::default() }.activity(), StreamActivity::Suspended);
    }
}

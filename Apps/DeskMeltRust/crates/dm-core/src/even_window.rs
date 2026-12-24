//! Windows whose width or height is an odd number of pixels. The picture of a stream is even on both sides (NV12, 4:2:0:
//! `video_limit::fit_output_size`), so a window captured at its own size and 979 pixels wide is scaled to 978 and
//! looks soft; the SPS cannot crop a single pixel off either (4:2:0 crops in steps of 2, W-115). The Windows server
//! therefore makes such a window one pixel smaller once it has kept its size for a moment (`EvenWindow`), and asks for
//! even sizes when a client resizes a window (`even_request`). The Mac server needs none of this: a Retina window is
//! always an even number of pixels.

use crate::video_limit::VideoSizeLimit;

/// How long a window keeps its size before it is made even, in seconds: a window being dragged by its border, or
/// laying itself out, is left alone.
pub const SETTLE_SECONDS: f64 = 0.5;

/// Whether the stream's picture is the window at its own size: the capture is at the monitor's scale (`factor`, the
/// capture scale over the monitor's, is 1) and the client's decoder limit does not make it smaller. Only then does an
/// odd side cost a pixel of sharpness.
pub fn is_native(factor: f64, (width, height): (u32, u32), limit: Option<VideoSizeLimit>) -> bool {
    (factor - 1.0).abs() < 1e-6
        && limit.is_none_or(|limit| limit.limited_factor(factor, f64::from(width), f64::from(height)) >= factor)
}

/// A size a client asked a window to be (`resizeWindow`, in pixels), made even: one pixel smaller on an odd side.
pub fn even_request((width, height): (i32, i32)) -> (i32, i32) {
    let even = |value: i32| if value > 2 && value % 2 != 0 { value - 1 } else { value };
    (even(width), even(height))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Watching,
    /// The window was asked to be `to` instead of `from`; `grows` when that is the second try, one pixel larger.
    Asked { from: (u32, u32), to: (u32, u32), grows: bool },
    /// The window did not take the size (it has a size of its own, such as a console's grid of characters): it is
    /// never resized again by this stream.
    GaveUp,
}

/// The picture's size and the window's visible frame, as `EvenWindow::observe` was last given them.
type Seen = ((u32, u32), Option<(i32, i32)>);

/// Decides, for one stream, when its window is resized to an even size and to what. `observe` is called with the
/// window's picture size every now and then; a size it returns is what the window's picture should become.
#[derive(Clone, Debug)]
pub struct EvenWindow {
    /// The picture's size and the window's visible frame (pixels) at the last call: both must have kept still.
    seen: Option<Seen>,
    since: f64,
    phase: Phase,
}

impl Default for EvenWindow {
    fn default() -> Self {
        Self { seen: None, since: 0.0, phase: Phase::Watching }
    }
}

impl EvenWindow {
    /// `size`: the pixels of the window's picture now; `frame`: the size of the window's visible frame now (pixels), which
    /// the change is applied to; `now`: seconds on any steady clock; `can_resize`: the picture is the window at its own
    /// size (`is_native`) and the window is one the server may resize (resizable by hand, not maximized, minimized, full
    /// screen, snapped or being dragged). Returns the size the picture should become.
    ///
    /// The picture and the frame must both have kept still: the picture is the last frame captured, which can lag behind
    /// a window that was just resized (by the user, or by another stream of the same window), and the difference worked
    /// out from a stale picture would be applied to the new frame (review 2b84075..88e8c73, Codex R2).
    pub fn observe(&mut self, size: (u32, u32), frame: Option<(i32, i32)>, now: f64, can_resize: bool) -> Option<(u32, u32)> {
        if self.seen != Some((size, frame)) {
            self.seen = Some((size, frame));
            self.since = now;
        }
        let is_settled = now - self.since >= SETTLE_SECONDS;
        match self.phase {
            Phase::GaveUp => None,
            Phase::Asked { to, .. } if size == to => {
                // Taken: a later size of the user's is made even again (even one that comes within the settling time).
                self.phase = Phase::Watching;
                None
            }
            Phase::Asked { .. } if !is_settled => None,
            Phase::Asked { from, to, grows: false } if can_resize && took_part(size, from, to) => {
                // A side that was not taken, probably at the window's smallest size: one pixel larger there instead; a
                // side that was taken stays (review 2b84075..88e8c73, Codex R3).
                let side = |now: u32, from: u32, to: u32| if now == to { to } else { grown(from) };
                let next = (side(size.0, from.0, to.0), side(size.1, from.1, to.1));
                self.ask(size, next, true, now)
            }
            Phase::Asked { .. } => {
                self.phase = Phase::GaveUp;
                None
            }
            Phase::Watching if !can_resize || !is_settled || is_even(size) => None,
            Phase::Watching => {
                let to = (shrunk(size.0), shrunk(size.1));
                // A side of one pixel cannot be made smaller: nothing to ask (review 2b84075..88e8c73, agy R7).
                if to == size { None } else { self.ask(size, to, false, now) }
            }
        }
    }

    /// The size `observe` returned was not applied (`frame_for` found the frame changed): the window is watched again
    /// as it is now, instead of being taken for one that refused the size.
    pub fn not_applied(&mut self) {
        if matches!(self.phase, Phase::Asked { .. }) {
            self.phase = Phase::Watching;
        }
    }

    fn ask(&mut self, from: (u32, u32), to: (u32, u32), grows: bool, now: f64) -> Option<(u32, u32)> {
        self.phase = Phase::Asked { from, to, grows };
        self.since = now;
        Some(to)
    }
}

/// The visible frame to give the window so that its picture becomes `to`, right before it is applied: the frame
/// `observe` saw (`observed`) changed by as much as the picture is to change. `None` when the frame is not the observed
/// one any more (`current`): another stream of the same window or the user resized it since, and the change worked out
/// from the old frame would be made a second time (review 88e8c73..c31532d, Codex R8).
pub fn frame_for(picture: (u32, u32), to: (u32, u32), observed: (i32, i32), current: (i32, i32)) -> Option<(i32, i32)> {
    if current != observed {
        return None;
    }
    let change = |to: u32, from: u32| i64::from(to) - i64::from(from);
    let side = |frame: i32, to: u32, from: u32| i32::try_from(i64::from(frame) + change(to, from)).ok().filter(|side| *side > 0);
    Some((side(observed.0, to.0, picture.0)?, side(observed.1, to.1, picture.1)?))
}

/// Whether each side of `size` is still the one asked from or already the one asked for: the window took part of the
/// change or none of it, and is not at a size of its own.
fn took_part(size: (u32, u32), from: (u32, u32), to: (u32, u32)) -> bool {
    (size.0 == from.0 || size.0 == to.0) && (size.1 == from.1 || size.1 == to.1)
}

fn is_even((width, height): (u32, u32)) -> bool {
    width.is_multiple_of(2) && height.is_multiple_of(2)
}

fn shrunk(value: u32) -> u32 {
    if !value.is_multiple_of(2) && value > 1 { value - 1 } else { value }
}

fn grown(value: u32) -> u32 {
    if value.is_multiple_of(2) { value } else { value + 1 }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A call where the window's frame is as large as its picture (the picture is up to date).
    fn at(even: &mut EvenWindow, size: (u32, u32), now: f64, can_resize: bool) -> Option<(u32, u32)> {
        even.observe(size, Some((size.0 as i32, size.1 as i32)), now, can_resize)
    }

    #[test]
    fn an_odd_window_is_made_one_pixel_smaller_once_it_has_kept_its_size() {
        let mut even = EvenWindow::default();
        assert_eq!(at(&mut even, (979, 601), 0.0, true), None);
        assert_eq!(at(&mut even, (979, 601), 0.4, true), None);
        assert_eq!(at(&mut even, (979, 601), 0.5, true), Some((978, 600)));
        // Nothing more while the window takes the size, and nothing once it has it.
        assert_eq!(at(&mut even, (979, 601), 0.7, true), None);
        assert_eq!(at(&mut even, (978, 600), 0.8, true), None);
        assert_eq!(at(&mut even, (978, 600), 1.5, true), None);
        // The user makes it odd again later: made even again.
        assert_eq!(at(&mut even, (1001, 600), 3.0, true), None);
        assert_eq!(at(&mut even, (1001, 600), 3.5, true), Some((1000, 600)));
    }

    #[test]
    fn only_the_odd_side_changes_and_even_windows_stay() {
        let mut even = EvenWindow::default();
        assert_eq!(at(&mut even, (800, 601), 0.0, true), None);
        assert_eq!(at(&mut even, (800, 601), 1.0, true), Some((800, 600)));
        let mut even = EvenWindow::default();
        assert_eq!(at(&mut even, (800, 600), 0.0, true), None);
        assert_eq!(at(&mut even, (800, 600), 1.0, true), None);
    }

    #[test]
    fn a_window_that_keeps_changing_is_left_alone() {
        let mut even = EvenWindow::default();
        for step in 0..10 {
            let now = f64::from(step) * 0.3;
            assert_eq!(at(&mut even, (901 + 2 * step, 601), now, true), None);
        }
    }

    #[test]
    fn nothing_happens_while_the_window_may_not_be_resized() {
        let mut even = EvenWindow::default();
        assert_eq!(at(&mut even, (979, 601), 0.0, false), None);
        assert_eq!(at(&mut even, (979, 601), 2.0, false), None);
        // Restored from maximized, say: made even then.
        assert_eq!(at(&mut even, (979, 601), 2.5, true), Some((978, 600)));
    }

    #[test]
    fn a_window_at_its_smallest_size_is_made_one_pixel_larger() {
        let mut even = EvenWindow::default();
        assert_eq!(at(&mut even, (301, 201), 0.0, true), None);
        assert_eq!(at(&mut even, (301, 201), 1.0, true), Some((300, 200)));
        assert_eq!(at(&mut even, (301, 201), 1.5, true), Some((302, 202)));
        assert_eq!(at(&mut even, (302, 202), 2.0, true), None);
        assert_eq!(at(&mut even, (302, 202), 3.0, true), None);
    }

    #[test]
    fn a_window_that_keeps_a_size_of_its_own_is_never_resized_again() {
        // A console, which snaps to its grid of characters: neither smaller nor larger is taken.
        let mut even = EvenWindow::default();
        assert_eq!(at(&mut even, (979, 601), 0.0, true), None);
        assert_eq!(at(&mut even, (979, 601), 1.0, true), Some((978, 600)));
        assert_eq!(at(&mut even, (979, 601), 1.5, true), Some((980, 602)));
        assert_eq!(at(&mut even, (979, 601), 2.0, true), None);
        assert_eq!(at(&mut even, (979, 601), 9.0, true), None);
        // One that snaps to another odd size.
        let mut even = EvenWindow::default();
        assert_eq!(at(&mut even, (979, 601), 0.0, true), None);
        assert_eq!(at(&mut even, (979, 601), 1.0, true), Some((978, 600)));
        assert_eq!(at(&mut even, (971, 601), 1.2, true), None);
        assert_eq!(at(&mut even, (971, 601), 1.7, true), None);
        assert_eq!(at(&mut even, (963, 601), 5.0, true), None);
    }

    #[test]
    fn a_side_that_cannot_be_smaller_is_made_larger_and_the_other_side_kept() {
        // Codex R3: the height is at the window's smallest, the width is taken.
        let mut even = EvenWindow::default();
        assert_eq!(at(&mut even, (979, 601), 0.0, true), None);
        assert_eq!(at(&mut even, (979, 601), 0.5, true), Some((978, 600)));
        assert_eq!(at(&mut even, (978, 601), 0.7, true), None);
        assert_eq!(at(&mut even, (978, 601), 1.2, true), Some((978, 602)));
        assert_eq!(at(&mut even, (978, 602), 1.4, true), None);
        // Taken: a later size of the user's is made even again.
        assert_eq!(at(&mut even, (903, 600), 3.0, true), None);
        assert_eq!(at(&mut even, (903, 600), 3.5, true), Some((902, 600)));
    }

    #[test]
    fn a_size_of_the_user_right_after_one_that_was_taken_is_made_even_too() {
        // agy R13: the window took the size and the user changed it within the settling time.
        let mut even = EvenWindow::default();
        assert_eq!(at(&mut even, (979, 601), 0.0, true), None);
        assert_eq!(at(&mut even, (979, 601), 0.5, true), Some((978, 600)));
        assert_eq!(at(&mut even, (978, 600), 0.6, true), None);
        assert_eq!(at(&mut even, (1001, 600), 0.8, true), None);
        assert_eq!(at(&mut even, (1001, 600), 1.3, true), Some((1000, 600)));
    }

    #[test]
    fn nothing_is_asked_while_the_picture_lags_behind_the_window() {
        // Codex R2: the picture still says 979 while the window is 978 already (resized by the user or another stream).
        let mut even = EvenWindow::default();
        assert_eq!(even.observe((979, 601), Some((979, 601)), 0.0, true), None);
        assert_eq!(even.observe((979, 601), Some((978, 600)), 0.4, true), None);
        assert_eq!(even.observe((979, 601), Some((978, 600)), 0.8, true), None);
        // The picture catches up: nothing to do.
        assert_eq!(even.observe((978, 600), Some((978, 600)), 1.0, true), None);
        assert_eq!(even.observe((978, 600), Some((978, 600)), 2.0, true), None);
    }

    /// A window both of whose streams watch it: each observes, decides and applies through `frame_for` against the
    /// window's frame at that moment.
    struct Stream {
        even: EvenWindow,
        asked: Option<((u32, u32), (i32, i32))>,
    }

    impl Stream {
        fn new() -> Self {
            Self { even: EvenWindow::default(), asked: None }
        }

        /// What `make_even` does with the picture this stream has: observe, then keep what it decided.
        fn observe(&mut self, picture: (u32, u32), frame: (i32, i32), now: f64, can_resize: bool) {
            if let Some(to) = self.even.observe(picture, Some(frame), now, can_resize) {
                self.asked = Some((to, frame));
            }
        }

        /// Applies what it decided to `window` (the frame), as `window::resize_unless_changed` does.
        fn apply(&mut self, picture: (u32, u32), window: &mut (i32, i32)) {
            if let Some((to, observed)) = self.asked.take() {
                match frame_for(picture, to, observed, *window) {
                    Some(frame) => *window = frame,
                    None => self.even.not_applied(),
                }
            }
        }
    }

    #[test]
    fn two_streams_of_one_window_make_it_even_once() {
        // Codex R8 (review 88e8c73..c31532d): both streams decide at 979, one applies, then the other.
        let mut window = (979, 601);
        let (mut a, mut b) = (Stream::new(), Stream::new());
        for now in [0.0, 0.5] {
            a.observe((979, 601), window, now, true);
            b.observe((979, 601), window, now, true);
        }
        a.apply((979, 601), &mut window);
        assert_eq!(window, (978, 600));
        b.apply((979, 601), &mut window);
        assert_eq!(window, (978, 600));
        // Both pictures catch up: nothing more, however long they watch.
        for now in [0.6, 1.2, 2.0, 5.0] {
            a.observe((978, 600), window, now, true);
            b.observe((978, 600), window, now, true);
            a.apply((978, 600), &mut window);
            b.apply((978, 600), &mut window);
        }
        assert_eq!(window, (978, 600));
    }

    #[test]
    fn a_suspended_stream_with_an_old_picture_does_nothing() {
        // agy R13: the stream is suspended (a picture a second), so its picture still says 979 x 601 while another
        // stream made the window 978 x 600. The server passes `can_resize` false unless the stream is active.
        let mut window = (978, 600);
        let mut suspended = Stream::new();
        for step in 0..10 {
            suspended.observe((979, 601), window, f64::from(step) * 0.3, false);
            suspended.apply((979, 601), &mut window);
        }
        assert_eq!(window, (978, 600));
        // Active again, its picture catches up: still nothing.
        for step in 10..20 {
            suspended.observe((978, 600), window, f64::from(step) * 0.3, true);
            suspended.apply((978, 600), &mut window);
        }
        assert_eq!(window, (978, 600));
    }

    #[test]
    fn the_frame_is_changed_by_the_pictures_change() {
        // The frame may differ from the picture: only the difference is applied, to the frame that was observed.
        assert_eq!(frame_for((979, 601), (978, 600), (981, 603), (981, 603)), Some((980, 602)));
        assert_eq!(frame_for((301, 201), (302, 202), (301, 201), (301, 201)), Some((302, 202)));
        assert_eq!(frame_for((979, 601), (978, 600), (979, 601), (978, 600)), None);
        assert_eq!(frame_for((2, 601), (1, 600), (1, 601), (1, 601)), None);
    }

    #[test]
    fn a_size_not_applied_is_watched_again() {
        // The user resized the window between the decision and the change: not a window that refuses sizes.
        let mut even = EvenWindow::default();
        assert_eq!(at(&mut even, (979, 601), 0.0, true), None);
        assert_eq!(at(&mut even, (979, 601), 0.5, true), Some((978, 600)));
        even.not_applied();
        assert_eq!(at(&mut even, (1001, 601), 0.6, true), None);
        assert_eq!(at(&mut even, (1001, 601), 1.1, true), Some((1000, 600)));
    }

    #[test]
    fn a_side_of_one_pixel_is_left_alone() {
        // agy R7: a width of 1 cannot be made smaller, and asking for the same size again and again is nothing.
        let mut even = EvenWindow::default();
        assert_eq!(at(&mut even, (1, 600), 0.0, true), None);
        assert_eq!(at(&mut even, (1, 600), 1.0, true), None);
        assert_eq!(at(&mut even, (1, 600), 2.0, true), None);
    }

    #[test]
    fn native_means_the_monitor_scale_and_no_limit_that_binds() {
        let limit = VideoSizeLimit { width: 1920, height: 1088 };
        assert!(is_native(1.0, (979, 601), None));
        assert!(is_native(1.0, (979, 601), Some(limit)));
        assert!(!is_native(1.0, (2561, 1441), Some(limit)));
        assert!(!is_native(0.75, (979, 601), None));
        assert!(!is_native(1.0 / 1.5, (979, 601), None));
    }

    #[test]
    fn client_requests_are_even() {
        assert_eq!(even_request((979, 601)), (978, 600));
        assert_eq!(even_request((800, 600)), (800, 600));
        assert_eq!(even_request((1, 2)), (1, 2));
    }
}

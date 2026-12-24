//! A wheel or touchpad delta of Windows (`WM_MOUSEWHEEL`) as the scroll the server takes (`dm_protocol::Scroll`): the
//! Mac client sends a notched wheel as lines (`isContinuous` false) and a trackpad or a free-spinning wheel as pixels with
//! the phases of the gesture (`RemoteContentView.scrollWheel`).

/// `WHEEL_DELTA`: what one notch of a wheel reports.
pub const WHEEL_DELTA: i32 = 120;
/// The server's convention for continuous scrolling: a hundred points per notch's worth.
pub const POINTS_PER_NOTCH: f64 = 100.0;
/// What the system asks for when a notch should scroll by a page (`WHEEL_PAGESCROLL`, `u32::MAX`): taken as the default.
pub const DEFAULT_LINES_PER_NOTCH: i32 = 3;

/// The `CGScrollPhase` values the server puts on a scroll event.
pub const PHASE_NONE: i64 = 0;
pub const PHASE_BEGAN: i64 = 1;
pub const PHASE_CHANGED: i64 = 2;
pub const PHASE_ENDED: i64 = 4;

/// What one wheel message is for the server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WheelScroll {
    /// Lines when not `is_continuous`, points when it is; positive is up (and left).
    pub amount: i32,
    pub is_continuous: bool,
}

/// A wheel message's `delta` (the high word of `wParam`, signed): a multiple of 120 is a notched wheel and scrolls by
/// `lines_per_notch` lines for each notch; anything else comes from a touchpad or a wheel that reports finer steps and
/// scrolls by points. `None` when it amounts to nothing.
pub fn wheel_scroll(delta: i16, lines_per_notch: i32) -> Option<WheelScroll> {
    let delta = i32::from(delta);
    let scroll = if delta % WHEEL_DELTA == 0 {
        WheelScroll { amount: delta / WHEEL_DELTA * lines_per_notch.max(1), is_continuous: false }
    } else {
        WheelScroll { amount: (f64::from(delta) / f64::from(WHEEL_DELTA) * POINTS_PER_NOTCH).round() as i32, is_continuous: true }
    };
    (scroll.amount != 0).then_some(scroll)
}

/// Lines for a notched wheel turned by `notches`, positive towards the user (Android's `scrollDelta`, content moving up):
/// the server's lines are positive for up and left, so the sign flips; each notch is `DEFAULT_LINES_PER_NOTCH` lines, as
/// the desktop clients send. A fraction of a notch rounds to the nearest line (0 sends nothing).
pub fn lines_for_notches(notches: f32) -> i32 {
    (-f64::from(notches) * f64::from(DEFAULT_LINES_PER_NOTCH)).round() as i32
}

/// The phase for a continuous scroll message: the first of a gesture begins it, the rest change it.
pub fn continuous_phase(is_in_progress: bool) -> i64 {
    if is_in_progress { PHASE_CHANGED } else { PHASE_BEGAN }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notched_wheel_scrolls_lines_and_a_fine_one_points() {
        assert_eq!(wheel_scroll(120, 3), Some(WheelScroll { amount: 3, is_continuous: false }));
        assert_eq!(wheel_scroll(-240, 3), Some(WheelScroll { amount: -6, is_continuous: false }));
        assert_eq!(wheel_scroll(30, 3), Some(WheelScroll { amount: 25, is_continuous: true }));
        assert_eq!(wheel_scroll(-60, 3), Some(WheelScroll { amount: -50, is_continuous: true }));
        assert_eq!(wheel_scroll(0, 3), None);
        // The smallest step of a touchpad is still a point.
        assert_eq!(wheel_scroll(1, 3), Some(WheelScroll { amount: 1, is_continuous: true }));
    }

    #[test]
    fn notches_towards_the_user_are_lines_down() {
        assert_eq!(lines_for_notches(1.0), -3);
        assert_eq!(lines_for_notches(-2.0), 6);
        assert_eq!(lines_for_notches(0.0), 0);
        assert_eq!(lines_for_notches(0.1), 0);
        assert_eq!(lines_for_notches(0.5), -2);
    }

    #[test]
    fn the_first_continuous_message_begins_the_gesture() {
        assert_eq!(continuous_phase(false), PHASE_BEGAN);
        assert_eq!(continuous_phase(true), PHASE_CHANGED);
    }
}

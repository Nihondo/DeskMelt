//! `DMInput/TouchMode.swift`, `PointerModel.swift` and `ScrollMomentum.swift`: what a finger does to a remote window,
//! without the screen: the touch modes, the cursor of the trackpad mode, the glide after a scroll and the count of
//! clicks. The Android client is the first user (A-09); the unit tests are the Swift ones' counterparts.

use dm_protocol::NormalizedPoint;
use serde::{Deserialize, Serialize};

/// How a finger points at a remote window (iPad, iPhone, Android): where it is, or with a cursor. Saved in the settings
/// under the iPad's raw values (`oneFingerScroll`, `trackpad`), so that the three clients share the file's meaning.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TouchMode {
    /// The finger points where it touches: a tap clicks there, one finger scrolls (as in a phone app), a long press then a
    /// move drags and lifting without moving right-clicks. Two fingers move the zoomed-in view.
    #[default]
    #[serde(rename = "oneFingerScroll")]
    Touch,
    /// The screen is a trackpad that moves a cursor; two fingers scroll.
    #[serde(rename = "trackpad")]
    Trackpad,
}

/// Counts clicks the way macOS does: a click soon after the previous one, close to it, continues the sequence (double
/// click, triple click). Taps come one at a time, so the count is made here.
// parity: P-touch-pointer
#[derive(Clone, Copy, Debug, Default)]
pub struct ClickSequence {
    last: Option<(f64, f64, f64, u32)>,
}

impl ClickSequence {
    /// Seconds.
    pub const INTERVAL: f64 = 0.4;
    /// In points of the view the taps happen in.
    pub const DISTANCE: f64 = 10.0;

    pub fn new() -> Self {
        Self::default()
    }

    /// The click count of a click at (`x`, `y`) at `time` (seconds, any monotonic clock).
    pub fn click(&mut self, x: f64, y: f64, time: f64) -> u32 {
        let mut count = 1;
        if let Some((last_x, last_y, last_time, last_count)) = self.last
            && time - last_time <= Self::INTERVAL
            && (x - last_x).hypot(y - last_y) <= Self::DISTANCE
        {
            count = last_count + 1;
        }
        self.last = Some((x, y, time, count));
        count
    }
}

/// The cursor of the trackpad touch mode: the screen is a trackpad, finger movement moves the cursor relative to where
/// it is, faster movement goes further.
// parity: P-touch-pointer
#[derive(Clone, Debug, PartialEq)]
pub struct VirtualCursor {
    pub position: NormalizedPoint,
    /// Where else the cursor may go: the dialogs over the window, in shares of its video (so possibly outside 0…1), which
    /// can reach outside the window (I-63 / A-68).
    areas: Vec<CursorArea>,
}

/// A place the trackpad cursor may go besides the window's video, in shares of the video.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CursorArea {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Default for VirtualCursor {
    fn default() -> Self {
        Self { position: NormalizedPoint { x: 0.5, y: 0.5 }, areas: Vec::new() }
    }
}

impl VirtualCursor {
    /// Moves by a finger movement of `dx`, `dy` points over a video of `width` × `height` points, staying on the video or
    /// a dialog.
    pub fn move_by(&mut self, dx: f64, dy: f64, width: f64, height: f64) {
        if !(width > 0.0 && height > 0.0) {
            return;
        }
        let gain = Self::gain(dx.hypot(dy));
        self.position = self.kept(NormalizedPoint { x: self.position.x + dx * gain / width, y: self.position.y + dy * gain / height }, self.position);
    }

    /// Moves by a share of the video without the speed-up (the view scrolled under the cursor), staying on the video or a
    /// dialog.
    pub fn translate(&mut self, dx: f64, dy: f64) {
        self.position = self.kept(NormalizedPoint { x: self.position.x + dx, y: self.position.y + dy }, self.position);
    }

    /// The dialogs the cursor may go over besides the video (empty ones are left out); a cursor over one that went is
    /// brought back to the nearest place it may be.
    pub fn set_areas(&mut self, areas: Vec<CursorArea>) {
        self.areas = areas;
        self.position = self.kept(self.position, self.position);
    }

    pub fn areas(&self) -> &[CursorArea] {
        &self.areas
    }

    /// `point`, reached from `previous`, where it may be: as it is on the video or a dialog; otherwise held at the edge of
    /// the place it was on, like a mouse at the edge of a screen (the nearest point of such places, the video first when
    /// two are as near), or, when it was on none (a dialog went), at the nearest point of all of them.
    fn kept(&self, point: NormalizedPoint, previous: NormalizedPoint) -> NormalizedPoint {
        let video = CursorArea { x: 0.0, y: 0.0, width: 1.0, height: 1.0 };
        let places: Vec<&CursorArea> =
            std::iter::once(&video).chain(self.areas.iter().filter(|area| area.width > 0.0 && area.height > 0.0)).collect();
        let contains = |place: &CursorArea, p: NormalizedPoint| {
            p.x >= place.x && p.x <= place.x + place.width && p.y >= place.y && p.y <= place.y + place.height
        };
        if places.iter().any(|place| contains(place, point)) {
            return point;
        }
        let was_on: Vec<&CursorArea> = places.iter().copied().filter(|place| contains(place, previous)).collect();
        let mut nearest = point;
        let mut nearest_distance = f64::INFINITY;
        for place in if was_on.is_empty() { &places } else { &was_on } {
            let held = NormalizedPoint {
                x: point.x.max(place.x).min(place.x + place.width),
                y: point.y.max(place.y).min(place.y + place.height),
            };
            let distance = (held.x - point.x).powi(2) + (held.y - point.y).powi(2);
            if distance < nearest_distance {
                nearest = held;
                nearest_distance = distance;
            }
        }
        nearest
    }

    /// Slow movements are 1:1 for precision; fast ones up to 2.5 times as far.
    fn gain(distance: f64) -> f64 {
        1.0 + (distance / 20.0).min(1.5)
    }
}

/// The glide after a finger lets go of a scroll, as the Mac's trackpad makes it: the speed of the lift-off dies away
/// exponentially. The client sends it as momentum events (`Scroll::momentum_phase`), since the server only replays what
/// it is given.
// parity: P-touch-pointer
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollMomentum {
    vx: f64,
    vy: f64,
}

impl ScrollMomentum {
    /// Lift-off speeds below this (points per second) stop at once.
    pub const MINIMUM_START_SPEED: f64 = 150.0;
    /// The glide ends when it has slowed to this (points per second).
    pub const END_SPEED: f64 = 10.0;
    /// Fraction of the speed left after one millisecond (`UIScrollView.DecelerationRate.normal`).
    pub const DECELERATION_PER_MILLISECOND: f64 = 0.998;

    /// The lift-off speed in points per second; `None` when it is too slow to glide.
    pub fn new(vx: f64, vy: f64) -> Option<Self> {
        (vx.hypot(vy) >= Self::MINIMUM_START_SPEED).then_some(Self { vx, vy })
    }

    pub fn is_finished(&self) -> bool {
        self.vx.hypot(self.vy) < Self::END_SPEED
    }

    /// Moves on by `elapsed` seconds and returns how far the content went meanwhile, in points.
    pub fn step(&mut self, elapsed: f64) -> (f64, f64) {
        if !(elapsed > 0.0) {
            return (0.0, 0.0);
        }
        // Speed v(t) = v0 * k^(1000 t); the distance is its integral over the step.
        let rate = Self::DECELERATION_PER_MILLISECOND.ln() * 1000.0;
        let decay = (rate * elapsed).exp();
        let factor = (decay - 1.0) / rate;
        let distance = (self.vx * factor, self.vy * factor);
        self.vx *= decay;
        self.vy *= decay;
        distance
    }
}

/// How many points of the remote window one point of the video shown on the canvas is: 1 when either size is not known
/// yet. A video shown at 0.5x has 2: the content then follows the finger instead of lagging behind it.
pub fn remote_points_per_view_point(remote_width: f64, displayed_width: f64) -> f64 {
    if remote_width >= 1.0 && displayed_width >= 1.0 { remote_width / displayed_width } else { 1.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cases of `Tests/Fixtures/input/touch-pointer.json`, run by the Swift `TouchPointerFixtureTests` too.
    #[test]
    fn shared_cases() {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/input/touch-pointer.json");
        let fixture: serde_json::Value = serde_json::from_str(text).unwrap();
        let numbers = |value: &serde_json::Value| -> Vec<f64> { value.as_array().unwrap().iter().map(|n| n.as_f64().unwrap()).collect() };
        let close = |a: f64, b: f64| (a - b).abs() < 1e-9;
        for case in fixture["clicks"].as_array().unwrap() {
            let mut sequence = ClickSequence::new();
            let counts: Vec<u64> = case["taps"].as_array().unwrap().iter()
                .map(|tap| { let t = numbers(tap); u64::from(sequence.click(t[0], t[1], t[2])) }).collect();
            assert_eq!(counts, serde_json::from_value::<Vec<u64>>(case["expected"].clone()).unwrap(), "{}", case["name"]);
        }
        for case in fixture["cursor"].as_array().unwrap() {
            let mut cursor = VirtualCursor::default();
            assert_eq!(case["ops"].as_array().unwrap().len(), case["expected"].as_array().unwrap().len(), "{}: one expectation per op", case["name"]);
            for (op, want) in case["ops"].as_array().unwrap().iter().zip(case["expected"].as_array().unwrap()) {
                if let Some(m) = op.get("move") {
                    let m = numbers(m);
                    cursor.move_by(m[0], m[1], m[2], m[3]);
                } else if let Some(t) = op.get("translate") {
                    let t = numbers(t);
                    cursor.translate(t[0], t[1]);
                } else if let Some(a) = op.get("areas") {
                    let a = numbers(a);
                    assert_eq!(a.len() % 4, 0, "{}: four numbers per area", case["name"]);
                    cursor.set_areas(a.chunks(4).map(|r| CursorArea { x: r[0], y: r[1], width: r[2], height: r[3] }).collect());
                } else {
                    panic!("{}: unknown op {op}", case["name"]);
                }
                let want = numbers(want);
                assert!(close(cursor.position.x, want[0]) && close(cursor.position.y, want[1]), "{}: {:?} vs {want:?}", case["name"], cursor.position);
            }
        }
        for case in fixture["glide"].as_array().unwrap() {
            let v = numbers(&case["velocity"]);
            let glide = ScrollMomentum::new(v[0], v[1]);
            let Some(expected) = case["expected"].as_array() else {
                assert!(glide.is_none(), "{}", case["name"]);
                continue;
            };
            let mut glide = glide.unwrap();
            assert_eq!(numbers(&case["steps"]).len(), expected.len(), "{}: one expectation per step", case["name"]);
            for (elapsed, want) in numbers(&case["steps"]).into_iter().zip(expected) {
                let (dx, dy) = glide.step(elapsed);
                let d = numbers(&want["distance"]);
                assert!(close(dx, d[0]) && close(dy, d[1]), "{}: {dx} {dy} vs {d:?}", case["name"]);
                assert_eq!(glide.is_finished(), want["finished"].as_bool().unwrap(), "{}", case["name"]);
            }
        }
    }

    #[test]
    fn clicks_in_quick_succession_close_together_count_up() {
        let mut clicks = ClickSequence::new();
        assert_eq!(clicks.click(100.0, 100.0, 1.0), 1);
        assert_eq!(clicks.click(104.0, 103.0, 1.3), 2);
        assert_eq!(clicks.click(104.0, 103.0, 1.6), 3);
    }

    #[test]
    fn a_slow_or_distant_click_starts_over() {
        let mut clicks = ClickSequence::new();
        assert_eq!(clicks.click(100.0, 100.0, 1.0), 1);
        assert_eq!(clicks.click(100.0, 100.0, 1.5), 1); // 0.5 s later
        assert_eq!(clicks.click(130.0, 100.0, 1.7), 1); // 30 pt away
    }

    #[test]
    fn the_cursor_starts_in_the_middle_and_stays_on_the_video() {
        let mut cursor = VirtualCursor::default();
        assert_eq!(cursor.position, NormalizedPoint { x: 0.5, y: 0.5 });
        cursor.move_by(-10_000.0, 10_000.0, 800.0, 600.0);
        assert_eq!(cursor.position, NormalizedPoint { x: 0.0, y: 1.0 });
    }

    #[test]
    fn slow_movement_is_one_to_one_and_fast_movement_goes_up_to_two_and_a_half_times_as_far() {
        let mut slow = VirtualCursor::default();
        slow.move_by(2.0, 0.0, 400.0, 400.0);
        assert!((slow.position.x - (0.5 + 2.0 * 1.1 / 400.0)).abs() < 1e-9);
        let mut fast = VirtualCursor::default();
        fast.move_by(40.0, 0.0, 400.0, 400.0);
        assert!((fast.position.x - (0.5 + 40.0 * 2.5 / 400.0)).abs() < 1e-9);
    }

    #[test]
    fn a_video_without_size_does_not_move_the_cursor() {
        let mut cursor = VirtualCursor::default();
        cursor.move_by(10.0, 10.0, 0.0, 100.0);
        assert_eq!(cursor, VirtualCursor::default());
    }

    #[test]
    fn translate_moves_by_a_share_without_the_speed_up() {
        let mut cursor = VirtualCursor::default();
        cursor.translate(0.25, -0.75);
        assert_eq!(cursor.position, NormalizedPoint { x: 0.75, y: 0.0 });
    }

    #[test]
    fn a_slow_lift_off_does_not_glide() {
        assert!(ScrollMomentum::new(100.0, 0.0).is_none());
        assert!(ScrollMomentum::new(150.0, 0.0).is_some());
    }

    #[test]
    fn the_glide_slows_down_and_ends() {
        let mut glide = ScrollMomentum::new(0.0, 1200.0).expect("fast enough");
        let (_, first) = glide.step(0.016);
        let (_, second) = glide.step(0.016);
        assert!(first > second && second > 0.0);
        let mut total = first + second;
        let mut steps = 0;
        while !glide.is_finished() && steps < 2000 {
            total += glide.step(0.016).1;
            steps += 1;
        }
        assert!(glide.is_finished());
        // The whole glide is the integral of the exponential: v0 / (-ln k * 1000) = 1200 / 2.0 = 600 pt, less what is left.
        assert!(total > 550.0 && total < 600.0, "glided {total}");
    }

    #[test]
    fn a_step_of_no_time_moves_nothing() {
        let mut glide = ScrollMomentum::new(500.0, 0.0).expect("fast enough");
        assert_eq!(glide.step(0.0), (0.0, 0.0));
        assert_eq!(glide.step(-1.0), (0.0, 0.0));
    }

    #[test]
    fn scroll_scale_is_remote_over_displayed() {
        assert_eq!(remote_points_per_view_point(1000.0, 500.0), 2.0);
        assert_eq!(remote_points_per_view_point(0.0, 500.0), 1.0);
        assert_eq!(remote_points_per_view_point(1000.0, 0.5), 1.0);
    }
}

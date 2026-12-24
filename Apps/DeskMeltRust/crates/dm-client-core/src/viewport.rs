//! The part of a remote window's video that the stage shows (A-10; iOS's `RemoteCanvasView` zoom and pan,
//! `DMClient/ViewportNavigator.swift`, `KeyboardViewport.swift` and `EdgeAutoScroll.swift`), without the screen: sizes in
//! the stage's points (dp), the video's frame in the stage's coordinates.
//!
//! In fit mode the video is the whole window in its own aspect ratio, as large as the stage lets it be. In keep mode it
//! has the remote window's size in points, scaled to fit. Either can then be zoomed by pinching (at most
//! [`MAXIMUM_ZOOM`] times; in fit mode times the size that shows the whole window).
//! The software keyboard covers the bottom of the stage (`obscured_bottom`): the stage keeps its size and the video moves
//! up (`keyboard_shift`) so that what is being typed into stays above it. While some of the video is out of sight, a small
//! map ([`ViewportNavigator`]) moves the visible part.

use dm_protocol::{NormalizedPoint, Size};

/// A rectangle in the stage's points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frame {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

impl Frame {
    pub const fn new(left: f64, top: f64, width: f64, height: f64) -> Self {
        Self { left, top, width, height }
    }

    pub fn right(&self) -> f64 {
        self.left + self.width
    }

    pub fn bottom(&self) -> f64 {
        self.top + self.height
    }

    pub fn offset_by(&self, dx: f64, dy: f64) -> Self {
        Self::new(self.left + dx, self.top + dy, self.width, self.height)
    }

    /// `None` when they do not overlap.
    pub fn intersection(&self, other: &Self) -> Option<Self> {
        let left = self.left.max(other.left);
        let top = self.top.max(other.top);
        let right = self.right().min(other.right());
        let bottom = self.bottom().min(other.bottom());
        (right > left && bottom > top).then(|| Self::new(left, top, right - left, bottom - top))
    }

    fn inset_by(&self, d: f64) -> Self {
        Self::new(self.left + d, self.top + d, self.width - 2.0 * d, self.height - 2.0 * d)
    }

    fn contains(&self, other: &Self) -> bool {
        other.left >= self.left && other.top >= self.top && other.right() <= self.right() && other.bottom() <= self.bottom()
    }
}

/// How the window's size and the stage's relate. Saved in the settings as `fit` and `keep` (the iPad's `windowSizeMode`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SizeMode {
    /// The remote window is resized to the stage (or, where it cannot be, shown whole in its own aspect ratio).
    #[default]
    Fit,
    /// The remote window keeps its size; the video is scaled to fit and can be zoomed.
    Keep,
}

/// The most the video can be zoomed in keep mode.
pub const MAXIMUM_ZOOM: f64 = 4.0;

/// A small map of a remote window's video and the part of it that is visible, shown while some of the video is outside
/// the visible area (zoomed in, or behind the software keyboard). Dragging on it moves the visible area.
// parity: P-viewport
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewportNavigator {
    /// Size of the map; it has the video's aspect ratio unless a side would be shorter than the minimum.
    pub width: f64,
    pub height: f64,
    /// The visible part of the video, in the map's coordinates.
    pub visible: Frame,
    /// Map points per stage point, horizontally and vertically.
    scale: (f64, f64),
}

impl ViewportNavigator {
    /// The video counts as visible when it is no more than this far outside the visible area (points).
    const TOLERANCE: f64 = 0.5;

    /// `None` while all of the video is visible, or when there is nothing to show.
    pub fn new(video: Frame, visible_area: Frame, maximum_side: f64, minimum_side: f64) -> Option<Self> {
        if !(video.width > 0.0 && video.height > 0.0 && maximum_side > 0.0)
            || visible_area.inset_by(-Self::TOLERANCE).contains(&video)
        {
            return None;
        }
        let visible = visible_area.intersection(&video)?;
        let uniform = maximum_side / video.width.max(video.height);
        let floor = minimum_side.min(maximum_side);
        let (width, height) = ((video.width * uniform).max(floor), (video.height * uniform).max(floor));
        let scale = (width / video.width, height / video.height);
        Some(Self {
            width,
            height,
            scale,
            visible: Frame::new(
                (visible.left - video.left) * scale.0,
                (visible.top - video.top) * scale.1,
                visible.width * scale.0,
                visible.height * scale.1,
            ),
        })
    }

    /// How far to move the visible area, in stage points, for a drag of (`dx`, `dy`) on the map. The video does not move
    /// with the finger: the frame does, so dragging down shows what is further down.
    pub fn canvas_translation(&self, dx: f64, dy: f64) -> (f64, f64) {
        (dx / self.scale.0, dy / self.scale.1)
    }

    /// How far to move the visible area, in stage points, to centre it on (`x`, `y`) of the map.
    pub fn translation_centering(&self, x: f64, y: f64) -> (f64, f64) {
        self.canvas_translation(x - (self.visible.left + self.visible.width / 2.0), y - (self.visible.top + self.visible.height / 2.0))
    }
}

/// How far a remote window's video moves up while the software keyboard covers the bottom of its stage.
pub mod keyboard {
    use super::Frame;

    /// The most the video can move up: until its bottom reaches the bottom of the visible area.
    // parity: P-viewport
    pub fn maximum_shift(video: Frame, visible_height: f64) -> f64 {
        (video.bottom() - visible_height).max(0.0)
    }

    /// The shift that keeps `focus` visible. `video` and `focus` are in stage coordinates without the shift, whose visible
    /// part reaches from 0 to `visible_height`. The current shift stays while the focus is at least `margin` inside the
    /// visible area (or as far inside as the area allows), so that the video does not move under the fingers; otherwise
    /// the focus moves to the middle of the visible area.
    pub fn shift(current: f64, video: Frame, visible_height: f64, focus: Option<Frame>, margin: f64) -> f64 {
        let maximum = maximum_shift(video, visible_height);
        let current = current.clamp(0.0, maximum);
        let Some(focus) = focus.filter(|_| visible_height > 0.0) else { return current };
        let margin = margin.min(visible_height / 4.0);
        let (top, bottom) = (focus.top - current, focus.bottom() - current);
        if top >= margin && bottom <= visible_height - margin {
            return current;
        }
        (focus.top + focus.height / 2.0 - visible_height / 2.0).clamp(0.0, maximum)
    }
}

/// How fast the visible part of a zoomed-in video moves while the trackpad cursor is near the edge of the visible area
/// (I-35).
pub mod edge_scroll {
    use super::Frame;

    /// Width of the band along each side in which the cursor makes the view scroll (stage points).
    pub const DEFAULT_EDGE: f64 = 44.0;
    /// The speed with the cursor on the very edge (stage points per second).
    pub const MAXIMUM_SPEED: f64 = 1200.0;
    /// The band is never wider than this share of the shorter side, so a small stage keeps room in its middle.
    const LARGEST_EDGE_SHARE: f64 = 0.15;
    /// The video counts as reaching the visible area's side when it is no more than this far beyond it (points).
    const TOLERANCE: f64 = 0.5;

    /// The speed at which the visible area should move: positive shows what lies further right / down. An axis is zero
    /// while the cursor is outside the band, and where the video already reaches the visible area's side.
    // parity: P-viewport
    pub fn velocity(cursor: (f64, f64), visible_area: Frame, video: Frame) -> (f64, f64) {
        if !(visible_area.width > 0.0 && visible_area.height > 0.0 && video.width > 0.0 && video.height > 0.0) {
            return (0.0, 0.0);
        }
        let edge = DEFAULT_EDGE.min(LARGEST_EDGE_SHARE * visible_area.width.min(visible_area.height));
        if edge <= 0.0 {
            return (0.0, 0.0);
        }
        (
            speed(cursor.0, (visible_area.left, visible_area.right()), (video.left, video.right()), edge),
            speed(cursor.1, (visible_area.top, visible_area.bottom()), (video.top, video.bottom()), edge),
        )
    }

    fn speed(cursor: f64, visible: (f64, f64), video: (f64, f64), edge: f64) -> f64 {
        // How far into each band the cursor is, 0 outside it and 1 on or beyond the side; squared, so that the speed
        // rises gently and a cursor that merely passes the band does not make the view jump.
        let before = ((visible.0 + edge - cursor) / edge).clamp(0.0, 1.0);
        let after = ((cursor - (visible.1 - edge)) / edge).clamp(0.0, 1.0);
        if before > 0.0 && video.0 < visible.0 - TOLERANCE {
            return -MAXIMUM_SPEED * before * before;
        }
        if after > 0.0 && video.1 > visible.1 + TOLERANCE {
            return MAXIMUM_SPEED * after * after;
        }
        0.0
    }
}

fn clamp_offset(offset: f64, content: f64, visible: f64) -> f64 {
    if content <= visible { -(visible - content) / 2.0 } else { offset.clamp(0.0, content - visible) }
}

/// The video's frame in the stage, for a fit or a keep mode, a zoom, a pan and a keyboard.
#[derive(Clone, Debug)]
pub struct Viewport {
    mode: SizeMode,
    canvas: Size,
    remote: Size,
    zoom: f64,
    /// The zoom that shows the whole window (never above 1).
    minimum_zoom: f64,
    /// Top-left corner of the visible part of the zoomed video; negative while the video is smaller than the stage.
    offset: (f64, f64),
    /// Stage and remote size the zoom range was set for: the zoom is only adjusted when one of them changes, or it would
    /// snap back to showing the whole window.
    range_sizes: Option<(Size, Size)>,
    /// Zoom at the start of the pinch, and the point of the video (in remote points) under the fingers.
    pinch_start: Option<(f64, (f64, f64))>,
    keyboard_shift: f64,
    obscured_bottom: f64,
    pan_start: Option<((f64, f64), f64)>,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            mode: SizeMode::Fit,
            canvas: Size::new(0.0, 0.0),
            remote: Size::new(0.0, 0.0),
            zoom: 1.0,
            minimum_zoom: 1.0,
            offset: (0.0, 0.0),
            range_sizes: None,
            pinch_start: None,
            keyboard_shift: 0.0,
            obscured_bottom: 0.0,
            pan_start: None,
        }
    }
}

impl Viewport {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn zoom(&self) -> f64 {
        self.zoom
    }

    pub fn keyboard_shift(&self) -> f64 {
        self.keyboard_shift
    }

    pub fn mode(&self) -> SizeMode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: SizeMode) {
        if mode != self.mode {
            self.mode = mode;
            self.range_sizes = None;
            self.pinch_start = None;
            self.layout();
        }
    }

    /// The stage's and the remote window's sizes (both in points): lays the video out again when one changed.
    pub fn set_sizes(&mut self, canvas: Size, remote: Size) {
        self.canvas = canvas;
        self.remote = remote;
        self.layout();
    }

    /// The part of the stage that the keyboard and the text bar do not cover.
    pub fn visible_area(&self) -> Frame {
        Frame::new(0.0, 0.0, self.canvas.width, (self.canvas.height - self.obscured_bottom).max(1.0))
    }

    fn has_sizes(&self) -> bool {
        self.remote.width >= 1.0 && self.remote.height >= 1.0 && self.canvas.width >= 1.0 && self.canvas.height >= 1.0
    }

    /// The size the video has at zoom 1: the remote window's in keep mode, the window scaled to the stage in fit mode.
    fn base_size(&self) -> Size {
        match self.mode {
            SizeMode::Keep => self.remote,
            SizeMode::Fit => {
                let scale = (self.canvas.width / self.remote.width).min(self.canvas.height / self.remote.height);
                Size::new(self.remote.width * scale, self.remote.height * scale)
            }
        }
    }

    fn layout(&mut self) {
        if !self.has_sizes() {
            return;
        }
        if self.range_sizes == Some((self.canvas, self.remote)) {
            return;
        }
        let was_showing_all = self.range_sizes.is_none() || self.zoom <= self.minimum_zoom + 0.001;
        self.range_sizes = Some((self.canvas, self.remote));
        self.minimum_zoom = match self.mode {
            SizeMode::Keep => (self.canvas.width / self.remote.width).min(self.canvas.height / self.remote.height).min(1.0),
            // Zoom 1 is the whole window, as large as the stage lets it be.
            SizeMode::Fit => 1.0,
        };
        if was_showing_all {
            self.zoom = self.minimum_zoom;
        }
        self.apply_zoom();
    }

    /// Keeps the zoom and the offset in range: a video smaller than the stage stays in the middle, a larger one cannot be
    /// panned past its edges.
    fn apply_zoom(&mut self) {
        self.zoom = self.zoom.clamp(self.minimum_zoom, self.minimum_zoom.max(MAXIMUM_ZOOM));
        let base = self.base_size();
        let (width, height) = (base.width * self.zoom, base.height * self.zoom);
        self.offset.0 = clamp_offset(self.offset.0, width, self.canvas.width);
        self.offset.1 = clamp_offset(self.offset.1, height, self.canvas.height);
    }

    /// Where the video is in the stage's coordinates (it may reach beyond the stage), with the keyboard shift.
    pub fn video_frame(&self) -> Frame {
        if !self.has_sizes() {
            return Frame::new(0.0, 0.0, self.canvas.width, self.canvas.height);
        }
        let base = self.base_size();
        Frame::new(-self.offset.0, -self.offset.1 - self.keyboard_shift, base.width * self.zoom, base.height * self.zoom)
    }

    // MARK: Pinching

    /// Two fingers began a pinch at `finger` (stage coordinates).
    pub fn begin_pinch(&mut self, finger: (f64, f64)) {
        if !self.has_sizes() {
            return;
        }
        let frame = self.video_frame();
        self.pinch_start = Some((self.zoom, ((finger.0 - frame.left) / self.zoom, (finger.1 - frame.top) / self.zoom)));
    }

    /// The pinch is now `scale` times its start, with the fingers at `finger`: zooms, keeping the point that was under
    /// the fingers there.
    pub fn pinch(&mut self, scale: f64, finger: (f64, f64)) {
        let Some((start_zoom, anchor)) = self.pinch_start else { return };
        if !(scale.is_finite() && scale > 0.0) {
            return;
        }
        self.zoom = start_zoom * scale;
        self.apply_zoom();
        self.offset = (anchor.0 * self.zoom - finger.0, anchor.1 * self.zoom - finger.1 - self.keyboard_shift);
        self.apply_zoom();
    }

    pub fn end_pinch(&mut self) {
        self.pinch_start = None;
    }

    /// Whether the video is zoomed in from showing the whole window.
    pub fn can_reset_zoom(&self) -> bool {
        self.zoom > self.minimum_zoom + 0.001
    }

    /// Shows the whole window again (what the stage's "Show Whole Window" does).
    pub fn reset_zoom(&mut self) {
        self.zoom = self.minimum_zoom;
        self.offset = (0.0, 0.0);
        self.apply_zoom();
    }

    // MARK: Keyboard

    /// The keyboard and the text bar cover this much of the stage's bottom.
    pub fn set_obscured_bottom(&mut self, height: f64) {
        self.obscured_bottom = height.max(0.0);
    }

    pub fn obscured_bottom(&self) -> f64 {
        self.obscured_bottom
    }

    /// The most the video can move up: until its bottom is above the keyboard. Only the part of the video on the stage
    /// counts; a zoomed-in video is panned to the rest.
    fn maximum_keyboard_shift(&self) -> f64 {
        if self.obscured_bottom <= 0.0 {
            return 0.0;
        }
        match self.on_stage_without_shift() {
            Some(video) => keyboard::maximum_shift(video, self.canvas.height - self.obscured_bottom),
            None => 0.0,
        }
    }

    fn on_stage_without_shift(&self) -> Option<Frame> {
        self.video_frame()
            .offset_by(0.0, self.keyboard_shift)
            .intersection(&Frame::new(0.0, 0.0, self.canvas.width, self.canvas.height))
    }

    /// Moves the video so that `focus` (in the stage's coordinates as it is now, with the shift) is above the keyboard,
    /// or back down when the keyboard goes away. True when the shift changed.
    pub fn update_keyboard_shift(&mut self, focus: Option<Frame>) -> bool {
        let shift = if self.obscured_bottom > 0.0 && self.canvas.height > self.obscured_bottom {
            match self.on_stage_without_shift() {
                Some(video) => keyboard::shift(
                    self.keyboard_shift,
                    video,
                    self.canvas.height - self.obscured_bottom,
                    focus.map(|focus| focus.offset_by(0.0, self.keyboard_shift)),
                    44.0,
                ),
                None => 0.0,
            }
        } else {
            0.0
        };
        let changed = (shift - self.keyboard_shift).abs() > f64::EPSILON;
        self.keyboard_shift = shift;
        changed
    }

    /// A rectangle of the remote window (points of the window, such as the text caret) in the stage's coordinates, as the
    /// video is placed now.
    pub fn remote_rect_in_stage(&self, rect: Frame) -> Frame {
        let frame = self.video_frame();
        if !(self.remote.width > 0.0 && self.remote.height > 0.0) {
            return rect;
        }
        let (sx, sy) = (frame.width / self.remote.width, frame.height / self.remote.height);
        Frame::new(frame.left + rect.left * sx, frame.top + rect.top * sy, rect.width * sx, rect.height * sy)
    }

    /// Where the pointer last was, as a small rectangle in the stage's coordinates: the focus when the window has no caret.
    pub fn pointer_focus(&self, position: NormalizedPoint) -> Frame {
        let frame = self.video_frame();
        Frame::new(frame.left + position.x * frame.width, frame.top + position.y * frame.height - 10.0, 1.0, 20.0)
    }

    // MARK: Moving the view

    /// The map of the video and its visible part, or `None` while all of the video is visible.
    pub fn navigator(&self) -> Option<ViewportNavigator> {
        if !self.has_sizes() {
            return None;
        }
        let visible = self.visible_area();
        let side = 120f64.min(0.3 * visible.width.min(visible.height));
        ViewportNavigator::new(self.video_frame(), visible, side, 24.0)
    }

    /// Starts moving the visible part of the video; [`move_view`](Self::move_view) counts from here.
    pub fn begin_moving(&mut self) {
        self.pan_start = Some((self.offset, self.keyboard_shift));
    }

    /// Moves the visible part of the video by (`dx`, `dy`) stage points from where [`begin_moving`](Self::begin_moving)
    /// found it. Vertically the zoomed video moves first, then the keyboard shift.
    pub fn move_view(&mut self, dx: f64, dy: f64) {
        let Some((start_offset, start_shift)) = self.pan_start else { return };
        let mut shift = start_shift + dy;
        let total = start_offset.1 + shift;
        self.offset = (start_offset.0 + dx, total);
        self.keyboard_shift = 0.0;
        self.apply_zoom();
        shift = total - self.offset.1;
        self.keyboard_shift = shift.clamp(0.0, self.maximum_keyboard_shift());
    }

    pub fn end_moving(&mut self) {
        self.pan_start = None;
    }

    // MARK: Scrolling at the edges (I-35)

    /// How fast the view should move (stage points per second) with the trackpad cursor at `position`.
    pub fn edge_velocity(&self, position: NormalizedPoint) -> (f64, f64) {
        if !self.has_sizes() {
            return (0.0, 0.0);
        }
        let frame = self.video_frame();
        let cursor = (frame.left + position.x * frame.width, frame.top + position.y * frame.height);
        edge_scroll::velocity(cursor, self.visible_area(), frame)
    }

    /// `position` where the cursor is held inside the visible area: a cursor beyond its side stays on it, like a mouse at
    /// the edge of a screen, so that it is always in sight (and the view does not follow one that is not).
    pub fn clamped_to_visible_area(&self, position: NormalizedPoint) -> NormalizedPoint {
        let frame = self.video_frame();
        let area = self.visible_area();
        if !(frame.width > 0.0 && frame.height > 0.0 && self.has_sizes()) {
            return position;
        }
        let point = (frame.left + position.x * frame.width, frame.top + position.y * frame.height);
        let held = (point.0.clamp(area.left, area.right()), point.1.clamp(area.top, area.bottom()));
        NormalizedPoint { x: position.x + (held.0 - point.0) / frame.width, y: position.y + (held.1 - point.1) / frame.height }
    }

    /// Moves the visible part by (`dx`, `dy`) stage points, as far as the video allows. Returns how far the video moved
    /// the other way, as a share of its size: the cursor goes that far to stay where it is on the screen.
    pub fn scroll_for_edge(&mut self, dx: f64, dy: f64) -> (f64, f64) {
        let before = self.video_frame();
        self.begin_moving();
        self.move_view(dx, dy);
        self.end_moving();
        let after = self.video_frame();
        if !(after.width > 0.0 && after.height > 0.0) {
            return (0.0, 0.0);
        }
        ((before.left - after.left) / after.width, (before.top - after.top) / after.height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cases of `Tests/Fixtures/client/viewport.json`, run by the Swift `ViewportFixtureTests` too.
    #[test]
    fn shared_cases() {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/client/viewport.json");
        let fixture: serde_json::Value = serde_json::from_str(text).unwrap();
        let numbers = |value: &serde_json::Value| -> Vec<f64> { value.as_array().unwrap().iter().map(|n| n.as_f64().unwrap()).collect() };
        let frame = |value: &serde_json::Value| value.as_array().map(|_| { let v = numbers(value); Frame::new(v[0], v[1], v[2], v[3]) });
        let close = |got: &[f64], want: &serde_json::Value| { let want = numbers(want); got.len() == want.len() && got.iter().zip(&want).all(|(a, b)| (a - b).abs() < 1e-9) };
        for case in fixture["navigator"].as_array().unwrap() {
            let name = &case["name"];
            let map = ViewportNavigator::new(frame(&case["video"]).unwrap(), frame(&case["area"]).unwrap(),
                                             case["maximumSide"].as_f64().unwrap(), case["minimumSide"].as_f64().unwrap_or(24.0));
            let expected = &case["expected"];
            if expected.is_null() {
                assert!(map.is_none(), "{name}");
                continue;
            }
            let map = map.unwrap_or_else(|| panic!("{name}"));
            assert!(close(&[map.width, map.height], &expected["size"]), "{name} size");
            assert!(close(&[map.visible.left, map.visible.top, map.visible.width, map.visible.height], &expected["visible"]), "{name} visible");
            if let Some(drag) = case.get("drag") {
                let d = numbers(drag);
                let (x, y) = map.canvas_translation(d[0], d[1]);
                assert!(close(&[x, y], &expected["drag"]), "{name} drag");
            }
            if let Some(center) = case.get("center") {
                let c = numbers(center);
                let (x, y) = map.translation_centering(c[0], c[1]);
                assert!(close(&[x, y], &expected["center"]), "{name} center");
            }
        }
        for case in fixture["keyboard"].as_array().unwrap() {
            let name = &case["name"];
            let video = frame(&case["video"]).unwrap();
            let height = case["visibleHeight"].as_f64().unwrap();
            assert!((keyboard::maximum_shift(video, height) - case["maximum"].as_f64().unwrap()).abs() < 1e-9, "{name} maximum");
            let shift = keyboard::shift(case["current"].as_f64().unwrap(), video, height, frame(&case["focus"]), 44.0);
            assert!((shift - case["expected"].as_f64().unwrap()).abs() < 1e-9, "{name}: {shift}");
        }
        for case in fixture["edge"].as_array().unwrap() {
            let c = numbers(&case["cursor"]);
            let (dx, dy) = edge_scroll::velocity((c[0], c[1]), frame(&case["area"]).unwrap(), frame(&case["video"]).unwrap());
            assert!(close(&[dx, dy], &case["expected"]), "{case}: {dx} {dy}");
        }
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.001
    }

    fn frame_close(a: Frame, b: Frame) -> bool {
        close(a.left, b.left) && close(a.top, b.top) && close(a.width, b.width) && close(a.height, b.height)
    }

    const CANVAS: Frame = Frame::new(0.0, 0.0, 1000.0, 800.0);

    // ViewportNavigator (the Swift tests)

    #[test]
    fn nothing_to_show_while_all_of_the_video_is_visible() {
        assert!(ViewportNavigator::new(Frame::new(100.0, 0.0, 800.0, 800.0), CANVAS, 120.0, 24.0).is_none());
        // A little rounding outside does not count.
        assert!(ViewportNavigator::new(Frame::new(0.0, -0.3, 1000.0, 800.4), CANVAS, 120.0, 24.0).is_none());
    }

    #[test]
    fn a_zoomed_in_video_shows_the_visible_part() {
        let video = Frame::new(-500.0, -400.0, 2000.0, 1600.0);
        let map = ViewportNavigator::new(video, CANVAS, 120.0, 24.0).expect("a map");
        assert!(close(map.width, 120.0) && close(map.height, 96.0));
        assert!(frame_close(map.visible, Frame::new(30.0, 24.0, 60.0, 48.0)));
    }

    #[test]
    fn the_keyboard_hides_the_bottom() {
        let visible = Frame::new(0.0, 0.0, 1000.0, 500.0);
        let map = ViewportNavigator::new(CANVAS, visible, 100.0, 24.0).expect("a map");
        assert!(close(map.width, 100.0) && close(map.height, 80.0));
        assert!(frame_close(map.visible, Frame::new(0.0, 0.0, 100.0, 50.0)));
        // Moved up by the keyboard shift: the part above the stage is hidden too.
        let upper = ViewportNavigator::new(CANVAS.offset_by(0.0, -300.0), visible, 100.0, 24.0).expect("a map");
        assert!(frame_close(upper.visible, Frame::new(0.0, 30.0, 100.0, 50.0)));
    }

    #[test]
    fn a_thin_video_keeps_a_grabbable_short_side() {
        let map = ViewportNavigator::new(Frame::new(-2000.0, 0.0, 6000.0, 100.0), CANVAS, 120.0, 24.0).expect("a map");
        assert!(close(map.width, 120.0) && close(map.height, 24.0));
    }

    #[test]
    fn dragging_the_map_moves_the_visible_area_by_the_canvas_distance() {
        let video = Frame::new(-500.0, -400.0, 2000.0, 1600.0);
        let map = ViewportNavigator::new(video, CANVAS, 120.0, 24.0).expect("a map");
        let moved = map.canvas_translation(6.0, -3.0);
        assert!(close(moved.0, 100.0) && close(moved.1, -50.0));
        // The visible frame's middle is (60, 48): a tap at the map's top-left corner moves the area up and to the left.
        let centering = map.translation_centering(0.0, 0.0);
        assert!(close(centering.0, -1000.0) && close(centering.1, -800.0));
        let stay = map.translation_centering(60.0, 48.0);
        assert!(close(stay.0, 0.0) && close(stay.1, 0.0));
    }

    // KeyboardViewport (the Swift tests)

    const VIDEO: Frame = Frame::new(0.0, 0.0, 800.0, 1000.0);

    fn focus_at(y: f64) -> Option<Frame> {
        Some(Frame::new(100.0, y - 10.0, 1.0, 20.0))
    }

    #[test]
    fn the_video_moves_up_at_most_until_its_bottom_is_visible() {
        assert_eq!(keyboard::maximum_shift(VIDEO, 600.0), 400.0);
        // A video that already ends above the keyboard does not move.
        let small = Frame::new(0.0, 200.0, 800.0, 300.0);
        assert_eq!(keyboard::maximum_shift(small, 600.0), 0.0);
        assert_eq!(keyboard::shift(0.0, small, 600.0, focus_at(450.0), 44.0), 0.0);
    }

    #[test]
    fn a_visible_focus_keeps_the_shift() {
        assert_eq!(keyboard::shift(0.0, VIDEO, 600.0, focus_at(300.0), 44.0), 0.0);
        assert_eq!(keyboard::shift(150.0, VIDEO, 600.0, focus_at(400.0), 44.0), 150.0);
    }

    #[test]
    fn a_hidden_focus_moves_to_the_middle() {
        assert_eq!(keyboard::shift(0.0, VIDEO, 600.0, focus_at(700.0), 44.0), 400.0);
        assert_eq!(keyboard::shift(0.0, VIDEO, 600.0, focus_at(650.0), 44.0), 350.0);
        assert_eq!(keyboard::shift(400.0, VIDEO, 600.0, focus_at(100.0), 44.0), 0.0);
    }

    // EdgeAutoScroll

    #[test]
    fn the_view_scrolls_where_the_cursor_is_in_a_band_and_the_video_goes_on() {
        let visible = Frame::new(0.0, 0.0, 600.0, 400.0);
        let video = Frame::new(-100.0, 0.0, 1200.0, 400.0);
        // At the very right edge: full speed to the right. Mid-band: a squared ramp. Away from it: none.
        assert_eq!(edge_scroll::velocity((600.0, 200.0), visible, video).0, 1200.0);
        // Half way into the 44 point band: a quarter of the speed.
        assert!(close(edge_scroll::velocity((600.0 - 22.0, 200.0), visible, video).0, 1200.0 * 0.5 * 0.5));
        assert_eq!(edge_scroll::velocity((300.0, 200.0), visible, video).0, 0.0);
        // At the left edge the video also goes on: to the left.
        assert_eq!(edge_scroll::velocity((0.0, 200.0), visible, video).0, -1200.0);
    }

    #[test]
    fn nothing_scrolls_toward_a_side_the_video_already_reaches() {
        let visible = Frame::new(0.0, 0.0, 600.0, 400.0);
        let video = Frame::new(0.0, 0.0, 1200.0, 400.0);
        assert_eq!(edge_scroll::velocity((0.0, 200.0), visible, video).0, 0.0);
        assert_eq!(edge_scroll::velocity((300.0, 0.0), visible, video).1, 0.0);
    }

    #[test]
    fn the_band_is_at_most_a_share_of_the_shorter_side() {
        let visible = Frame::new(0.0, 0.0, 200.0, 100.0); // 15% of 100 = 15, not 44
        let video = Frame::new(0.0, 0.0, 400.0, 100.0);
        assert_eq!(edge_scroll::velocity((200.0 - 16.0, 50.0), visible, video).0, 0.0);
        assert!(edge_scroll::velocity((200.0 - 14.0, 50.0), visible, video).0 > 0.0);
    }

    // Viewport

    fn keep(canvas: (f64, f64), remote: (f64, f64)) -> Viewport {
        let mut viewport = Viewport::new();
        viewport.set_mode(SizeMode::Keep);
        viewport.set_sizes(Size::new(canvas.0, canvas.1), Size::new(remote.0, remote.1));
        viewport
    }

    #[test]
    fn keep_mode_starts_showing_the_whole_window() {
        let viewport = keep((800.0, 400.0), (1600.0, 1000.0));
        assert!(close(viewport.zoom(), 0.4));
        let frame = viewport.video_frame();
        assert!(close(frame.height, 400.0) && close(frame.width, 640.0) && close(frame.left, 80.0));
        assert!(viewport.navigator().is_none());
        // A window smaller than the stage is not scaled up.
        let small = keep((800.0, 400.0), (400.0, 200.0));
        assert!(close(small.zoom(), 1.0));
        assert!(frame_close(small.video_frame(), Frame::new(200.0, 100.0, 400.0, 200.0)));
    }

    #[test]
    fn fit_mode_shows_the_window_in_its_own_aspect_ratio_in_the_middle() {
        let mut viewport = Viewport::new();
        viewport.set_sizes(Size::new(800.0, 400.0), Size::new(400.0, 400.0));
        assert!(frame_close(viewport.video_frame(), Frame::new(200.0, 0.0, 400.0, 400.0)));
    }

    fn fit(canvas: (f64, f64), remote: (f64, f64)) -> Viewport {
        let mut viewport = Viewport::new();
        viewport.set_sizes(Size::new(canvas.0, canvas.1), Size::new(remote.0, remote.1));
        viewport
    }

    #[test]
    fn fit_mode_can_be_zoomed_in_and_back_to_the_whole_window() {
        let mut viewport = fit((800.0, 400.0), (400.0, 400.0));
        assert!(close(viewport.zoom(), 1.0));
        assert!(viewport.navigator().is_none());
        // The window is 400 × 400 in the middle of an 800 × 400 stage; pinching around the stage's middle zooms about it.
        viewport.begin_pinch((400.0, 200.0));
        viewport.pinch(2.0, (400.0, 200.0));
        assert!(close(viewport.zoom(), 2.0));
        let frame = viewport.video_frame();
        assert!(close(frame.width, 800.0) && close(frame.height, 800.0));
        assert!(close(frame.left + 200.0 * 2.0, 400.0) && close(frame.top + 200.0 * 2.0, 200.0));
        assert!(viewport.navigator().is_some());
        // Never below the whole window, nor above the most.
        viewport.pinch(0.001, (400.0, 200.0));
        assert!(close(viewport.zoom(), 1.0));
        assert!(frame_close(viewport.video_frame(), Frame::new(200.0, 0.0, 400.0, 400.0)));
        viewport.pinch(100.0, (400.0, 200.0));
        assert!(close(viewport.zoom(), MAXIMUM_ZOOM));
        viewport.end_pinch();
    }

    #[test]
    fn show_whole_window_resets_a_zoom_in_either_mode_and_is_off_at_the_whole_window() {
        for mut viewport in [fit((800.0, 400.0), (800.0, 400.0)), keep((800.0, 400.0), (1600.0, 800.0))] {
            let whole = viewport.video_frame();
            assert!(!viewport.can_reset_zoom());
            viewport.begin_pinch((400.0, 200.0));
            viewport.pinch(3.0, (100.0, 100.0));
            viewport.end_pinch();
            assert!(viewport.can_reset_zoom());
            viewport.reset_zoom();
            assert!(!viewport.can_reset_zoom());
            assert!(frame_close(viewport.video_frame(), whole));
        }
    }

    #[test]
    fn a_zoomed_in_fit_video_moves_with_the_view_and_stays_on_the_stage() {
        let mut viewport = fit((800.0, 400.0), (800.0, 400.0));
        viewport.begin_pinch((400.0, 200.0));
        viewport.pinch(2.0, (400.0, 200.0));
        viewport.end_pinch();
        viewport.begin_moving();
        viewport.move_view(-5000.0, -5000.0);
        viewport.end_moving();
        assert!(close(viewport.video_frame().left, 0.0) && close(viewport.video_frame().top, 0.0));
        viewport.begin_moving();
        viewport.move_view(5000.0, 5000.0);
        viewport.end_moving();
        let frame = viewport.video_frame();
        assert!(close(frame.right(), 800.0) && close(frame.bottom(), 400.0));
    }

    #[test]
    fn leaving_the_zoom_of_a_fit_video_shows_the_whole_window_again() {
        let mut viewport = fit((800.0, 400.0), (800.0, 400.0));
        viewport.begin_pinch((400.0, 200.0));
        viewport.pinch(3.0, (100.0, 100.0));
        viewport.end_pinch();
        // Keep and back to fit: the whole window shows.
        viewport.set_mode(SizeMode::Keep);
        viewport.set_mode(SizeMode::Fit);
        assert!(close(viewport.zoom(), 1.0));
        assert!(frame_close(viewport.video_frame(), Frame::new(0.0, 0.0, 800.0, 400.0)));
    }

    #[test]
    fn pinching_keeps_the_point_under_the_fingers_and_stays_in_range() {
        let mut viewport = keep((800.0, 400.0), (1600.0, 800.0));
        assert!(close(viewport.zoom(), 0.5));
        // The remote point (800, 400) is under (400, 200) at first.
        viewport.begin_pinch((400.0, 200.0));
        viewport.pinch(3.0, (400.0, 200.0));
        assert!(close(viewport.zoom(), 1.5));
        let frame = viewport.video_frame();
        assert!(close(frame.left + 800.0 * 1.5, 400.0) && close(frame.top + 400.0 * 1.5, 200.0));
        // Never beyond the most, nor below the whole window.
        viewport.pinch(100.0, (400.0, 200.0));
        assert!(close(viewport.zoom(), MAXIMUM_ZOOM));
        viewport.pinch(0.001, (400.0, 200.0));
        assert!(close(viewport.zoom(), 0.5));
        viewport.end_pinch();
    }

    #[test]
    fn the_zoomed_video_cannot_be_panned_past_its_edges() {
        let mut viewport = keep((800.0, 400.0), (1600.0, 800.0));
        viewport.begin_pinch((400.0, 200.0));
        viewport.pinch(2.0, (400.0, 200.0)); // zoom 1.0: 1600 × 800 on an 800 × 400 stage
        viewport.end_pinch();
        viewport.begin_moving();
        viewport.move_view(-5000.0, -5000.0);
        viewport.end_moving();
        let frame = viewport.video_frame();
        assert!(close(frame.left, 0.0) && close(frame.top, 0.0));
        viewport.begin_moving();
        viewport.move_view(5000.0, 5000.0);
        viewport.end_moving();
        let frame = viewport.video_frame();
        assert!(close(frame.right(), 800.0) && close(frame.bottom(), 400.0));
        assert!(viewport.navigator().is_some());
    }

    #[test]
    fn a_new_size_keeps_the_zoom_unless_the_whole_window_was_shown() {
        let mut viewport = keep((800.0, 400.0), (1600.0, 800.0));
        viewport.begin_pinch((400.0, 200.0));
        viewport.pinch(2.0, (400.0, 200.0));
        viewport.end_pinch();
        viewport.set_sizes(Size::new(700.0, 400.0), Size::new(1600.0, 800.0));
        assert!(close(viewport.zoom(), 1.0));
        let mut whole = keep((800.0, 400.0), (1600.0, 800.0));
        whole.set_sizes(Size::new(400.0, 400.0), Size::new(1600.0, 800.0));
        assert!(close(whole.zoom(), 0.25));
    }

    #[test]
    fn the_keyboard_moves_the_video_up_to_show_the_focus() {
        let mut viewport = Viewport::new();
        viewport.set_sizes(Size::new(1000.0, 1000.0), Size::new(1000.0, 1000.0));
        viewport.set_obscured_bottom(400.0);
        assert!(viewport.update_keyboard_shift(Some(Frame::new(100.0, 880.0, 1.0, 20.0))));
        // The focus is at y 890: to the middle of the 600 visible, but at most 400.
        assert_eq!(viewport.keyboard_shift(), 400.0);
        assert!(close(viewport.video_frame().top, -400.0));
        // The keyboard goes away: back down.
        viewport.set_obscured_bottom(0.0);
        assert!(viewport.update_keyboard_shift(None));
        assert_eq!(viewport.keyboard_shift(), 0.0);
    }

    #[test]
    fn dragging_the_map_moves_the_zoomed_video_first_then_the_keyboard_shift() {
        let mut viewport = keep((800.0, 400.0), (1600.0, 800.0));
        viewport.begin_pinch((400.0, 200.0));
        viewport.pinch(2.0, (400.0, 200.0));
        viewport.end_pinch();
        viewport.begin_moving();
        viewport.move_view(0.0, 100.0);
        viewport.end_moving();
        // Pinching to 1.0 around the middle left the video at (-400, -200); the map moved the view 100 further down.
        assert!(close(viewport.video_frame().top, -300.0));
    }

    #[test]
    fn the_cursor_is_held_in_sight_and_the_edge_scroll_reports_the_shift() {
        let mut viewport = keep((800.0, 400.0), (1600.0, 800.0));
        viewport.begin_pinch((400.0, 200.0));
        viewport.pinch(2.0, (400.0, 200.0));
        viewport.end_pinch();
        // The video (1600 × 800) is at (-400, -200): the cursor at 0.9 is at x 1040, off the 800 point stage, out of sight.
        let held = viewport.clamped_to_visible_area(NormalizedPoint { x: 0.9, y: 0.25 });
        assert!(close(held.x, 0.75) && close(held.y, 0.25));
        // Near the right edge, where the video goes on: the view scrolls right, and by 100 points it moves the video left
        // by 100 of its 1600 points.
        let (vx, _) = viewport.edge_velocity(NormalizedPoint { x: 0.74, y: 0.25 });
        assert!(vx > 0.0);
        let (shift_x, shift_y) = viewport.scroll_for_edge(100.0, 0.0);
        assert!(close(shift_x, 100.0 / 1600.0) && close(shift_y, 0.0));
    }
}

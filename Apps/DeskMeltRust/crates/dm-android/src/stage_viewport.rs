//! What the stage shows of the window's video (A-10): the Rust model of `dm_client_core::viewport` for the Kotlin stage.
//! All sizes are dp (the stage's points); Kotlin turns the frame into pixels.

use std::sync::{Arc, Mutex};

use dm_client_core::viewport::{Frame, SizeMode, Viewport, ViewportNavigator};
use dm_protocol::{NormalizedPoint, Size};

/// A rectangle in dp.
#[derive(Clone, Copy, Debug, Default, PartialEq, uniffi::Record)]
pub struct ViewFrame {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

impl From<Frame> for ViewFrame {
    fn from(frame: Frame) -> Self {
        Self { left: frame.left, top: frame.top, width: frame.width, height: frame.height }
    }
}

impl From<ViewFrame> for Frame {
    fn from(frame: ViewFrame) -> Self {
        Frame::new(frame.left, frame.top, frame.width, frame.height)
    }
}

/// A point or a vector.
#[derive(Clone, Copy, Debug, Default, PartialEq, uniffi::Record)]
pub struct Pair {
    pub x: f64,
    pub y: f64,
}

/// The small map of the video and the part that is visible, shown while some of the video is out of sight.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct MapInfo {
    pub width: f64,
    pub height: f64,
    pub visible: ViewFrame,
}

struct MapDrag {
    start: (f64, f64),
    base: (f64, f64),
    map: ViewportNavigator,
}

#[derive(Default)]
struct State {
    viewport: Viewport,
    drag: Option<MapDrag>,
}

#[derive(uniffi::Object)]
pub struct StageViewport(Mutex<State>);

impl StageViewport {
    fn with<R>(&self, action: impl FnOnce(&mut State) -> R) -> Option<R> {
        self.0.lock().ok().map(|mut state| action(&mut state))
    }
}

#[uniffi::export]
impl StageViewport {
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> {
        Arc::new(Self(Mutex::new(State::default())))
    }

    /// Keep mode (the window keeps its size, the video can be zoomed) or fit mode.
    pub fn set_keeps_size(&self, keeps_size: bool) {
        self.with(|state| state.viewport.set_mode(if keeps_size { SizeMode::Keep } else { SizeMode::Fit }));
    }

    /// The stage's and the remote window's sizes, in dp and points.
    pub fn set_sizes(&self, stage_width: f64, stage_height: f64, window_width: f64, window_height: f64) {
        self.with(|state| {
            state.viewport.set_sizes(Size::new(stage_width, stage_height), Size::new(window_width, window_height));
        });
    }

    /// Where the video is on the stage, in dp (it may reach beyond the stage).
    pub fn frame(&self) -> ViewFrame {
        self.with(|state| state.viewport.video_frame().into()).unwrap_or_default()
    }

    pub fn zoom(&self) -> f64 {
        self.with(|state| state.viewport.zoom()).unwrap_or(1.0)
    }

    pub fn begin_pinch(&self, x: f64, y: f64) {
        self.with(|state| state.viewport.begin_pinch((x, y)));
    }

    pub fn pinch(&self, scale: f64, x: f64, y: f64) {
        self.with(|state| state.viewport.pinch(scale, (x, y)));
    }

    pub fn end_pinch(&self) {
        self.with(|state| state.viewport.end_pinch());
    }

    /// The video is zoomed in from showing the whole window.
    pub fn can_reset_zoom(&self) -> bool {
        self.with(|state| state.viewport.can_reset_zoom()).unwrap_or(false)
    }

    /// Shows the whole window again.
    pub fn reset_zoom(&self) {
        self.with(|state| state.viewport.reset_zoom());
    }

    /// The software keyboard covers this much of the stage's bottom (dp).
    pub fn set_obscured_bottom(&self, height: f64) {
        self.with(|state| state.viewport.set_obscured_bottom(height));
    }

    /// Moves the video up so that what is typed into stays above the keyboard: the text caret (a rectangle in the window's
    /// points) or else where the pointer last was (0…1). True when the video moved.
    pub fn update_keyboard_shift(&self, caret: Option<ViewFrame>, pointer: Option<Pair>) -> bool {
        self.with(|state| {
            let focus = match (caret, pointer) {
                (Some(caret), _) => Some(state.viewport.remote_rect_in_stage(caret.into())),
                (None, Some(pointer)) => Some(state.viewport.pointer_focus(NormalizedPoint { x: pointer.x, y: pointer.y })),
                (None, None) => None,
            };
            state.viewport.update_keyboard_shift(focus)
        })
        .unwrap_or(false)
    }

    /// The map of the video and its visible part, or none while all of the video is visible.
    pub fn map(&self) -> Option<MapInfo> {
        self.with(|state| {
            state.viewport.navigator().map(|map| MapInfo { width: map.width, height: map.height, visible: map.visible.into() })
        })
        .flatten()
    }

    /// A finger touched the map at (`x`, `y`) of it (in dp from its corner): touching outside the visible part moves it
    /// there first; the drag goes on from the finger. False when there is no map.
    pub fn begin_map_drag(&self, x: f64, y: f64) -> bool {
        self.with(|state| {
            let Some(map) = state.viewport.navigator() else { return false };
            state.viewport.begin_moving();
            let inside = x >= map.visible.left
                && y >= map.visible.top
                && x <= map.visible.right()
                && y <= map.visible.bottom();
            let base = if inside { (0.0, 0.0) } else { map.translation_centering(x, y) };
            state.viewport.move_view(base.0, base.1);
            state.drag = Some(MapDrag { start: (x, y), base, map });
            true
        })
        .unwrap_or(false)
    }

    /// The finger on the map is now at (`x`, `y`).
    pub fn drag_map_to(&self, x: f64, y: f64) {
        self.with(|state| {
            let Some(drag) = &state.drag else { return };
            let moved = drag.map.canvas_translation(x - drag.start.0, y - drag.start.1);
            let (dx, dy) = (drag.base.0 + moved.0, drag.base.1 + moved.1);
            state.viewport.move_view(dx, dy);
        });
    }

    pub fn end_map_drag(&self) {
        self.with(|state| {
            state.drag = None;
            state.viewport.end_moving();
        });
    }

    pub fn is_dragging_map(&self) -> bool {
        self.with(|state| state.drag.is_some()).unwrap_or(false)
    }

    /// How fast the view should scroll (dp per second) with the trackpad cursor at `x`, `y` (0…1): zero away from the
    /// edges, where all of the video is visible, and while the map is dragged.
    pub fn edge_velocity(&self, x: f64, y: f64) -> Pair {
        self.with(|state| {
            if state.drag.is_some() {
                return Pair::default();
            }
            let (vx, vy) = state.viewport.edge_velocity(NormalizedPoint { x, y });
            Pair { x: vx, y: vy }
        })
        .unwrap_or_default()
    }

    /// The cursor held inside the visible area: one beyond a side stays on it.
    pub fn clamped_cursor(&self, x: f64, y: f64) -> Pair {
        self.with(|state| {
            let held = state.viewport.clamped_to_visible_area(NormalizedPoint { x, y });
            Pair { x: held.x, y: held.y }
        })
        .unwrap_or(Pair { x, y })
    }

    /// Moves the view by (`dx`, `dy`) dp as far as the video allows; returns how far the video moved the other way as a
    /// share of its size (the cursor goes that far to stay where it is on the screen).
    pub fn scroll_for_edge(&self, dx: f64, dy: f64) -> Pair {
        self.with(|state| {
            let (sx, sy) = state.viewport.scroll_for_edge(dx, dy);
            Pair { x: sx, y: sy }
        })
        .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zoomed_stage_has_a_map_that_can_be_dragged() {
        let viewport = StageViewport::new();
        viewport.set_keeps_size(true);
        viewport.set_sizes(800.0, 400.0, 1600.0, 800.0);
        assert!(viewport.map().is_none());
        viewport.begin_pinch(400.0, 200.0);
        viewport.pinch(2.0, 400.0, 200.0);
        viewport.end_pinch();
        let map = viewport.map().expect("a map while zoomed in");
        // Touch the map's top-left corner: the visible part goes there.
        assert!(viewport.begin_map_drag(0.0, 0.0));
        assert!(viewport.is_dragging_map());
        viewport.end_map_drag();
        let frame = viewport.frame();
        assert!(frame.left.abs() < 0.001 && frame.top.abs() < 0.001, "{frame:?} {map:?}");
        assert!(!viewport.is_dragging_map());
    }

    #[test]
    fn the_keyboard_shift_follows_the_caret() {
        let viewport = StageViewport::new();
        viewport.set_sizes(1000.0, 1000.0, 1000.0, 1000.0);
        viewport.set_obscured_bottom(400.0);
        let moved = viewport.update_keyboard_shift(Some(ViewFrame { left: 100.0, top: 880.0, width: 1.0, height: 20.0 }), None);
        assert!(moved);
        assert!((viewport.frame().top + 400.0).abs() < 0.001);
    }
}

//! Local handling of a verified remote close button. A cancelled press still owns its mouse-up.
use crate::settings::OverlayCorner;
use dm_protocol::{Rect, Size};

const CLOSE_BOUNDS_TOLERANCE: f64 = 0.5;

/// Bounds of the local command button in client pixels, independent of the video aspect ratio.
pub fn menu_button_bounds(width: i32, height: i32, scale: f32, corner: OverlayCorner) -> (i32, i32, i32) {
    let side = (32.0 * scale).round() as i32;
    let margin = (8.0 * scale).round() as i32;
    let left = matches!(corner, OverlayCorner::TopLeading | OverlayCorner::BottomLeading);
    let top = matches!(corner, OverlayCorner::TopLeading | OverlayCorner::TopTrailing);
    (
        if left { margin } else { (width - side - margin).max(0) },
        if top { margin } else { (height - side - margin).max(0) },
        side,
    )
}

/// The close button of a remote window that a client takes over (`DMClient/RemoteCloseButton.swift`): only a top-level window
/// of a Windows server, not the entire screen, with bounds the window holds (`valid_close_bounds`). Both pass
/// `Tests/Fixtures/client/close-button.json`.
// parity: P-close-button
pub fn remote_close_target(bounds: Option<Rect>, size: Size, is_windows_server: bool, is_display: bool, is_child: bool) -> Option<Rect> {
    if !is_windows_server || is_display || is_child {
        return None;
    }
    valid_close_bounds(bounds?, size)
}

pub fn valid_close_bounds(bounds: Rect, size: Size) -> Option<Rect> {
    let Rect { origin, size: button } = bounds;
    [origin.x, origin.y, button.width, button.height, size.width, size.height]
        .iter()
        .all(|v| v.is_finite())
        .then_some(())?;
    let right = origin.x + button.width;
    let bottom = origin.y + button.height;
    (size.width > 0.0
        && size.height > 0.0
        && origin.x >= 0.0
        && origin.y >= 0.0
        && button.width > 0.0
        && button.height > 0.0
        && right <= size.width + CLOSE_BOUNDS_TOLERANCE
        && bottom <= size.height + CLOSE_BOUNDS_TOLERANCE)
        .then_some(())?;
    let width = right.min(size.width) - origin.x;
    let height = bottom.min(size.height) - origin.y;
    (width > 0.0 && height > 0.0).then_some(Rect::new(origin.x, origin.y, width, height))
}

fn contains(bounds: Rect, x: f64, y: f64) -> bool {
    x >= bounds.origin.x
        && y >= bounds.origin.y
        && x < bounds.origin.x + bounds.size.width
        && y < bounds.origin.y + bounds.size.height
}

#[derive(Default)]
pub struct CloseButtonPress {
    bounds: Option<Rect>,
    owns_press: bool,
}

impl CloseButtonPress {
    pub fn begin(&mut self, bounds: Option<Rect>, x: f64, y: f64, remote_buttons: u8) -> bool {
        if remote_buttons != 0 || self.owns_press {
            return false;
        }
        let Some(bounds) = bounds.filter(|b| contains(*b, x, y)) else { return false };
        self.bounds = Some(bounds);
        self.owns_press = true;
        true
    }
    pub fn moved(&mut self, x: f64, y: f64) {
        if self.bounds.is_some_and(|b| !contains(b, x, y)) {
            self.cancel();
        }
    }
    pub fn cancel(&mut self) {
        self.bounds = None;
    }
    /// None is a remote mouse-up, Some(false) a cancelled local press, Some(true) a close request.
    pub fn end(&mut self, x: f64, y: f64) -> Option<bool> {
        if !std::mem::take(&mut self.owns_press) {
            return None;
        }
        Some(self.bounds.take().is_some_and(|b| contains(b, x, y)))
    }
    pub fn release_capture(&mut self) {
        *self = Self::default();
    }
    pub fn is_active(&self) -> bool {
        self.owns_press
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cases of `Tests/Fixtures/client/close-button.json`, run by the Swift `RemoteCloseButtonTests` too.
    #[test]
    fn shared_close_button_cases() {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/client/close-button.json");
        let fixture: serde_json::Value = serde_json::from_str(text).unwrap();
        let numbers = |value: &serde_json::Value| -> Option<Vec<f64>> { value.as_array().map(|a| a.iter().map(|n| n.as_f64().unwrap()).collect()) };
        let cases = fixture["cases"].as_array().unwrap();
        assert_eq!(cases.len(), 10);
        for case in cases {
            let bounds = numbers(&case["bounds"]).map(|b| Rect::new(b[0], b[1], b[2], b[3]));
            let size = numbers(&case["size"]).unwrap();
            let flag = |key: &str| case[key].as_bool().unwrap_or(false);
            let got = remote_close_target(bounds, Size { width: size[0], height: size[1] }, flag("windows"), flag("display"), flag("child"));
            match numbers(&case["expected"]) {
                None => assert!(got.is_none(), "{}", case["name"]),
                Some(want) => {
                    let got = got.unwrap_or_else(|| panic!("{}", case["name"]));
                    let values = [got.origin.x, got.origin.y, got.size.width, got.size.height];
                    assert!(values.iter().zip(&want).all(|(a, b)| (a - b).abs() < 1e-9), "{}: {values:?}", case["name"]);
                }
            }
        }
    }
    fn bounds() -> Rect {
        Rect::new(150.0, 0.0, 50.0, 30.0)
    }
    #[test]
    fn menu_button_corners_scale_with_dpi_without_moving_the_video() {
        for scale in [1.0, 1.5, 2.0] {
            let side = (32.0 * scale) as i32;
            let margin = (8.0 * scale) as i32;
            for (corner, left, top) in [
                (OverlayCorner::TopLeading, true, true),
                (OverlayCorner::TopTrailing, false, true),
                (OverlayCorner::BottomLeading, true, false),
                (OverlayCorner::BottomTrailing, false, false),
            ] {
                let (x, y, actual_side) = menu_button_bounds(800, 600, scale, corner);
                assert_eq!(actual_side, side);
                assert_eq!(x, if left { margin } else { 800 - side - margin });
                assert_eq!(y, if top { margin } else { 600 - side - margin });
            }
        }
    }
    #[test]
    fn only_verified_finite_in_window_rectangles_are_used() {
        let size = Size::new(200.0, 100.0);
        assert_eq!(valid_close_bounds(bounds(), size), Some(bounds()));
        for rect in [
            Rect::new(-1.0, 0.0, 50.0, 30.0),
            Rect::new(180.0, 0.0, 50.0, 30.0),
            Rect::new(0.0, 0.0, 0.0, 30.0),
            Rect::new(f64::NAN, 0.0, 1.0, 1.0),
        ] {
            assert!(valid_close_bounds(rect, size).is_none());
        }
    }

    #[test]
    fn rounding_overflow_is_clipped_but_larger_or_empty_bounds_are_rejected() {
        let size = Size::new(802.0 / 1.5, 600.0);
        let rounded = Rect::new(733.0 / 1.5, 0.0, 69.0 / 1.5, 30.0);
        assert!(rounded.origin.x + rounded.size.width > size.width);
        let clipped = valid_close_bounds(rounded, size).expect("one ULP of overflow is valid");
        assert!(clipped.origin.x + clipped.size.width <= size.width);
        let size = Size::new(200.0, 100.0);
        assert_eq!(valid_close_bounds(Rect::new(150.0, 70.0, 50.5, 30.5), size), Some(Rect::new(150.0, 70.0, 50.0, 30.0)));
        for rect in [
            Rect::new(150.0, 70.0, 50.6, 30.0),
            Rect::new(150.0, 70.0, 50.0, 30.6),
            Rect::new(200.1, 0.0, 0.1, 30.0),
            Rect::new(0.0, 100.1, 50.0, 0.1),
        ] {
            assert!(valid_close_bounds(rect, size).is_none());
        }
    }
    #[test]
    fn click_owns_both_edges_and_cancellation_cannot_be_rearmed_by_reentry() {
        let mut press = CloseButtonPress::default();
        assert!(press.begin(Some(bounds()), 175.0, 15.0, 0));
        assert_eq!(press.end(175.0, 15.0), Some(true));
        assert!(press.begin(Some(bounds()), 175.0, 15.0, 0));
        press.moved(100.0, 15.0);
        press.moved(175.0, 15.0);
        assert_eq!(press.end(175.0, 15.0), Some(false));
        assert_eq!(press.end(175.0, 15.0), None);
    }
    #[test]
    fn geometry_change_cancels_and_remote_drags_are_never_taken_over() {
        let mut press = CloseButtonPress::default();
        assert!(!press.begin(Some(bounds()), 175.0, 15.0, 1));
        assert!(!press.begin(None, 175.0, 15.0, 0));
        assert!(press.begin(Some(bounds()), 175.0, 15.0, 0));
        press.cancel();
        assert_eq!(press.end(175.0, 15.0), Some(false));
        assert!(press.begin(Some(bounds()), 175.0, 15.0, 0));
        press.release_capture();
        assert!(!press.is_active());
        assert_eq!(press.end(175.0, 15.0), None);
    }
}

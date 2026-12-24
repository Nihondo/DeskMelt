//! Where the window's picture is on the stage (the fit mode of iOS's `RemoteCanvasView`): the whole picture, in the
//! aspect ratio the server reports for the window, centred, with black bars where the stage is wider or taller than it.
//! The stage asks the server to resize the window to its own size, but a window has a smallest size (and a fixed aspect
//! ratio, for some), so the picture often is not the stage's shape: stretching it over the stage distorted it.

use dm_client_core::video_geometry::VideoGeometry;
use dm_protocol::Size;

/// A rectangle in pixels of the stage, from its top-left corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct StageRect {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
}

/// The picture of a window `window_width` × `window_height` (points, or any unit of the same ratio) on a stage of
/// `stage_width` × `stage_height` pixels. A size that is not positive gives the whole stage.
#[uniffi::export]
pub fn stage_content_rect(window_width: f64, window_height: f64, stage_width: i32, stage_height: i32) -> StageRect {
    let (stage_width, stage_height) = (stage_width.max(1), stage_height.max(1));
    if !(window_width.is_finite() && window_height.is_finite() && window_width > 0.0 && window_height > 0.0) {
        return StageRect { left: 0, top: 0, width: stage_width, height: stage_height };
    }
    let rect = VideoGeometry::new(Size::new(window_width, window_height), None)
        .content_rect((stage_width as u32, stage_height as u32));
    StageRect { left: rect.left, top: rect.top, width: rect.right - rect.left, height: rect.bottom - rect.top }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wider_window_than_the_stage_has_bars_above_and_below() {
        // 16:9 into the Retroid's 1334 × 750 (1.78): nearly the whole stage.
        let rect = stage_content_rect(1920.0, 1080.0, 1334, 750);
        assert!(rect.left <= 1 && rect.width >= 1332, "{rect:?}");
        assert!(rect.height <= 750 && rect.height >= 749);
        // 2:1 into a square: bars above and below, centred.
        assert_eq!(stage_content_rect(800.0, 400.0, 600, 600), StageRect { left: 0, top: 150, width: 600, height: 300 });
    }

    #[test]
    fn a_taller_window_than_the_stage_has_bars_at_the_sides() {
        assert_eq!(stage_content_rect(400.0, 800.0, 600, 600), StageRect { left: 150, top: 0, width: 300, height: 600 });
    }

    #[test]
    fn a_window_that_stayed_larger_than_the_stage_keeps_its_aspect_ratio() {
        // The window kept 1162 × 680 pt although the stage asked for 667 × 375 dp: not stretched to the stage.
        let rect = stage_content_rect(1162.0, 680.0, 1334, 750);
        let ratio = f64::from(rect.width) / f64::from(rect.height);
        assert!((ratio - 1162.0 / 680.0).abs() < 0.01, "ratio {ratio}");
        assert!(rect.width <= 1334 && rect.height <= 750);
    }

    #[test]
    fn an_unknown_size_gives_the_whole_stage() {
        let whole = StageRect { left: 0, top: 0, width: 800, height: 480 };
        assert_eq!(stage_content_rect(0.0, 0.0, 800, 480), whole);
        assert_eq!(stage_content_rect(f64::NAN, 100.0, 800, 480), whole);
    }
}

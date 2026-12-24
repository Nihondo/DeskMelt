//! Layout arithmetic of the settings window (`win::settings_window`) without Windows APIs, so it is tested on every
//! platform: how a control follows the window's width and how the page scrolls (`docs/done/w51-settings-resize-scroll.md`).

/// Pixels of a logical value at a DPI (96 = 100 %), rounded to the nearest.
pub fn scale(value: i32, dpi: u32) -> i32 {
    (value * dpi as i32 + 48) / 96
}

/// How a control follows the width of the window: the share of the extra width (the client width beyond the designed
/// one) added to its x position and to its width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anchor {
    pub x: f32,
    pub width: f32,
}

impl Anchor {
    /// Keeps its place and size.
    pub const FIXED: Self = Self { x: 0.0, width: 0.0 };
    /// Moves with the right edge (values, buttons, combo boxes).
    pub const RIGHT: Self = Self { x: 1.0, width: 0.0 };
    /// Keeps the left edge and grows with the window (cards, notes, check boxes, wide fields).
    pub const STRETCH: Self = Self { x: 0.0, width: 1.0 };
    /// The left one of two buttons that share the width.
    pub const HALF_LEFT: Self = Self { x: 0.0, width: 0.5 };
    /// The right one of two buttons that share the width.
    pub const HALF_RIGHT: Self = Self { x: 0.5, width: 0.5 };
}

/// The narrowest a stretched control gets (logical pixels), so a narrow window never gives a negative width.
const MIN_WIDTH: i32 = 24;

/// Pixel frame `[x, y, width, height]` of a control designed at `frame` (logical pixels): scaled to `dpi`, widened or
/// moved by its share of `extra` (physical pixels, negative when the window is narrower than designed) and moved up by
/// `scroll` physical pixels.
pub fn place(frame: [i32; 4], anchor: Anchor, extra: i32, dpi: u32, scroll: i32) -> [i32; 4] {
    let [x, y, width, height] = frame.map(|value| scale(value, dpi));
    let share = |part: f32| (extra as f32 * part).round() as i32;
    [x + share(anchor.x), y - scroll, (width + share(anchor.width)).max(scale(MIN_WIDTH, dpi)), height]
}

/// The vertical scroll state of a page, in physical pixels (`dm_core::settings_scroll`, shared with the client).
pub use dm_core::settings_scroll::Scroll;

/// Height of the content of a page: its lowest bottom edge plus `margin`.
pub fn content_height(bottoms: impl IntoIterator<Item = i32>, margin: i32) -> i32 {
    bottoms.into_iter().max().unwrap_or(0) + margin
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_rounds_to_the_nearest_pixel() {
        assert_eq!(scale(10, 96), 10);
        assert_eq!(scale(10, 144), 15);
        assert_eq!(scale(5, 120), 6); // 6.25
        assert_eq!(scale(7, 144), 11); // 10.5 rounds up
    }

    #[test]
    fn anchors_follow_the_extra_width() {
        let frame = [100, 40, 200, 28];
        assert_eq!(place(frame, Anchor::FIXED, 80, 96, 0), [100, 40, 200, 28]);
        assert_eq!(place(frame, Anchor::RIGHT, 80, 96, 0), [180, 40, 200, 28]);
        assert_eq!(place(frame, Anchor::STRETCH, 80, 96, 0), [100, 40, 280, 28]);
        assert_eq!(place(frame, Anchor::HALF_LEFT, 80, 96, 0), [100, 40, 240, 28]);
        assert_eq!(place(frame, Anchor::HALF_RIGHT, 80, 96, 0), [140, 40, 240, 28]);
    }

    #[test]
    fn two_half_buttons_keep_their_gap_and_edges() {
        // Designed: left [0, 100) and right [112, 212) with a 12 gap; after growing by 40 they still touch the same
        // outer edges (0 and 252) and keep the gap.
        let left = place([0, 0, 100, 30], Anchor::HALF_LEFT, 40, 96, 0);
        let right = place([112, 0, 100, 30], Anchor::HALF_RIGHT, 40, 96, 0);
        assert_eq!(left[0], 0);
        assert_eq!(right[0] + right[2], 252);
        assert_eq!(right[0] - (left[0] + left[2]), 12);
    }

    #[test]
    fn narrow_windows_never_give_a_negative_width() {
        let frame = [0, 0, 100, 30];
        assert_eq!(place(frame, Anchor::STRETCH, -500, 96, 0)[2], 24);
        assert_eq!(place(frame, Anchor::STRETCH, -500, 144, 0)[2], 36);
    }

    #[test]
    fn scrolling_moves_controls_up_and_scales_with_dpi() {
        assert_eq!(place([10, 100, 50, 20], Anchor::FIXED, 0, 144, 60), [15, 90, 75, 30]);
    }

    #[test]
    fn scroll_is_kept_in_range() {
        let scroll = Scroll::new(1000, 400, 900);
        assert_eq!(scroll.pos, 600);
        assert_eq!(scroll.max_pos(), 600);
        assert_eq!(scroll.scrolled_to(-5).pos, 0);
        assert!(scroll.is_needed());
        let short = Scroll::new(300, 400, 50);
        assert_eq!((short.pos, short.max_pos(), short.is_needed()), (0, 0, false));
    }

    #[test]
    fn revealing_moves_as_little_as_possible() {
        let scroll = Scroll::new(1000, 400, 300);
        assert_eq!(scroll.revealing(350, 380), scroll); // already visible
        assert_eq!(scroll.revealing(200, 240).pos, 200); // above: its top becomes the top
        assert_eq!(scroll.revealing(650, 720).pos, 320); // below: its bottom becomes the bottom
        assert_eq!(scroll.revealing(500, 1000).pos, 500); // taller than the page: its top is shown
    }

    #[test]
    fn content_height_adds_the_margin_to_the_lowest_edge() {
        assert_eq!(content_height([120, 560, 300], 24), 584);
        assert_eq!(content_height([], 24), 24);
    }
}

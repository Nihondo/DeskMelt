//! The size of the picture a stream encodes when its window's content changes size often (the IME's candidate
//! windows, W-37). The encoder, the converter and the client's decoder stay as they are while the content fits in the
//! canvas; the client shows only the content's part of it.

/// Canvases grow in steps of this many pixels (a multiple of 16, the encoder's macroblock size, and even for NV12).
pub const STEP: u32 = 64;

/// The canvas, in pixels, for content of `content` pixels, given the canvas in use. The one in use is kept while the
/// content fits in it; otherwise it grows (never shrinks) to hold the content, rounded up to a multiple of `STEP`.
pub fn grow(current: Option<(u32, u32)>, content: (u32, u32)) -> (u32, u32) {
    let round_up = |pixels: u32| pixels.max(1).div_ceil(STEP) * STEP;
    match current {
        Some((width, height)) if content.0 <= width && content.1 <= height => (width, height),
        Some((width, height)) => (round_up(content.0.max(width)), round_up(content.1.max(height))),
        None => (round_up(content.0), round_up(content.1)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_canvas_is_content_rounded_up() {
        assert_eq!(grow(None, (162, 359)), (192, 384));
        assert_eq!(grow(None, (64, 64)), (64, 64));
        assert_eq!(grow(None, (65, 1)), (128, 64));
    }

    #[test]
    fn canvas_is_kept_while_content_fits() {
        assert_eq!(grow(Some((192, 384)), (100, 200)), (192, 384));
        assert_eq!(grow(Some((192, 384)), (192, 384)), (192, 384));
    }

    #[test]
    fn canvas_grows_in_the_dimension_that_overflows_only() {
        assert_eq!(grow(Some((192, 384)), (200, 300)), (256, 384));
        assert_eq!(grow(Some((192, 384)), (150, 390)), (192, 448));
        assert_eq!(grow(Some((192, 384)), (500, 500)), (512, 512));
    }

    #[test]
    fn canvas_is_even_and_a_multiple_of_the_step() {
        for content in [(1, 1), (63, 65), (273, 263), (1000, 7)] {
            let (width, height) = grow(None, content);
            assert_eq!((width % STEP, height % STEP), (0, 0));
            assert!(width >= content.0 && height >= content.1);
        }
    }
}

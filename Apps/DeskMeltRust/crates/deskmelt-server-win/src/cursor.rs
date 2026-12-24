//! The cursor's shape as an image with alpha (`CursorMonitor` on the Mac). Windows draws a cursor onto a background
//! rather than handing out its pixels, so the server draws it on black and on white: a transparent pixel shows the
//! background, an opaque one its own color, and an inverting one (the classic I-beam) the opposite of the background.

/// RGBA pixels from the cursor drawn on black and on white (both BGRA, the same size). Inverting pixels become black
/// with a white outline, so that they show on any color.
pub fn compose(on_black: &[u8], on_white: &[u8], width: usize, height: usize) -> Vec<u8> {
    let count = width * height;
    let mut rgba = vec![0u8; count * 4];
    let mut is_inverting = vec![false; count];
    for index in 0..count {
        let black = &on_black[index * 4..index * 4 + 3];
        let white = &on_white[index * 4..index * 4 + 3];
        // Brighter on black than on white: the pixel inverts what is below it.
        if (0..3).all(|channel| black[channel] > white[channel].saturating_add(127)) {
            is_inverting[index] = true;
            rgba[index * 4 + 3] = 255;
            continue;
        }
        // On black a pixel shows color × alpha; on white also (1 − alpha) × 255.
        let difference: u32 = (0..3).map(|channel| white[channel].saturating_sub(black[channel]) as u32).sum();
        let alpha = 255 - (difference / 3).min(255);
        if alpha == 0 {
            continue;
        }
        for (target, channel) in [(0, 2), (1, 1), (2, 0)] {
            rgba[index * 4 + target] = (black[channel] as u32 * 255 / alpha).min(255) as u8;
        }
        rgba[index * 4 + 3] = alpha as u8;
    }
    for y in 0..height {
        for x in 0..width {
            let index = y * width + x;
            if rgba[index * 4 + 3] != 0 {
                continue;
            }
            let touches_inverting = (y.saturating_sub(1)..=(y + 1).min(height - 1))
                .any(|ny| (x.saturating_sub(1)..=(x + 1).min(width - 1)).any(|nx| is_inverting[ny * width + nx]));
            if touches_inverting {
                rgba[index * 4..index * 4 + 4].copy_from_slice(&[255, 255, 255, 255]);
            }
        }
    }
    rgba
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bgra(pixels: &[[u8; 3]]) -> Vec<u8> {
        pixels.iter().flat_map(|&[b, g, r]| [b, g, r, 0]).collect()
    }

    #[test]
    fn opaque_transparent_and_half() {
        // Red, transparent, half-transparent white.
        let on_black = bgra(&[[0, 0, 255], [0, 0, 0], [128, 128, 128]]);
        let on_white = bgra(&[[0, 0, 255], [255, 255, 255], [255, 255, 255]]);
        let rgba = compose(&on_black, &on_white, 3, 1);
        assert_eq!(&rgba[0..4], &[255, 0, 0, 255]);
        assert_eq!(rgba[7], 0);
        assert_eq!(rgba[11], 128);
        assert!(rgba[8] >= 254);
    }

    #[test]
    fn inverting_pixels_become_black_with_an_outline() {
        // 3 x 3 with an inverting centre.
        let mut on_black = bgra(&[[0, 0, 0]; 9]);
        let mut on_white = bgra(&[[255, 255, 255]; 9]);
        on_black[16..19].copy_from_slice(&[255, 255, 255]);
        on_white[16..19].copy_from_slice(&[0, 0, 0]);
        let rgba = compose(&on_black, &on_white, 3, 3);
        assert_eq!(&rgba[16..20], &[0, 0, 0, 255]);
        assert_eq!(&rgba[0..4], &[255, 255, 255, 255]);
        assert_eq!(&rgba[32..36], &[255, 255, 255, 255]);
    }
}

//! Thumbnails: shrinking a BGRA image by averaging the pixels each output pixel covers.

/// The size that fits `width` x `height` into `max` x `max`, keeping the aspect ratio (never enlarged).
pub fn fitted_size(width: u32, height: u32, max: u32) -> (u32, u32) {
    let longest = width.max(height).max(1);
    if longest <= max {
        return (width.max(1), height.max(1));
    }
    let scale = f64::from(max) / f64::from(longest);
    (((f64::from(width) * scale).round() as u32).max(1), ((f64::from(height) * scale).round() as u32).max(1))
}

/// Box filter from `width` x `height` BGRA (rows without padding) to `target_width` x `target_height`.
pub fn downscale_bgra(width: u32, height: u32, pixels: &[u8], target_width: u32, target_height: u32) -> Vec<u8> {
    let (width, height) = (width as usize, height as usize);
    let (target_width, target_height) = (target_width as usize, target_height as usize);
    let mut output = Vec::with_capacity(target_width * target_height * 4);
    for ty in 0..target_height {
        let (y0, y1) =
            (ty * height / target_height, ((ty + 1) * height / target_height).max(ty * height / target_height + 1));
        for tx in 0..target_width {
            let (x0, x1) =
                (tx * width / target_width, ((tx + 1) * width / target_width).max(tx * width / target_width + 1));
            let mut sums = [0u32; 4];
            for y in y0..y1.min(height) {
                for x in x0..x1.min(width) {
                    let offset = (y * width + x) * 4;
                    for (sum, value) in sums.iter_mut().zip(&pixels[offset..offset + 4]) {
                        *sum += u32::from(*value);
                    }
                }
            }
            let count = ((y1.min(height) - y0) * (x1.min(width) - x0)).max(1) as u32;
            output.extend(sums.map(|sum| (sum / count) as u8));
        }
    }
    output
}

/// A PNG of `width` x `height` BGRA (rows without padding), opaque: the alpha a window capture carries is not part of
/// what the user sees (rounded corners would come out transparent, a layered window invisible).
pub fn png_from_bgra(width: u32, height: u32, pixels: &[u8]) -> Result<Vec<u8>, png::EncodingError> {
    let rgb: Vec<u8> = pixels.as_chunks::<4>().0.iter().flat_map(|pixel| [pixel[2], pixel[1], pixel[0]]).collect();
    dm_core::png::encode_rgb(width, height, &rgb)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_keeps_the_pixels_and_drops_the_alpha() {
        // Red and a transparent blue, as BGRA.
        let png = png_from_bgra(2, 1, &[0, 0, 255, 255, 255, 0, 0, 0]).unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(png)).read_info().unwrap();
        let mut data = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut data).unwrap();
        assert_eq!((info.width, info.height, info.color_type), (2, 1, png::ColorType::Rgb));
        assert_eq!(&data[..6], [255, 0, 0, 0, 0, 255]);
    }

    #[test]
    fn fits_the_longest_side() {
        assert_eq!(fitted_size(1920, 1080, 320), (320, 180));
        assert_eq!(fitted_size(500, 1000, 320), (160, 320));
        assert_eq!(fitted_size(200, 100, 320), (200, 100));
        assert_eq!(fitted_size(10_000, 1, 320), (320, 1));
    }

    #[test]
    fn averages_blocks() {
        // 2 x 2 blocks of a 4 x 2 image: black and white, then mid gray.
        let mut pixels = Vec::new();
        for _ in 0..2 {
            pixels.extend([0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255, 255]);
        }
        assert_eq!(downscale_bgra(4, 2, &pixels, 2, 1), [0, 0, 0, 255, 255, 255, 255, 255]);
        assert_eq!(downscale_bgra(4, 2, &pixels, 1, 1), [127, 127, 127, 255]);
    }
}

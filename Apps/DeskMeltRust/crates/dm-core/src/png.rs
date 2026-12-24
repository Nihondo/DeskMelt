//! PNG in and out, the one copy for every crate (the clipboard, the server's thumbnails and cursors, the Windows client's
//! cursors and icons, the MCP helper's screenshots): pictures are 8-bit RGBA, rows top to bottom without padding.

use std::io::Cursor;

/// A decoded picture: `rgba` holds `width * height * 4` bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rgba {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Any PNG (palette, grey, 16-bit, with or without alpha) as 8-bit RGBA. `accept` sees the header's size before anything
/// is allocated, so that a header asking for gigabytes is refused (`clipboard::is_image_size_allowed`).
pub fn decode_rgba(bytes: &[u8], accept: impl Fn(u32, u32) -> bool) -> Result<Rgba, String> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|e| format!("invalid PNG header: {e}"))?;
    let (width, height) = (reader.info().width, reader.info().height);
    if !accept(width, height) {
        return Err(format!("PNG too large: {width}x{height}"));
    }
    let size = reader.output_buffer_size().ok_or_else(|| "PNG image buffer size overflow".to_string())?;
    let mut raw = vec![0u8; size];
    let info = reader.next_frame(&mut raw).map_err(|e| format!("failed to decode PNG frame: {e}"))?;
    raw.truncate(info.buffer_size());
    if info.bit_depth != png::BitDepth::Eight {
        return Err(format!("unsupported PNG bit depth {:?}", info.bit_depth));
    }
    let rgba = match info.color_type {
        png::ColorType::Rgba => raw,
        png::ColorType::Rgb => raw.as_chunks::<3>().0.iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => raw.as_chunks::<2>().0.iter().flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        png::ColorType::Grayscale => raw.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return Err("unexpected indexed PNG after EXPAND transformation".into()),
    };
    Ok(Rgba { width: info.width, height: info.height, rgba })
}

/// RGBA as a PNG with alpha.
pub fn encode_rgba(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, png::EncodingError> {
    encode(width, height, png::ColorType::Rgba, rgba)
}

/// RGB (three bytes a pixel) as an opaque PNG.
pub fn encode_rgb(width: u32, height: u32, rgb: &[u8]) -> Result<Vec<u8>, png::EncodingError> {
    encode(width, height, png::ColorType::Rgb, rgb)
}

/// RGBA as a PNG without alpha when every pixel is opaque (smaller), with it otherwise.
pub fn encode_rgba_compact(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, png::EncodingError> {
    if rgba.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 255) {
        let rgb: Vec<u8> = rgba.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
        encode_rgb(width, height, &rgb)
    } else {
        encode_rgba(width, height, rgba)
    }
}

fn encode(width: u32, height: u32, color: png::ColorType, data: &[u8]) -> Result<Vec<u8>, png::EncodingError> {
    let mut output = Vec::new();
    let mut encoder = png::Encoder::new(&mut output, width, height);
    encoder.set_color(color);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(data)?;
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_colour_type_comes_back_as_rgba() {
        let rgba = [10, 20, 30, 255, 40, 50, 60, 128];
        let back = decode_rgba(&encode_rgba(2, 1, &rgba).unwrap(), |_, _| true).unwrap();
        assert_eq!((back.width, back.height, back.rgba), (2, 1, rgba.to_vec()));
        let back = decode_rgba(&encode_rgb(1, 1, &[1, 2, 3]).unwrap(), |_, _| true).unwrap();
        assert_eq!(back.rgba, vec![1, 2, 3, 255]);
        let grey = encode(2, 1, png::ColorType::GrayscaleAlpha, &[7, 200, 9, 100]).unwrap();
        assert_eq!(decode_rgba(&grey, |_, _| true).unwrap().rgba, vec![7, 7, 7, 200, 9, 9, 9, 100]);
    }

    #[test]
    fn a_compact_png_drops_alpha_only_when_every_pixel_is_opaque() {
        let opaque = encode_rgba_compact(1, 1, &[1, 2, 3, 255]).unwrap();
        let mut decoder = png::Decoder::new(Cursor::new(&opaque[..]));
        decoder.set_transformations(png::Transformations::IDENTITY);
        assert_eq!(decoder.read_info().unwrap().info().color_type, png::ColorType::Rgb);
        let clear = encode_rgba_compact(1, 1, &[1, 2, 3, 4]).unwrap();
        assert_eq!(decode_rgba(&clear, |_, _| true).unwrap().rgba, vec![1, 2, 3, 4]);
    }

    #[test]
    fn a_refused_size_is_not_decoded() {
        let png = encode_rgba(4, 4, &[0; 64]).unwrap();
        assert!(decode_rgba(&png, |w, h| w * h <= 4).is_err());
        assert!(decode_rgba(b"not a png", |_, _| true).is_err());
    }
}

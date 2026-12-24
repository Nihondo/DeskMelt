//! Clipboard contents between the client's UTIs and Windows' formats, without Windows APIs: text line endings, and
//! images as PNG on the wire and as device-independent bitmaps (`CF_DIB`) for Windows apps that read nothing else.


pub const TEXT: &str = "public.utf8-plain-text";
pub const RTF: &str = "public.rtf";
pub const PNG: &str = "public.png";
/// What the Mac's pasteboard holds for an image that has no PNG (a copy from Preview, for one).
pub const TIFF: &str = "public.tiff";

/// The most pixels of a picture that is decoded for the clipboard (64 Mpixel, 256 MiB as RGBA: an 8K screenshot is 33).
/// A header that declares more is refused before its buffer is allocated: an allocation that fails aborts the process.
pub const MAX_IMAGE_PIXELS: u64 = 64 * 1024 * 1024;

/// Whether a picture of this size may be decoded ([`MAX_IMAGE_PIXELS`]).
pub fn is_image_size_allowed(width: u32, height: u32) -> bool {
    u64::from(width) * u64::from(height) <= MAX_IMAGE_PIXELS
}

/// The TIFF to convert for Windows, which has no TIFF clipboard format: the contents' TIFF when they have one and no PNG
/// (a PNG is taken as it is, so the same picture is not written twice).
pub fn tiff_to_convert(content: &dm_protocol::ClipboardContent) -> Option<&[u8]> {
    if content.representations.iter().any(|representation| representation.uti == PNG) {
        return None;
    }
    content.representations.iter().find(|representation| representation.uti == TIFF).map(|representation| representation.data.as_slice())
}

/// Stops the clipboard from going round in circles. A client that runs on the server's own PC writes what it is sent to
/// the same clipboard the server watches, which looks like a change made by someone else; the server would send it back,
/// the client would write it again, and so on without end. The filter remembers the last contents that were sent or
/// written and lets only different ones through. Order of the representations does not matter.
#[derive(Debug, Default)]
pub struct EchoFilter {
    last: Option<Vec<(String, Vec<u8>)>>,
}

impl EchoFilter {
    /// For statics.
    pub const fn new() -> Self {
        Self { last: None }
    }

    fn key(content: &dm_protocol::ClipboardContent) -> Vec<(String, Vec<u8>)> {
        let mut key: Vec<(String, Vec<u8>)> =
            content.representations.iter().map(|r| (r.uti.clone(), r.data.clone())).collect();
        key.sort();
        key
    }

    /// These contents were written to the clipboard by us.
    pub fn written(&mut self, content: &dm_protocol::ClipboardContent) {
        self.last = Some(Self::key(content));
    }

    /// Whether the contents the clipboard now holds are news; they are remembered as the last ones.
    pub fn is_new(&mut self, content: &dm_protocol::ClipboardContent) -> bool {
        let key = Self::key(content);
        if self.last.as_ref() == Some(&key) {
            return false;
        }
        self.last = Some(key);
        true
    }
}

/// Windows text (CRLF) as the client's (LF).
pub fn text_from_windows(text: &str) -> String {
    text.replace("\r\n", "\n")
}

/// The client's text as Windows apps expect it (CRLF).
pub fn text_for_windows(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\n', "\r\n")
}

/// A `CF_DIB` / `CF_DIBV5` (BITMAPINFOHEADER or V5 header, then pixels) as PNG. 24- and 32-bit uncompressed or
/// bit-field bitmaps only, which is what screenshots and browsers put there.
pub fn png_from_dib(dib: &[u8]) -> Option<Vec<u8>> {
    let read_u32 =
        |offset: usize| dib.get(offset..offset + 4).map(|bytes| u32::from_le_bytes(bytes.try_into().unwrap()));
    let read_i32 = |offset: usize| read_u32(offset).map(|value| value as i32);
    let header_size = read_u32(0)? as usize;
    let width = read_i32(4)?;
    let height = read_i32(8)?;
    let bits = u16::from_le_bytes(dib.get(14..16)?.try_into().ok()?);
    let compression = read_u32(16)?;
    let colors_used = read_u32(32)? as usize;
    // BI_RGB (0) or BI_BITFIELDS (3); a plain BITMAPINFOHEADER with bit fields is followed by three masks.
    if width <= 0 || height == 0 || !matches!(bits, 24 | 32) || !matches!(compression, 0 | 3) {
        return None;
    }
    let masks = if compression == 3 && header_size == 40 { 12 } else { 0 };
    let pixels_start = header_size + masks + colors_used * 4;
    let (width, rows) = (width as usize, height.unsigned_abs() as usize);
    let bytes_per_pixel = usize::from(bits / 8);
    let stride = (width * bytes_per_pixel).div_ceil(4) * 4;
    let pixels = dib.get(pixels_start..pixels_start + stride * rows)?;
    let has_alpha = bits == 32 && pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0);
    let mut rgba = Vec::with_capacity(width * rows * 4);
    for row in 0..rows {
        // Positive heights are stored bottom-up.
        let source_row = if height > 0 { rows - 1 - row } else { row };
        let line = &pixels[source_row * stride..source_row * stride + width * bytes_per_pixel];
        for pixel in line.chunks_exact(bytes_per_pixel) {
            let alpha = if has_alpha { pixel[3] } else { 255 };
            rgba.extend_from_slice(&[pixel[2], pixel[1], pixel[0], alpha]);
        }
    }
    encode_png(width as u32, rows as u32, &rgba)
}

/// A PNG as a 32-bit bottom-up `CF_DIB`.
pub fn dib_from_png(png_data: &[u8]) -> Option<Vec<u8>> {
    let picture = crate::png::decode_rgba(png_data, is_image_size_allowed).ok()?;
    let (width, height) = (picture.width as usize, picture.height as usize);
    let mut dib = Vec::with_capacity(40 + width * height * 4);
    for value in [40u32, width as u32, height as u32] {
        dib.extend_from_slice(&value.to_le_bytes());
    }
    dib.extend_from_slice(&1u16.to_le_bytes());
    dib.extend_from_slice(&32u16.to_le_bytes());
    for value in [0u32, (width * height * 4) as u32, 2835, 2835, 0, 0] {
        dib.extend_from_slice(&value.to_le_bytes());
    }
    for row in (0..height).rev() {
        for pixel in picture.rgba[row * width * 4..][..width * 4].as_chunks::<4>().0 {
            dib.extend_from_slice(&[pixel[2], pixel[1], pixel[0], pixel[3]]);
        }
    }
    Some(dib)
}

pub fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    crate::png::encode_rgba(width, height, rgba).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn image_size_limit_refuses_a_header_that_asks_for_gigabytes() {
        assert!(is_image_size_allowed(7680, 4320));
        assert!(is_image_size_allowed(8192, 8192));
        assert!(!is_image_size_allowed(65535, 65535));
        assert!(!is_image_size_allowed(u32::MAX, u32::MAX));
    }

    fn content(items: &[(&str, &str)]) -> dm_protocol::ClipboardContent {
        dm_protocol::ClipboardContent {
            representations: items
                .iter()
                .map(|(uti, data)| dm_protocol::ClipboardRepresentation { uti: (*uti).into(), data: data.as_bytes().to_vec() })
                .collect(),
        }
    }

    #[test]
    fn a_tiff_is_converted_only_when_there_is_no_png() {
        assert_eq!(tiff_to_convert(&content(&[(TEXT, "a"), (TIFF, "tiff")])), Some(b"tiff".as_slice()));
        assert_eq!(tiff_to_convert(&content(&[(TIFF, "tiff"), (PNG, "png")])), None, "the PNG is used instead");
        assert_eq!(tiff_to_convert(&content(&[(TEXT, "a")])), None);
    }

    #[test]
    fn what_we_wrote_is_not_sent_back_and_a_change_is() {
        let mut filter = EchoFilter::default();
        let sent_to_us = content(&[(TEXT, "hello"), (RTF, "{\\rtf1}")]);
        filter.written(&sent_to_us);
        // The clipboard listener reads it back, with the representations in another order.
        assert!(!filter.is_new(&content(&[(RTF, "{\\rtf1}"), (TEXT, "hello")])));
        // Someone copies something else: sent once, then it is the last contents too.
        assert!(filter.is_new(&content(&[(TEXT, "other")])));
        assert!(!filter.is_new(&content(&[(TEXT, "other")])));
        // Copying the first text again is a change again.
        assert!(filter.is_new(&content(&[(TEXT, "hello"), (RTF, "{\\rtf1}")])));
    }

    #[test]
    fn text_survives_the_round_trip_through_windows() {
        let sent = "line one\nline two";
        assert_eq!(text_from_windows(&text_for_windows(sent)), sent);
    }

    #[test]
    fn text_line_endings() {
        assert_eq!(text_for_windows("a\nb\r\nc"), "a\r\nb\r\nc");
        assert_eq!(text_from_windows("a\r\nb\nc"), "a\nb\nc");
    }

    #[test]
    fn images_survive_png_dib_png() {
        // 3 x 2: red, green, blue / white, half-transparent black, transparent.
        let rgba = [
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, //
            255, 255, 255, 255, 0, 0, 0, 128, 0, 0, 0, 0,
        ];
        let png = encode_png(3, 2, &rgba).unwrap();
        let dib = dib_from_png(&png).unwrap();
        assert_eq!(dib.len(), 40 + 3 * 2 * 4);
        // Bottom-up: the first stored row is white, black, transparent, in BGRA.
        assert_eq!(&dib[40..44], &[255, 255, 255, 255]);
        let back = png_from_dib(&dib).unwrap();
        let mut decoder = png::Decoder::new(Cursor::new(back));
        decoder.set_transformations(png::Transformations::normalize_to_color8());
        let mut reader = decoder.read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut pixels).unwrap();
        assert_eq!(pixels, rgba);
    }

    #[test]
    fn opaque_bitmaps_without_alpha() {
        // 2 x 1, 24-bit, top-down, rows padded to four bytes.
        let mut dib = Vec::new();
        for value in [40u32, 2, (-1i32) as u32] {
            dib.extend_from_slice(&value.to_le_bytes());
        }
        dib.extend_from_slice(&[1, 0, 24, 0]);
        dib.extend_from_slice(&[0; 24]);
        dib.extend_from_slice(&[0, 0, 255, 255, 0, 0, 0, 0]); // red, blue, padding
        let png = png_from_dib(&dib).unwrap();
        let mut reader = png::Decoder::new(Cursor::new(png)).read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut pixels).unwrap();
        assert_eq!(pixels, [255, 0, 0, 255, 0, 0, 255, 255]);
    }
}

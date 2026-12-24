//! The remote pointer's shape as a Windows cursor: the server sends a PNG (twice the points on a Retina Mac) with its
//! hot spot in points; it is scaled to the size this window's DPI gives those points and made with `CreateIconIndirect`.

use dm_protocol::CursorImage;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS, DeleteObject, GetDC, ReleaseDC,
};
use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, DestroyIcon, HCURSOR, HICON, ICONINFO};

/// A cursor this window owns; destroyed when dropped.
pub struct Cursor {
    handle: HCURSOR,
}

impl Cursor {
    pub fn handle(&self) -> HCURSOR {
        self.handle
    }
}

impl Drop for Cursor {
    fn drop(&mut self) {
        let _ = unsafe { DestroyIcon(HICON(self.handle.0)) };
    }
}

/// RGBA, 8 bits per channel, straight alpha.
struct Picture {
    width: usize,
    height: usize,
    pixels: Vec<u8>,
}

fn decode(png_data: &[u8]) -> Option<Picture> {
    let picture = dm_core::png::decode_rgba(png_data, |_, _| true).ok()?;
    Some(Picture { width: picture.width as usize, height: picture.height as usize, pixels: picture.rgba })
}

/// Bilinear scaling on premultiplied colour (so that transparent pixels do not bleed their colour), back to straight alpha.
fn scale(picture: &Picture, width: usize, height: usize) -> Vec<u8> {
    if (picture.width, picture.height) == (width, height) {
        return picture.pixels.clone();
    }
    let sample = |x: usize, y: usize| -> [f32; 4] {
        let at = (y.min(picture.height - 1) * picture.width + x.min(picture.width - 1)) * 4;
        let p = &picture.pixels[at..at + 4];
        let alpha = f32::from(p[3]) / 255.0;
        [f32::from(p[0]) * alpha, f32::from(p[1]) * alpha, f32::from(p[2]) * alpha, alpha]
    };
    let mut output = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        let source_y = ((y as f32 + 0.5) * picture.height as f32 / height as f32 - 0.5).max(0.0);
        let (y0, fy) = (source_y.floor() as usize, source_y.fract());
        for x in 0..width {
            let source_x = ((x as f32 + 0.5) * picture.width as f32 / width as f32 - 0.5).max(0.0);
            let (x0, fx) = (source_x.floor() as usize, source_x.fract());
            let (a, b, c, d) = (sample(x0, y0), sample(x0 + 1, y0), sample(x0, y0 + 1), sample(x0 + 1, y0 + 1));
            let mix = |i: usize| (a[i] * (1.0 - fx) + b[i] * fx) * (1.0 - fy) + (c[i] * (1.0 - fx) + d[i] * fx) * fy;
            let alpha = mix(3);
            let un = |i: usize| if alpha > 0.0 { (mix(i) / alpha).round().clamp(0.0, 255.0) as u8 } else { 0 };
            output.extend_from_slice(&[un(0), un(1), un(2), (alpha * 255.0).round().clamp(0.0, 255.0) as u8]);
        }
    }
    output
}

/// A colour bitmap and an empty mask made into an icon (or, with `hot_spot`, a cursor).
fn build_icon(rgba: &[u8], width: usize, height: usize, hot_spot: Option<(u32, u32)>) -> Option<HICON> {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            biHeight: -(height as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    unsafe {
        let screen = GetDC(None);
        let mut bits = std::ptr::null_mut();
        let color = CreateDIBSection(Some(screen), &info, DIB_RGB_COLORS, &mut bits, None, 0);
        ReleaseDC(None, screen);
        let color = color.ok()?;
        let target = std::slice::from_raw_parts_mut(bits as *mut u8, width * height * 4);
        for (out, pixel) in target.as_chunks_mut::<4>().0.iter_mut().zip(rgba.as_chunks::<4>().0) {
            out.copy_from_slice(&[pixel[2], pixel[1], pixel[0], pixel[3]]);
        }
        let mask = CreateBitmap(width as i32, height as i32, 1, 1, None);
        let (hot_x, hot_y) = hot_spot.unwrap_or((0, 0));
        let icon_info = ICONINFO { fIcon: hot_spot.is_none().into(), xHotspot: hot_x, yHotspot: hot_y, hbmMask: mask, hbmColor: color };
        let icon = CreateIconIndirect(&icon_info);
        let _ = DeleteObject(color.into());
        let _ = DeleteObject(mask.into());
        icon.ok()
    }
}

/// A cursor for `image` at this window scale (1.0 is 96 DPI).
pub fn make(image: &CursorImage, window_scale: f32) -> Option<Cursor> {
    let picture = decode(&image.png)?;
    let width = ((image.size.width as f32 * window_scale).round() as usize).clamp(8, 256);
    let height = ((image.size.height as f32 * window_scale).round() as usize).clamp(8, 256);
    let rgba = scale(&picture, width, height);
    let hot_x = (image.hot_spot.x as f32 * window_scale).round().clamp(0.0, width as f32 - 1.0) as u32;
    let hot_y = (image.hot_spot.y as f32 * window_scale).round().clamp(0.0, height as f32 - 1.0) as u32;
    build_icon(&rgba, width, height, Some((hot_x, hot_y))).map(|icon| Cursor { handle: HCURSOR(icon.0) })
}

/// A window icon of `size` pixels square from an app's PNG (the caller destroys it).
pub fn make_icon(png_data: &[u8], size: usize) -> Option<HICON> {
    let picture = decode(png_data)?;
    let rgba = scale(&picture, size, size);
    build_icon(&rgba, size, size, None)
}

/// One 256px PNG-backed ICO for a pinned app (the same premultiplied scaling as its live icon).
pub fn ico(png_data: &[u8]) -> Option<Vec<u8>> {
    let picture = decode(png_data)?;
    if picture.width == 0 || picture.height == 0 { return None; }
    let pixels = scale(&picture, 256, 256);
    let mut png = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png, 256, 256);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header().ok()?.write_image_data(&pixels).ok()?;
    }
    let mut ico = vec![0, 0, 1, 0, 1, 0, 0, 0, 0, 0, 1, 0, 32, 0];
    ico.extend_from_slice(&(png.len() as u32).to_le_bytes());
    ico.extend_from_slice(&22u32.to_le_bytes());
    ico.extend_from_slice(&png);
    Some(ico)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(width: usize, height: usize, pixel: [u8; 4]) -> Picture {
        Picture { width, height, pixels: pixel.repeat(width * height) }
    }

    #[test]
    fn scaling_keeps_a_flat_colour_and_its_alpha() {
        let scaled = scale(&picture(4, 4, [10, 200, 30, 128]), 6, 6);
        assert_eq!(scaled.len(), 6 * 6 * 4);
        assert!(scaled.as_chunks::<4>().0.iter().all(|p| p == &[10, 200, 30, 128]));
    }

    #[test]
    fn the_size_that_is_already_right_is_left_alone() {
        let source = picture(3, 2, [1, 2, 3, 4]);
        assert_eq!(scale(&source, 3, 2), source.pixels);
    }

    #[test]
    fn a_transparent_pixel_does_not_bleed_its_colour() {
        // Left half opaque white, right half transparent black-ish noise: halving keeps white where there is alpha.
        let mut source = picture(4, 1, [255, 255, 255, 255]);
        source.pixels[8..].copy_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0]);
        let scaled = scale(&source, 2, 1);
        assert_eq!(&scaled[0..4], [255, 255, 255, 255]);
        // The right pixel is fully transparent.
        assert_eq!(scaled[7], 0);
        // And no pixel is a dark fringe: wherever alpha is not 0 the colour is white.
        assert!(scaled.as_chunks::<4>().0.iter().all(|p| p[3] == 0 || p[..3] == [255, 255, 255]));
    }

    #[test]
    fn pinned_ico_has_a_persistent_png_image_with_straight_alpha() {
        let mut png = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut png, 2, 2);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.write_header().unwrap().write_image_data(&[10, 200, 30, 128].repeat(4)).unwrap();
        }
        let bytes = ico(&png).unwrap();
        assert_eq!(&bytes[..6], &[0, 0, 1, 0, 1, 0]);
        assert_eq!(u32::from_le_bytes(bytes[18..22].try_into().unwrap()), 22);
        assert_eq!(u32::from_le_bytes(bytes[14..18].try_into().unwrap()) as usize, bytes.len() - 22);
        let decoded = decode(&bytes[22..]).unwrap();
        assert_eq!((decoded.width, decoded.height), (256, 256));
        assert!(decoded.pixels.as_chunks::<4>().0.iter().all(|pixel| pixel == &[10, 200, 30, 128]));
        assert!(ico(b"not a PNG").is_none());
    }

}

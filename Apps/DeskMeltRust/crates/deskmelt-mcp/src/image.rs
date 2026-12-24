//! PNG decoding, region cropping, area-average downscaling, and PNG re-encoding.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::Serialize;

use crate::geometry::PixelRegion;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RgbaImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct ProcessedPng {
    pub png: Vec<u8>,
    pub rgba: RgbaImage,
    pub width: u32,
    pub height: u32,
    pub full_width: u32,
    pub full_height: u32,
    pub norm_origin_x: f64,
    pub norm_origin_y: f64,
    pub norm_width: f64,
    pub norm_height: f64,
}

pub fn decode_png(bytes: &[u8]) -> Result<RgbaImage, String> {
    let picture = dm_core::png::decode_rgba(bytes, |_, _| true)?;
    Ok(RgbaImage { width: picture.width, height: picture.height, rgba: picture.rgba })
}

pub type NormRect = (f64, f64, f64, f64);

pub fn encode_png(image: &RgbaImage) -> Result<Vec<u8>, String> {
    dm_core::png::encode_rgba_compact(image.width, image.height, &image.rgba).map_err(|e| format!("PNG encode error: {e}"))
}

pub fn crop_normalized(image: &RgbaImage, nx: f64, ny: f64, nw: f64, nh: f64) -> Result<(RgbaImage, NormRect), String> {
    if image.width == 0 || image.height == 0 {
        return Err("cannot crop an empty image".into());
    }
    let w = image.width;
    let h = image.height;
    let cx = ((nx * w as f64).floor() as i64).clamp(0, w as i64 - 1) as u32;
    let cy = ((ny * h as f64).floor() as i64).clamp(0, h as i64 - 1) as u32;
    let cw = ((nw * w as f64).round() as u32).max(1).min(w - cx);
    let ch = ((nh * h as f64).round() as u32).max(1).min(h - cy);

    let mut out = Vec::with_capacity((cw as usize) * (ch as usize) * 4);
    let src_stride = (w as usize) * 4;
    let row_bytes = (cw as usize) * 4;
    for row in 0..ch {
        let start = ((cy + row) as usize) * src_stride + (cx as usize) * 4;
        out.extend_from_slice(&image.rgba[start..start + row_bytes]);
    }
    let actual = (
        cx as f64 / w as f64,
        cy as f64 / h as f64,
        cw as f64 / w as f64,
        ch as f64 / h as f64,
    );
    Ok((RgbaImage { width: cw, height: ch, rgba: out }, actual))
}

pub fn target_dimensions(width: u32, height: u32, max_dimension: u32) -> (u32, u32) {
    let long = width.max(height);
    if max_dimension == 0 || long <= max_dimension {
        return (width, height);
    }
    let scale = max_dimension as f64 / long as f64;
    let dst_w = ((width as f64 * scale).round() as u32).max(1);
    let dst_h = ((height as f64 * scale).round() as u32).max(1);
    (dst_w, dst_h)
}

/// Area-average downscaling (exact box filter over overlapping source pixel fractions).
pub fn downscale_area_average(image: &RgbaImage, max_dimension: u32) -> RgbaImage {
    let (dst_w, dst_h) = target_dimensions(image.width, image.height, max_dimension);
    if dst_w == image.width && dst_h == image.height {
        return image.clone();
    }
    let src_w = image.width as usize;
    let src_h = image.height as usize;
    let mut out = vec![0u8; (dst_w as usize) * (dst_h as usize) * 4];

    let x_scale = image.width as f64 / dst_w as f64;
    let y_scale = image.height as f64 / dst_h as f64;

    for dy in 0..dst_h as usize {
        let sy0 = dy as f64 * y_scale;
        let sy1 = (dy + 1) as f64 * y_scale;
        let iy0 = (sy0.floor() as usize).min(src_h - 1);
        let iy1 = ((sy1.ceil() as usize).saturating_sub(1)).min(src_h - 1);

        for dx in 0..dst_w as usize {
            let sx0 = dx as f64 * x_scale;
            let sx1 = (dx + 1) as f64 * x_scale;
            let ix0 = (sx0.floor() as usize).min(src_w - 1);
            let ix1 = ((sx1.ceil() as usize).saturating_sub(1)).min(src_w - 1);

            let (mut sum_r, mut sum_g, mut sum_b, mut sum_a, mut total_w) = (0.0, 0.0, 0.0, 0.0, 0.0);
            for sy in iy0..=iy1 {
                let wy = (sy1.min((sy + 1) as f64) - sy0.max(sy as f64)).max(0.0);
                let row_offset = sy * src_w * 4;
                for sx in ix0..=ix1 {
                    let wx = (sx1.min((sx + 1) as f64) - sx0.max(sx as f64)).max(0.0);
                    let w = wx * wy;
                    let idx = row_offset + sx * 4;
                    sum_r += image.rgba[idx] as f64 * w;
                    sum_g += image.rgba[idx + 1] as f64 * w;
                    sum_b += image.rgba[idx + 2] as f64 * w;
                    sum_a += image.rgba[idx + 3] as f64 * w;
                    total_w += w;
                }
            }
            let dst_idx = (dy * dst_w as usize + dx) * 4;
            if total_w > 0.0 {
                out[dst_idx] = (sum_r / total_w).round().clamp(0.0, 255.0) as u8;
                out[dst_idx + 1] = (sum_g / total_w).round().clamp(0.0, 255.0) as u8;
                out[dst_idx + 2] = (sum_b / total_w).round().clamp(0.0, 255.0) as u8;
                out[dst_idx + 3] = (sum_a / total_w).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    RgbaImage { width: dst_w, height: dst_h, rgba: out }
}

pub fn process_rgba_screenshot(
    decoded: RgbaImage,
    crop_norm: Option<(f64, f64, f64, f64)>,
    max_dimension: u32,
) -> Result<ProcessedPng, String> {
    let (full_width, full_height) = (decoded.width, decoded.height);
    let (cropped, (nx, ny, nw, nh)) = match crop_norm {
        Some((x, y, w, h)) => crop_normalized(&decoded, x, y, w, h)?,
        None => (decoded, (0.0, 0.0, 1.0, 1.0)),
    };
    let scaled = downscale_area_average(&cropped, max_dimension);
    let (width, height) = (scaled.width, scaled.height);
    let png = encode_png(&scaled)?;
    Ok(ProcessedPng {
        png,
        rgba: scaled,
        width,
        height,
        full_width,
        full_height,
        norm_origin_x: nx,
        norm_origin_y: ny,
        norm_width: nw,
        norm_height: nh,
    })
}

pub fn process_screenshot(
    raw_png: &[u8],
    crop_norm: Option<(f64, f64, f64, f64)>,
    max_dimension: u32,
) -> Result<ProcessedPng, String> {
    let decoded = decode_png(raw_png)?;
    process_rgba_screenshot(decoded, crop_norm, max_dimension)
}

pub fn encode_base64(bytes: &[u8]) -> String {
    STANDARD.encode(bytes)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IntRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NormalizedRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageDiffReport {
    pub width: u32,
    pub height: u32,
    pub region_used: IntRect,
    pub threshold: u8,
    pub changed: bool,
    pub changed_pixels: u64,
    pub total_pixels: u64,
    pub changed_ratio: f64,
    pub mean_abs_diff: f64,
    pub max_channel_diff: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diff_region: Option<IntRect>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diff_norm_region: Option<NormalizedRect>,
    pub mean_rgb_a: [u8; 3],
    pub mean_rgb_b: [u8; 3],
}

/// Compares two RGBA screenshots pixel-by-pixel over the optional pixel `region`.
pub fn compare_rgba(
    a: &RgbaImage,
    b: &RgbaImage,
    region: Option<PixelRegion>,
    threshold: u8,
) -> Result<ImageDiffReport, String> {
    if a.width != b.width || a.height != b.height {
        return Err(format!(
            "screenshot dimensions differ: A is {}x{}, B is {}x{}",
            a.width, a.height, b.width, b.height
        ));
    }
    if a.width == 0 || a.height == 0 {
        return Err("cannot compare empty screenshots".into());
    }

    let (x0, y0, x1, y1) = match region {
        Some(r) => {
            if !r.x.is_finite() || !r.y.is_finite() || !r.width.is_finite() || !r.height.is_finite()
            {
                return Err("compare region coordinates must be finite".into());
            }
            if r.width <= 0.0 || r.height <= 0.0 {
                return Err("compare region width and height must be positive".into());
            }
            if r.x >= a.width as f64
                || r.y >= a.height as f64
                || r.x + r.width <= 0.0
                || r.y + r.height <= 0.0
            {
                return Err(format!(
                    "compare region lies outside {}x{} image",
                    a.width, a.height
                ));
            }
            let x0 = (r.x.floor() as i64).clamp(0, a.width as i64 - 1) as u32;
            let y0 = (r.y.floor() as i64).clamp(0, a.height as i64 - 1) as u32;
            let x1 = ((r.x + r.width).ceil() as i64).clamp((x0 + 1) as i64, a.width as i64) as u32;
            let y1 =
                ((r.y + r.height).ceil() as i64).clamp((y0 + 1) as i64, a.height as i64) as u32;
            (x0, y0, x1, y1)
        }
        None => (0, 0, a.width, a.height),
    };

    let rw = x1 - x0;
    let rh = y1 - y0;
    let total_pixels = (rw as u64) * (rh as u64);
    let stride = (a.width as usize) * 4;

    let mut changed_pixels = 0u64;
    let mut sum_abs_diff = 0u64;
    let mut max_channel_diff = 0u8;
    let mut min_dx = u32::MAX;
    let mut min_dy = u32::MAX;
    let mut max_dx = 0u32;
    let mut max_dy = 0u32;
    let mut sum_rgb_a = [0u64; 3];
    let mut sum_rgb_b = [0u64; 3];

    for y in y0..y1 {
        let row = (y as usize) * stride;
        for x in x0..x1 {
            let idx = row + (x as usize) * 4;
            let pa = &a.rgba[idx..idx + 4];
            let pb = &b.rgba[idx..idx + 4];
            for ch in 0..3 {
                sum_rgb_a[ch] += pa[ch] as u64;
                sum_rgb_b[ch] += pb[ch] as u64;
            }
            let dr = pa[0].abs_diff(pb[0]);
            let dg = pa[1].abs_diff(pb[1]);
            let db = pa[2].abs_diff(pb[2]);
            let da = pa[3].abs_diff(pb[3]);
            sum_abs_diff += dr as u64 + dg as u64 + db as u64 + da as u64;
            let px_max = dr.max(dg).max(db).max(da);
            if px_max > max_channel_diff {
                max_channel_diff = px_max;
            }
            if px_max > threshold {
                changed_pixels += 1;
                min_dx = min_dx.min(x);
                min_dy = min_dy.min(y);
                max_dx = max_dx.max(x);
                max_dy = max_dy.max(y);
            }
        }
    }

    let diff_region = (changed_pixels > 0).then(|| IntRect {
        x: min_dx,
        y: min_dy,
        width: max_dx - min_dx + 1,
        height: max_dy - min_dy + 1,
    });
    let diff_norm_region = diff_region.map(|d| NormalizedRect {
        x: d.x as f64 / a.width as f64,
        y: d.y as f64 / a.height as f64,
        width: d.width as f64 / a.width as f64,
        height: d.height as f64 / a.height as f64,
    });

    Ok(ImageDiffReport {
        width: a.width,
        height: a.height,
        region_used: IntRect {
            x: x0,
            y: y0,
            width: rw,
            height: rh,
        },
        threshold,
        changed: changed_pixels > 0,
        changed_pixels,
        total_pixels,
        changed_ratio: changed_pixels as f64 / total_pixels as f64,
        mean_abs_diff: sum_abs_diff as f64 / (total_pixels as f64 * 4.0 * 255.0),
        max_channel_diff,
        diff_region,
        diff_norm_region,
        mean_rgb_a: [
            (sum_rgb_a[0] / total_pixels) as u8,
            (sum_rgb_a[1] / total_pixels) as u8,
            (sum_rgb_a[2] / total_pixels) as u8,
        ],
        mean_rgb_b: [
            (sum_rgb_b[0] / total_pixels) as u8,
            (sum_rgb_b[1] / total_pixels) as u8,
            (sum_rgb_b[2] / total_pixels) as u8,
        ],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid_quad_4x4() -> RgbaImage {
        // Top-left 2x2: red(200,0,0), top-right 2x2: green(0,200,0)
        // Bottom-left 2x2: blue(0,0,200), bottom-right 2x2: white(200,200,200)
        let mut rgba = Vec::with_capacity(4 * 4 * 4);
        for y in 0..4 {
            for x in 0..4 {
                let px = match (x < 2, y < 2) {
                    (true, true) => [200, 0, 0, 255],
                    (false, true) => [0, 200, 0, 255],
                    (true, false) => [0, 0, 200, 255],
                    (false, false) => [200, 200, 200, 255],
                };
                rgba.extend_from_slice(&px);
            }
        }
        RgbaImage { width: 4, height: 4, rgba }
    }

    #[test]
    fn downscales_with_exact_area_average() {
        let img = solid_quad_4x4();
        let raw = encode_png(&img).unwrap();
        let processed = process_screenshot(&raw, None, 2).unwrap();
        assert_eq!((processed.width, processed.height), (2, 2));
        assert_eq!((processed.full_width, processed.full_height), (4, 4));
        let decoded = decode_png(&processed.png).unwrap();
        assert_eq!(&decoded.rgba[0..4], &[200, 0, 0, 255]);
        assert_eq!(&decoded.rgba[4..8], &[0, 200, 0, 255]);
        assert_eq!(&decoded.rgba[8..12], &[0, 0, 200, 255]);
        assert_eq!(&decoded.rgba[12..16], &[200, 200, 200, 255]);
    }

    #[test]
    fn crops_and_preserves_dimensions_below_max() {
        let img = solid_quad_4x4();
        let raw = encode_png(&img).unwrap();
        let processed = process_screenshot(&raw, Some((0.5, 0.0, 0.5, 0.5)), 1568).unwrap();
        assert_eq!((processed.width, processed.height), (2, 2));
        let decoded = decode_png(&processed.png).unwrap();
        assert_eq!(&decoded.rgba[0..4], &[0, 200, 0, 255]);
        assert!((processed.norm_origin_x - 0.5).abs() < 1e-6);
        assert!((processed.norm_width - 0.5).abs() < 1e-6);
    }

    #[test]
    fn scales_long_side_to_1568() {
        assert_eq!(target_dimensions(3136, 2000, 1568), (1568, 1000));
        assert_eq!(target_dimensions(800, 600, 1568), (800, 600));
    }

    #[test]
    fn compares_identical_and_localized_red_hover_diff() {
        let base = solid_quad_4x4();
        let same = compare_rgba(&base, &base, None, 0).unwrap();
        assert!(!same.changed);
        assert_eq!(same.changed_pixels, 0);
        assert_eq!(same.total_pixels, 16);
        assert_eq!(same.changed_ratio, 0.0);
        assert!(same.diff_region.is_none());

        // Turn top-right 2x2 quad hover red [255, 20, 20, 255].
        let mut hover = base.clone();
        for y in 0..2 {
            for x in 2..4 {
                let idx = (y * 4 + x) * 4;
                hover.rgba[idx..idx + 4].copy_from_slice(&[255, 20, 20, 255]);
            }
        }
        let full = compare_rgba(&base, &hover, None, 0).unwrap();
        assert!(full.changed);
        assert_eq!(full.changed_pixels, 4);
        assert_eq!(full.total_pixels, 16);
        assert!((full.changed_ratio - 0.25).abs() < 1e-9);
        assert_eq!(
            full.diff_region,
            Some(IntRect {
                x: 2,
                y: 0,
                width: 2,
                height: 2,
            })
        );
        assert_eq!(full.max_channel_diff, 255);

        // Region scoped purely to the top-right close button sees 100% red shift.
        let sub = compare_rgba(
            &base,
            &hover,
            Some(PixelRegion {
                x: 2.0,
                y: 0.0,
                width: 2.0,
                height: 2.0,
            }),
            0,
        )
        .unwrap();
        assert_eq!(sub.changed_pixels, 4);
        assert_eq!(sub.total_pixels, 4);
        assert!((sub.changed_ratio - 1.0).abs() < 1e-9);
        assert_eq!(sub.mean_rgb_a, [0, 200, 0]);
        assert_eq!(sub.mean_rgb_b, [255, 20, 20]);

        // Unchanged bottom-left region reports 0 changed pixels.
        let untouched = compare_rgba(
            &base,
            &hover,
            Some(PixelRegion {
                x: 0.0,
                y: 2.0,
                width: 2.0,
                height: 2.0,
            }),
            0,
        )
        .unwrap();
        assert!(!untouched.changed);
        assert_eq!(untouched.changed_pixels, 0);
    }

    #[test]
    fn compare_rejects_mismatched_dimensions() {
        let a = solid_quad_4x4();
        let b = downscale_area_average(&a, 2);
        let err = compare_rgba(&a, &b, None, 0).unwrap_err();
        assert!(err.contains("differ"));
    }
}

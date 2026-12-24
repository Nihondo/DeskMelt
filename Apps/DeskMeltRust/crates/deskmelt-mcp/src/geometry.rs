//! Coordinate mapping between returned screenshot pixels, window points, and protocol `NormalizedPoint`s.

use dm_protocol::{NormalizedPoint, Rect, Size};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScreenshotMapping {
    pub image_width: u32,
    pub image_height: u32,
    pub full_width: u32,
    pub full_height: u32,
    /// Normalized subrectangle inside the window covered by this image (0..1 on both axes).
    pub norm_origin_x: f64,
    pub norm_origin_y: f64,
    pub norm_width: f64,
    pub norm_height: f64,
    pub window_size: Size,
}

impl ScreenshotMapping {
    pub fn full(image_width: u32, image_height: u32, full_width: u32, full_height: u32, window_size: Size) -> Self {
        Self {
            image_width,
            image_height,
            full_width,
            full_height,
            norm_origin_x: 0.0,
            norm_origin_y: 0.0,
            norm_width: 1.0,
            norm_height: 1.0,
            window_size,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PixelRegion {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

pub fn validate_normalized(x: f64, y: f64) -> Result<NormalizedPoint, String> {
    if !x.is_finite() || !y.is_finite() {
        return Err("normalized coordinates must be finite numbers".into());
    }
    if !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y) {
        return Err(format!("normalized coordinates ({x}, {y}) must be within 0.0..=1.0"));
    }
    Ok(NormalizedPoint { x, y })
}

pub fn pixel_to_normalized(x: f64, y: f64, mapping: &ScreenshotMapping) -> Result<NormalizedPoint, String> {
    if !x.is_finite() || !y.is_finite() {
        return Err("pixel coordinates must be finite numbers".into());
    }
    if mapping.image_width == 0 || mapping.image_height == 0 {
        return Err("screenshot dimensions are empty".into());
    }
    let max_x = mapping.image_width as f64;
    let max_y = mapping.image_height as f64;
    if x < 0.0 || x > max_x || y < 0.0 || y > max_y {
        return Err(format!(
            "pixel coordinates ({x}, {y}) are outside the last screenshot (0..={max_x}, 0..={max_y})"
        ));
    }
    let nx = mapping.norm_origin_x + (x / max_x) * mapping.norm_width;
    let ny = mapping.norm_origin_y + (y / max_y) * mapping.norm_height;
    Ok(NormalizedPoint { x: nx.clamp(0.0, 1.0), y: ny.clamp(0.0, 1.0) })
}

pub fn region_to_normalized_rect(
    region: PixelRegion,
    previous: Option<&ScreenshotMapping>,
    full_width: u32,
    full_height: u32,
) -> Result<(f64, f64, f64, f64), String> {
    if !region.x.is_finite() || !region.y.is_finite() || !region.width.is_finite() || !region.height.is_finite() {
        return Err("region values must be finite numbers".into());
    }
    if region.width <= 0.0 || region.height <= 0.0 {
        return Err("region width and height must be positive".into());
    }
    let (ref_w, ref_h, base_x, base_y, base_w, base_h) = match previous {
        Some(m) => (
            m.image_width as f64,
            m.image_height as f64,
            m.norm_origin_x,
            m.norm_origin_y,
            m.norm_width,
            m.norm_height,
        ),
        None => (full_width as f64, full_height as f64, 0.0, 0.0, 1.0, 1.0),
    };
    if ref_w <= 0.0 || ref_h <= 0.0 {
        return Err("reference image has zero dimensions".into());
    }
    if region.x < 0.0 || region.y < 0.0 || region.x + region.width > ref_w + 0.5 || region.y + region.height > ref_h + 0.5 {
        return Err(format!(
            "region ({}, {}, {}x{}) lies outside the reference image ({ref_w}x{ref_h} px). Its pixels count in the \
             window's last screenshot, so a previous screenshot that was itself cropped or downscaled is the \
             reference: take a full screenshot first (no `region`, a large enough `max_dimension`) or drop `region`.",
            region.x, region.y, region.width, region.height
        ));
    }
    let nx = (base_x + (region.x / ref_w) * base_w).clamp(0.0, 1.0);
    let ny = (base_y + (region.y / ref_h) * base_h).clamp(0.0, 1.0);
    let nw = ((region.width / ref_w) * base_w).min(1.0 - nx);
    let nh = ((region.height / ref_h) * base_h).min(1.0 - ny);
    if nw <= 0.0 || nh <= 0.0 {
        return Err("region collapses to an empty rectangle".into());
    }
    Ok((nx, ny, nw, nh))
}

/// Center of a window-relative element `Rect` (in points) as a `NormalizedPoint`.
pub fn rect_center_to_normalized(rect: Rect, window_size: Size) -> Result<NormalizedPoint, String> {
    if window_size.width <= 0.0 || window_size.height <= 0.0 {
        return Err("window size must be positive".into());
    }
    let cx = rect.origin.x + rect.size.width * 0.5;
    let cy = rect.origin.y + rect.size.height * 0.5;
    validate_normalized((cx / window_size.width).clamp(0.0, 1.0), (cy / window_size.height).clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_full_and_cropped_pixels_to_normalized() {
        let full = ScreenshotMapping::full(1568, 784, 3136, 1568, Size::new(1568.0, 784.0));
        let mid = pixel_to_normalized(784.0, 392.0, &full).unwrap();
        assert!((mid.x - 0.5).abs() < 1e-6);
        assert!((mid.y - 0.5).abs() < 1e-6);

        assert!(pixel_to_normalized(-1.0, 10.0, &full).is_err());
        assert!(pixel_to_normalized(1569.0, 10.0, &full).is_err());

        // Cropped mapping covering [0.25..0.75, 0.5..1.0].
        let cropped = ScreenshotMapping {
            image_width: 500,
            image_height: 500,
            full_width: 2000,
            full_height: 2000,
            norm_origin_x: 0.25,
            norm_origin_y: 0.5,
            norm_width: 0.5,
            norm_height: 0.5,
            window_size: Size::new(1000.0, 1000.0),
        };
        let p = pixel_to_normalized(250.0, 250.0, &cropped).unwrap();
        assert!((p.x - 0.5).abs() < 1e-6);
        assert!((p.y - 0.75).abs() < 1e-6);
    }

    #[test]
    fn validates_normalized_and_rect_center() {
        assert!(validate_normalized(0.0, 1.0).is_ok());
        assert!(validate_normalized(1.1, 0.5).is_err());
        assert!(validate_normalized(f64::NAN, 0.5).is_err());

        let center = rect_center_to_normalized(Rect::new(100.0, 200.0, 80.0, 40.0), Size::new(800.0, 600.0)).unwrap();
        assert!((center.x - 140.0 / 800.0).abs() < 1e-6);
        assert!((center.y - 220.0 / 600.0).abs() < 1e-6);
    }

    #[test]
    fn maps_region_relative_to_previous_screenshot() {
        let prev = ScreenshotMapping::full(1000, 500, 2000, 1000, Size::new(1000.0, 500.0));
        let (nx, ny, nw, nh) = region_to_normalized_rect(
            PixelRegion { x: 250.0, y: 100.0, width: 500.0, height: 250.0 },
            Some(&prev),
            2000,
            1000,
        )
        .unwrap();
        assert!((nx - 0.25).abs() < 1e-6);
        assert!((ny - 0.2).abs() < 1e-6);
        assert!((nw - 0.5).abs() < 1e-6);
        assert!((nh - 0.5).abs() < 1e-6);
    }
}

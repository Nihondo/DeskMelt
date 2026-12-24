//! `DMVideo/VideoSizeLimit.swift`: the largest picture a client's decoder takes (`Hello.maxVideoWidth` / `maxVideoHeight`,
//! G-59).
//!
//! A decoder refuses or fails on a stream above its limit (a Qualcomm SM6225 takes up to 1920x1088), so a server fits the
//! video into it where it decides the output size: the capture factor (pixels per point) comes down, which keeps the
//! window's shape, and it follows the window when it is resized. Unlike the capture scale's steps (2x, 1.5x, 1x) it is
//! any factor, also below 1. A client that guesses the stream's size before the first picture (Android, for its codec)
//! fits its guess the same way, so both land on the same size.

// parity: P-video-limit
/// The largest picture, in pixels, that the client's decoder takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VideoSizeLimit {
    pub width: i64,
    pub height: i64,
}

impl VideoSizeLimit {
    /// Nothing unless both values are given and at least 2 (the smallest even picture): a client that has no limit
    /// leaves them out.
    pub fn new(width: Option<i64>, height: Option<i64>) -> Option<Self> {
        match (width, height) {
            (Some(width), Some(height)) if width >= 2 && height >= 2 => Some(Self { width, height }),
            _ => None,
        }
    }

    /// `factor`, or the largest factor that keeps a window of `width_points` x `height_points` within the limit if
    /// `factor` would exceed it. The caller rounds the picture down to even sizes (`picture_size`); the extra half pixel
    /// makes that rounding land on the limit itself instead of one step below it when the division has a rounding error.
    pub fn limited_factor(self, factor: f64, width_points: f64, height_points: f64) -> f64 {
        if width_points <= 0.0 || height_points <= 0.0 {
            return factor;
        }
        factor.min((self.width as f64 + 0.5) / width_points).min((self.height as f64 + 0.5) / height_points)
    }

    /// The picture a window of `width_points` x `height_points` makes at `factor`, fitted into the limit: even sizes,
    /// rounded down, at least 2 (the server's own rounding).
    pub fn picture_size(self, factor: f64, width_points: f64, height_points: f64) -> (i64, i64) {
        let factor = self.limited_factor(factor, width_points, height_points);
        let even = |points: f64| ((points * factor).floor() as i64 & !1).max(2);
        (even(width_points), even(height_points))
    }
}

/// The Windows server's output size for a captured picture of `width` x `height` pixels at `factor` (its capture scale over
/// the monitor's scale): even (NV12), at least 2, and within the client's decoder limit (W-84). Without a limit, or while
/// the limit does not bind, it is the size the server always made (rounded to the nearest pixel). When the limit binds
/// the picture is rounded down, as `picture_size` does for the client's guess, so that the guess and the stream agree.
pub fn fit_output_size(factor: f64, (width, height): (u32, u32), limit: Option<VideoSizeLimit>) -> (u32, u32) {
    let limited = limit.map_or(factor, |limit| limit.limited_factor(factor, f64::from(width), f64::from(height)));
    let binds = limited < factor;
    let even = |pixels: u32, largest: i64| {
        let scaled = f64::from(pixels) * limited;
        let pixels = if binds { scaled.floor() } else { scaled.round() } as i64;
        (pixels.min(largest) as u32 & !1).max(2)
    };
    (
        even(width, limit.map_or(i64::MAX, |limit| limit.width)),
        even(height, limit.map_or(i64::MAX, |limit| limit.height)),
    )
}

/// A canvas (`dm_core::canvas::grow`: the largest size a window has had, in steps of 64, shared by every client of the
/// window) fitted into the limit again: the canvas is the encoder's size, so it is a picture the decoder takes too. Even
/// sizes; a canvas that does not exceed the limit is returned as it is. The content it was grown from is already within the
/// limit, so this never cuts below it.
pub fn clamp_canvas(canvas: (u32, u32), limit: Option<VideoSizeLimit>) -> (u32, u32) {
    let Some(limit) = limit else { return canvas };
    let largest = |value: i64| u32::try_from(value & !1).unwrap_or(u32::MAX);
    (canvas.0.min(largest(limit.width)), canvas.1.min(largest(limit.height)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMIT: VideoSizeLimit = VideoSizeLimit { width: 1920, height: 1088 };

    #[test]
    fn needs_both_values_and_at_least_two() {
        assert_eq!(VideoSizeLimit::new(None, None), None);
        assert_eq!(VideoSizeLimit::new(Some(1920), None), None);
        assert_eq!(VideoSizeLimit::new(None, Some(1088)), None);
        assert_eq!(VideoSizeLimit::new(Some(1), Some(1088)), None);
        assert_eq!(VideoSizeLimit::new(Some(1920), Some(0)), None);
        assert_eq!(VideoSizeLimit::new(Some(1920), Some(1088)), Some(LIMIT));
    }

    #[test]
    fn leaves_a_picture_within_the_limit_alone() {
        assert_eq!(LIMIT.limited_factor(1.5, 1170.0, 635.0), 1.5);
        assert_eq!(LIMIT.limited_factor(2.0, 960.0, 540.0), 2.0);
        assert_eq!(LIMIT.limited_factor(1.0, 1920.0, 1088.0), 1.0);
        assert_eq!(LIMIT.picture_size(1.5, 1170.0, 635.0), (1754, 952));
    }

    #[test]
    fn shrinks_a_picture_above_the_limit_into_it() {
        // Apple Virtual at 1.5x was 1920x1200 and stayed black on the SM6225 decoder (A-39).
        assert_eq!(LIMIT.picture_size(1.5, 1280.0, 800.0), (1740, 1088));
        // A wide display is limited by its width, below 1x.
        assert_eq!(LIMIT.picture_size(1.0, 2560.0, 1440.0), (1920, 1080));
        // 2x of a 1280x720 display (2560x1440) comes down to Full HD.
        assert_eq!(LIMIT.picture_size(2.0, 1280.0, 720.0), (1920, 1080));
    }

    #[test]
    fn keeps_the_shape_and_stays_even() {
        for (width, height) in [(1649.0, 1001.0), (3000.0, 900.0), (700.0, 2000.0), (5120.0, 2880.0)] {
            let (picture_width, picture_height) = LIMIT.picture_size(2.0, width, height);
            assert!(picture_width <= 1920 && picture_height <= 1088, "{picture_width}x{picture_height}");
            assert!(picture_width % 2 == 0 && picture_height % 2 == 0);
            // One of the two sides reaches its limit (within the even rounding).
            assert!(picture_width >= 1918 || picture_height >= 1086, "{picture_width}x{picture_height}");
        }
    }

    #[test]
    fn ignores_an_empty_window() {
        assert_eq!(LIMIT.limited_factor(2.0, 0.0, 0.0), 2.0);
    }

    #[test]
    fn the_windows_output_size_is_the_old_one_without_a_limit() {
        assert_eq!(fit_output_size(1.5, (1170, 635), None), (1754, 952));
        assert_eq!(fit_output_size(1.0, (1, 1), None), (2, 2));
        assert_eq!(fit_output_size(0.5, (3841, 2161), None), (1920, 1080));
    }

    #[test]
    fn the_windows_output_size_fits_the_limit() {
        // The same case as `shrinks_a_picture_above_the_limit_into_it`, in pixels: 1280x800 at 1.5.
        assert_eq!(fit_output_size(1.5, (1280, 800), Some(LIMIT)), (1740, 1088));
        assert_eq!(fit_output_size(1.0, (2560, 1440), Some(LIMIT)), (1920, 1080));
        assert_eq!(fit_output_size(2.0, (1280, 720), Some(LIMIT)), (1920, 1080));
        // The client's guess (`picture_size`, in points) and the server's output agree where the limit decides.
        for (points, factor) in [((1280.0, 800.0), 1.5), ((2560.0, 1440.0), 1.0), ((1649.0, 1001.0), 2.0), ((700.0, 2000.0), 2.0)] {
            let guess = LIMIT.picture_size(factor, points.0, points.1);
            let output = fit_output_size(factor, (points.0 as u32, points.1 as u32), Some(LIMIT));
            assert_eq!((output.0 as i64, output.1 as i64), guess, "{points:?} at {factor}");
        }
        // Within the limit nothing changes.
        assert_eq!(fit_output_size(1.5, (1170, 635), Some(LIMIT)), (1754, 952));
    }

    #[test]
    fn the_windows_output_size_never_exceeds_an_odd_limit() {
        let odd = VideoSizeLimit { width: 1081, height: 601 };
        let (width, height) = fit_output_size(2.0, (3000, 1500), Some(odd));
        assert!(width <= 1080 && height <= 600 && width % 2 == 0 && height % 2 == 0, "{width}x{height}");
    }

    #[test]
    fn a_canvas_grown_by_an_unlimited_client_is_cut_to_the_limit() {
        assert_eq!(clamp_canvas((3840, 2160), Some(LIMIT)), (1920, 1088));
        // A canvas within the limit, or no limit, is not touched; an odd limit gives an even size.
        assert_eq!(clamp_canvas((1280, 832), Some(LIMIT)), (1280, 832));
        assert_eq!(clamp_canvas((3840, 2160), None), (3840, 2160));
        assert_eq!(clamp_canvas((3840, 2160), Some(VideoSizeLimit { width: 1081, height: 601 })), (1080, 600));
        // The canvas of a content that fits is never below the content.
        let content = fit_output_size(2.0, (3000, 1500), Some(LIMIT));
        let canvas = crate::canvas::grow(Some((3840, 2160)), content);
        let clamped = clamp_canvas(canvas, Some(LIMIT));
        assert!(clamped.0 >= content.0 && clamped.1 >= content.1);
    }
}

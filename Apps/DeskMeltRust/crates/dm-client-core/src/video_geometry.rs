//! Window-relative video geometry. An IME canvas contains the visible window at its top-left; its padding must not
//! shrink or centre the content. See the Mac client's `RemoteContentView::updateVideoLayer`.

use dm_protocol::{CursorImage, NormalizedPoint, Rect, Size};

/// A rectangle in physical pixels, suitable for a video processor's source or destination.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl PixelRect {
    pub fn contains(self, x: i32, y: i32) -> bool {
        x >= self.left && y >= self.top && x < self.right && y < self.bottom
    }
}

/// The remote content and optional encoded canvas, both measured in remote window points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VideoGeometry {
    window: Size,
    canvas: Option<Size>,
}

fn valid(size: Size) -> bool {
    size.width.is_finite() && size.height.is_finite() && size.width > 0.0 && size.height > 0.0
}

impl VideoGeometry {
    /// A new stream's complete geometry. `None` resets a previous stream's canvas.
    pub fn new(window: Size, canvas: Option<Size>) -> Self {
        let window = if valid(window) { window } else { Size::new(1.0, 1.0) };
        let canvas = canvas.filter(|size| valid(*size) && size.width >= window.width && size.height >= window.height);
        Self { window, canvas }
    }

    /// A `WindowChanged` omitting its canvas keeps the current one.
    pub fn changed(self, window: Size, canvas: Option<Size>) -> Self {
        Self::new(window, canvas.or(self.canvas))
    }

    pub fn window_size(self) -> Size { self.window }
    pub fn has_canvas(self) -> bool { self.canvas.is_some() }

    /// Visible content in the client area: fitted and centred normally, fitted at the top-left for a canvas.
    pub fn content_rect(self, output: (u32, u32)) -> PixelRect {
        fit(self.window, output, self.has_canvas())
    }

    /// Source crop and destination for the actual decoded pixel size (which can differ from remote point sizes).
    pub fn blit_rects(self, decoded: (u32, u32), output: (u32, u32)) -> (PixelRect, PixelRect) {
        let (width, height) = (decoded.0.clamp(1, i32::MAX as u32) as i32, decoded.1.clamp(1, i32::MAX as u32) as i32);
        let full = PixelRect { left: 0, top: 0, right: width, bottom: height };
        let Some(canvas) = self.canvas else {
            // Preserve the normal video's fit of the decoded aspect, including encoder size rounding.
            return (full, fit(Size::new(f64::from(width), f64::from(height)), output, false));
        };
        let source = PixelRect {
            right: (f64::from(width) * (self.window.width / canvas.width)).round().clamp(1.0, f64::from(width)) as i32,
            bottom: (f64::from(height) * (self.window.height / canvas.height)).round().clamp(1.0, f64::from(height)) as i32,
            ..full
        };
        (source, self.content_rect(output))
    }

    /// Unclamped remote points, so a mouse-up outside a close button cannot turn into a click on its edge.
    pub fn remote_point(self, output: (u32, u32), x: i32, y: i32) -> (f64, f64) {
        let rect = self.content_rect(output);
        ((f64::from(x) - f64::from(rect.left)) / f64::from((rect.right - rect.left).max(1)) * self.window.width,
         (f64::from(y) - f64::from(rect.top)) / f64::from((rect.bottom - rect.top).max(1)) * self.window.height)
    }

    /// The wire's clamped window-relative pointer or file-drop position.
    pub fn normalize(self, output: (u32, u32), x: i32, y: i32) -> NormalizedPoint {
        let (x, y) = self.remote_point(output, x, y);
        NormalizedPoint { x: (x / self.window.width).clamp(0.0, 1.0), y: (y / self.window.height).clamp(0.0, 1.0) }
    }

    /// A remote caret (or another rectangle) in client pixels, using the same transform as pointer input.
    pub fn client_rect(self, output: (u32, u32), remote: Rect) -> Rect {
        let rect = self.content_rect(output);
        let sx = f64::from(rect.right - rect.left) / self.window.width;
        let sy = f64::from(rect.bottom - rect.top) / self.window.height;
        Rect::new(f64::from(rect.left) + remote.origin.x * sx, f64::from(rect.top) + remote.origin.y * sy,
                  remote.size.width * sx, remote.size.height * sy)
    }

    /// Where the server's cursor goes over the picture, in client pixels, with its hot spot on `pointer` and as large beside the
    /// picture as it is on the server (W-137; the Mac's `RemotePointerLayer`).
    pub fn cursor_rect(self, output: (u32, u32), pointer: NormalizedPoint, cursor: &CursorImage) -> Rect {
        self.client_rect(output, Rect::new(pointer.x * self.window.width - cursor.hot_spot.x, pointer.y * self.window.height - cursor.hot_spot.y,
                                           cursor.size.width, cursor.size.height))
    }
}

fn fit(source: Size, output: (u32, u32), top_left: bool) -> PixelRect {
    let (ow, oh) = (output.0.min(i32::MAX as u32) as i32, output.1.min(i32::MAX as u32) as i32);
    let largest = source.width.max(source.height);
    let (sw, sh) = (source.width / largest, source.height / largest);
    let scale = (f64::from(ow) / sw).min(f64::from(oh) / sh);
    let (width, height) = ((sw * scale).round() as i32, (sh * scale).round() as i32);
    let (left, top) = if top_left { (0, 0) } else { ((ow - width) / 2, (oh - height) / 2) };
    PixelRect { left, top, right: left + width, bottom: top + height }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn canvas() -> VideoGeometry { VideoGeometry::new(Size::new(300.0, 100.0), Some(Size::new(512.0, 256.0))) }

    #[test]
    fn normal_video_keeps_centred_letterboxing() {
        let geometry = VideoGeometry::new(Size::new(1600.0, 900.0), None);
        let (source, dest) = geometry.blit_rects((1600, 900), (800, 800));
        assert_eq!(source, PixelRect { left: 0, top: 0, right: 1600, bottom: 900 });
        assert_eq!(dest, PixelRect { left: 0, top: 175, right: 800, bottom: 625 });
        assert_eq!(dest, geometry.content_rect((800, 800)));
    }

    #[test]
    fn canvas_crops_padding_instead_of_fitting_the_whole_encoded_picture_at_each_dpi() {
        for (output, size) in [((300, 100), (300, 100)), ((450, 150), (450, 150)), ((600, 200), (600, 200))] {
            for decoded in [(512, 256), (1024, 512)] {
                let (source, dest) = canvas().blit_rects(decoded, output);
                assert_eq!((source.right, source.bottom), (decoded.0 as i32 * 300 / 512, decoded.1 as i32 * 100 / 256));
                assert_eq!(dest, PixelRect { left: 0, top: 0, right: size.0, bottom: size.1 });
            }
        }
    }

    #[test]
    fn canvas_anchors_top_left_during_local_resize_and_rejects_padding_as_content() {
        let rect = canvas().content_rect((600, 600));
        assert_eq!(rect, PixelRect { left: 0, top: 0, right: 600, bottom: 200 });
        assert!(rect.contains(599, 199));
        for (x, y) in [(-1, 0), (0, -1), (600, 0), (0, 200)] { assert!(!rect.contains(x, y)); }
        assert_eq!(canvas().content_rect((900, 100)), PixelRect { left: 0, top: 0, right: 300, bottom: 100 });
    }

    #[test]
    fn content_changes_keep_the_canvas_but_a_new_stream_resets_it() {
        let shrunk = canvas().changed(Size::new(120.0, 80.0), None);
        assert!(shrunk.has_canvas());
        assert_eq!(shrunk.blit_rects((512, 256), (240, 160)).0, PixelRect { left: 0, top: 0, right: 120, bottom: 80 });
        let grown = shrunk.changed(Size::new(600.0, 100.0), Some(Size::new(768.0, 256.0)));
        assert_eq!(grown.blit_rects((768, 256), (600, 100)).0.right, 600);
        let rebound = VideoGeometry::new(grown.window_size(), None);
        assert!(!rebound.has_canvas());
        assert_eq!(rebound.content_rect((600, 600)).top, 250);
    }

    #[test]
    fn pointer_caret_and_normalization_share_content_coordinates() {
        let geometry = canvas();
        let output = (600, 600);
        assert_eq!(geometry.remote_point(output, 300, 100), (150.0, 50.0));
        assert_eq!(geometry.normalize(output, 300, 100), NormalizedPoint { x: 0.5, y: 0.5 });
        let caret = geometry.client_rect(output, Rect::new(150.0, 50.0, 1.0, 20.0));
        assert_eq!(caret, Rect::new(300.0, 100.0, 2.0, 40.0));
        let (x, y) = geometry.remote_point(output, -20, 220);
        assert!((x + 10.0).abs() < 1e-9 && (y - 110.0).abs() < 1e-9);
        assert_eq!(geometry.normalize(output, -20, 220), NormalizedPoint { x: 0.0, y: 1.0 });
    }

    #[test]
    fn the_servers_cursor_has_its_hot_spot_on_the_pointer_and_the_pictures_scale() {
        // A 400 × 300 window at double size, with bars of 100 on the left and right (as the Mac's `RemoteWindowTests`).
        let geometry = VideoGeometry::new(Size::new(400.0, 300.0), None);
        let cursor = CursorImage { png: Vec::new(), size: Size::new(10.0, 20.0), hot_spot: dm_protocol::Point { x: 2.0, y: 3.0 } };
        let rect = geometry.cursor_rect((1000, 600), NormalizedPoint { x: 0.5, y: 0.25 }, &cursor);
        assert_eq!(rect, Rect::new(496.0, 144.0, 20.0, 40.0));
    }

    #[test]
    fn a_close_press_released_outside_content_is_cancelled() {
        let geometry = canvas();
        let mut press = crate::window_controls::CloseButtonPress::default();
        let (x, y) = geometry.remote_point((600, 600), 560, 20);
        assert!(press.begin(Some(Rect::new(270.0, 0.0, 30.0, 20.0)), x, y, 0));
        let (x, y) = geometry.remote_point((600, 600), 610, 20);
        assert_eq!(press.end(x, y), Some(false));
    }

    #[test]
    fn invalid_metadata_cannot_create_an_out_of_bounds_crop() {
        for size in [Size::new(0.0, 100.0), Size::new(-1.0, 100.0), Size::new(f64::NAN, 256.0),
                     Size::new(512.0, f64::INFINITY), Size::new(299.0, 100.0)] {
            let geometry = VideoGeometry::new(Size::new(300.0, 100.0), Some(size));
            assert!(!geometry.has_canvas());
            assert_eq!(geometry.blit_rects((512, 256), (600, 600)).0.right, 512);
        }
        let geometry = VideoGeometry::new(Size::new(f64::NAN, 0.0), None);
        assert_eq!(geometry.window_size(), Size::new(1.0, 1.0));
        assert_eq!(geometry.content_rect((0, 0)), PixelRect { left: 0, top: 0, right: 0, bottom: 0 });
    }
}

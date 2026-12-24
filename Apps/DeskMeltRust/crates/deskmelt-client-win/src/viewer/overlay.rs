//! What is drawn over the video: the optional inner border, statistics lines in a corner and, in the middle, the reason a window cannot be used
//! right now ("Reconnecting…", locked). A swap chain of its own with premultiplied alpha, drawn with Direct2D and
//! DirectWrite (spike S22), shown by DirectComposition above the video, so that it is redrawn when the text changes and
//! never when a picture arrives. Sizes are in DIPs; the device context is set to the window's DPI each time it draws
//! (`bind_target`).

use dm_client_core::composition::Composition;
use dm_client_core::connection::BorderColor;
use dm_client_core::overlay::Severity;
use dm_client_core::settings::OverlayCorner;

use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT};
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1, D2D1_DEVICE_CONTEXT_OPTIONS_NONE,
    D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_ELLIPSE, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_ROUNDED_RECT, D2D1CreateFactory, ID2D1Bitmap1,
    ID2D1DeviceContext, ID2D1Factory1, ID2D1RenderTarget, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::Direct3D11::ID3D11Device;
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_HIT_TEST_METRICS, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_WRAP, DWRITE_TEXT_METRICS, DWRITE_TEXT_RANGE, DWriteCreateFactory, IDWriteFactory,
    IDWriteTextFormat,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::{DXGI_PRESENT, DXGI_SWAP_CHAIN_FLAG, IDXGIDevice, IDXGISurface, IDXGISwapChain1};
use windows::core::{Interface, Result, w};
use windows_numerics::Vector2;

/// Where a transfer row's cancel button is (DIPs: left, top, right, bottom) and the transfers it cancels.
struct CancelButton {
    bounds: (f32, f32, f32, f32),
    transfers: Vec<u32>,
}

pub struct Overlay {
    d2d: ID2D1DeviceContext,
    write: IDWriteFactory,
    mono: IDWriteTextFormat,
    body: IDWriteTextFormat,
    chain: IDXGISwapChain1,
    size: (u32, u32),
    scale: f32,
    /// Where the box of the composing text was drawn last (DIPs: left, top, right, bottom), for the candidate list.
    composing_box: Option<(f32, f32, f32, f32)>,
    /// The cancel buttons as last drawn (DIPs: left, top, right, bottom) and the transfers each cancels.
    cancel_buttons: Vec<CancelButton>,
    /// The status card's button ("Unlock…" when locked, "OK" for a dismissible message) as last drawn (DIPs: left, top,
    /// right, bottom).
    action_button: Option<(f32, f32, f32, f32)>,
    /// The status card's second button (Open Entire Screen beside Unlock…, M-20) as last drawn.
    secondary_button: Option<(f32, f32, f32, f32)>,
}

/// What to draw.
pub struct Content<'a> {
    pub lines: &'a [(String, Severity)],
    pub corner: OverlayCorner,
    pub status: Option<&'a str>,
    pub action_label: Option<&'a str>,
    /// A second, quieter button to the right of `action_label` (M-20: Open Entire Screen beside Unlock…).
    pub secondary_label: Option<&'a str>,
    pub composing: Option<Composing<'a>>,
    pub transfers: &'a [TransferRow],
    pub border: Option<BorderColor>,
    /// The radius of the window's corners in DIPs (0 for square ones): the border follows them.
    pub corner_radius: f32,
    pub is_dark: bool,
}

/// A file transfer of the window: one row at the top, with a progress bar and a button that cancels it.
pub struct TransferRow {
    pub text: String,
    /// 0…1 while it goes on; None draws no bar.
    pub fraction: Option<f32>,
    /// The transfers the button cancels; empty draws no button.
    pub cancels: Vec<u32>,
    pub kind: TransferKind,
}

/// What a transfer is doing, for its symbol and colour (`TransferBadge.symbol` and `tint`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransferKind {
    Queued,
    Sending,
    Receiving,
    Finished,
    Cancelled,
    Failed,
    /// The row that counts the transfers beyond the ones shown.
    Summary,
}

impl TransferKind {
    /// The colour of the symbol: red, green and blue, 0…1.
    fn tint(self) -> (f32, f32, f32) {
        match self {
            Self::Failed => (1.0, 0.69, 0.13),
            Self::Finished => (0.21, 0.70, 0.49),
            Self::Queued | Self::Cancelled | Self::Summary => (0.67, 0.68, 0.72),
            Self::Sending | Self::Receiving => (0.47, 0.6, 0.87),
        }
    }
}

/// The text the local input method is composing, as a box at the remote caret (sizes in DIPs).
pub struct Composing<'a> {
    pub composition: &'a Composition,
    /// The caret of the remote window; None draws the box at the bottom left.
    pub caret: Option<Caret>,
    /// The size of the remote text, where the server told it.
    pub font_size: Option<f32>,
    pub is_dark: bool,
}

#[derive(Clone, Copy)]
pub struct Caret {
    pub left: f32,
    pub top: f32,
    pub height: f32,
}

impl Overlay {
    pub fn new(device: &ID3D11Device, chain: IDXGISwapChain1, size: (u32, u32), scale: f32) -> Result<Self> {
        let dxgi: IDXGIDevice = device.cast()?;
        let factory: ID2D1Factory1 = unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        let d2d_device = unsafe { factory.CreateDevice(&dxgi)? };
        let d2d = unsafe { d2d_device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)? };
        let write: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let format = |name, weight, size: f32| unsafe {
            write.CreateTextFormat(name, None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("en-us"))
        };
        let mono = format(w!("Consolas"), DWRITE_FONT_WEIGHT_NORMAL, 12.0)?;
        let body = format(w!("Segoe UI"), DWRITE_FONT_WEIGHT_SEMI_BOLD, 15.0)?;
        Ok(Self { d2d, write, mono, body, chain, size, scale, composing_box: None, cancel_buttons: Vec::new(), action_button: None, secondary_button: None })
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 || (width, height) == self.size {
            return;
        }
        let result = unsafe { self.chain.ResizeBuffers(0, width, height, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SWAP_CHAIN_FLAG(0)) };
        match result {
            Ok(()) => self.size = (width, height),
            Err(error) => dm_win::log!("cannot resize the overlay to {width}x{height}: {error}"),
        }
    }

    /// The box of the composing text as last drawn, in physical pixels of the client area.
    pub fn composing_box(&self) -> Option<(i32, i32, i32, i32)> {
        let to_pixels = |value: f32| (value * self.scale).round() as i32;
        self.composing_box.map(|(left, top, right, bottom)| (to_pixels(left), to_pixels(top), to_pixels(right), to_pixels(bottom)))
    }

    /// The transfers whose cancel button is at the pixel (`x`, `y`) of the client area.
    pub fn cancel_at(&self, x: i32, y: i32) -> Option<&[u32]> {
        let (x, y) = (x as f32 / self.scale, y as f32 / self.scale);
        self.cancel_buttons
            .iter()
            .find(|button| {
                let (left, top, right, bottom) = button.bounds;
                x >= left && x < right && y >= top && y < bottom
            })
            .map(|button| button.transfers.as_slice())
    }

    /// Whether the status card's button is at the pixel (`x`, `y`) of the client area.
    pub fn action_at(&self, x: i32, y: i32) -> bool {
        self.button_at(self.action_button, x, y)
    }

    /// Whether the status card's second button is at the pixel (`x`, `y`) of the client area.
    pub fn secondary_action_at(&self, x: i32, y: i32) -> bool {
        self.button_at(self.secondary_button, x, y)
    }

    fn button_at(&self, button: Option<(f32, f32, f32, f32)>, x: i32, y: i32) -> bool {
        let Some((left, top, right, bottom)) = button else { return false };
        let (x, y) = (x as f32 / self.scale, y as f32 / self.scale);
        x >= left && x < right && y >= top && y < bottom
    }

    pub fn set_scale(&mut self, scale: f32) {
        self.scale = scale;
    }

    pub fn draw(&mut self, content: &Content) {
        if let Err(error) = self.try_draw(content) {
            dm_win::log!("cannot draw the overlay: {error}");
        }
    }

    fn layout(&self, text: &str, format: &IDWriteTextFormat) -> Result<(windows::Win32::Graphics::DirectWrite::IDWriteTextLayout, f32, f32)> {
        let wide: Vec<u16> = text.encode_utf16().collect();
        let layout = unsafe { self.write.CreateTextLayout(&wide, format, 4000.0, 4000.0)? };
        let mut metrics = DWRITE_TEXT_METRICS::default();
        unsafe { layout.GetMetrics(&mut metrics)? };
        Ok((layout, metrics.width, metrics.height))
    }

    /// `layout` for a text that wraps at `max_width` with its lines centred (the status card's message).
    fn wrapped_layout(&self, text: &str, format: &IDWriteTextFormat, max_width: f32) -> Result<(windows::Win32::Graphics::DirectWrite::IDWriteTextLayout, f32, f32)> {
        let wide: Vec<u16> = text.encode_utf16().collect();
        let layout = unsafe { self.write.CreateTextLayout(&wide, format, max_width, 4000.0)? };
        unsafe { layout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)? };
        let mut metrics = DWRITE_TEXT_METRICS::default();
        unsafe { layout.GetMetrics(&mut metrics)? };
        Ok((layout, metrics.width, metrics.height))
    }

    fn try_draw(&mut self, content: &Content) -> Result<()> {
        let surface: IDXGISurface = unsafe { self.chain.GetBuffer(0)? };
        let dpi = 96.0 * self.scale;
        let properties = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: dpi,
            dpiY: dpi,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            colorContext: std::mem::ManuallyDrop::new(None),
        };
        let bitmap = unsafe { self.d2d.CreateBitmapFromDxgiSurface(&surface, Some(&properties))? };
        let (width, height) = (self.size.0 as f32 / self.scale, self.size.1 as f32 / self.scale);
        bind_target(&self.d2d, &bitmap, dpi);
        unsafe {
            self.d2d.BeginDraw();
            self.d2d.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
        }
        self.composing_box = None;
        self.cancel_buttons.clear();
        self.action_button = None;
        self.secondary_button = None;
        let drawn = self.draw_content(content, width, height);
        let ended = unsafe { self.d2d.EndDraw(None, None) };
        unsafe { self.d2d.SetTarget(None) };
        drawn?;
        ended?;
        unsafe { self.chain.Present(0, DXGI_PRESENT(0)).ok() }
    }

    /// The transfers of the window, stacked up from the bottom centre (the Mac client's `TransferListView`): a symbol for what
    /// the transfer is doing, its text over as many as two lines, a progress bar while it goes on, and a button that cancels it.
    fn draw_transfers(&mut self, rows: &[TransferRow], width: f32, height: f32) -> Result<()> {
        if rows.is_empty() {
            return Ok(());
        }
        let color = |r, g, b, a| D2D1_COLOR_F { r, g, b, a };
        let (row_width, gap, margin, padding, icon, button) = ((width - 24.0).clamp(120.0, 280.0), 6.0f32, 16.0f32, 12.0f32, 18.0f32, 20.0f32);
        let left = ((width - row_width) / 2.0).max(0.0);
        let panel = unsafe { self.d2d.CreateSolidColorBrush(&color(0.10, 0.10, 0.12, 0.88), None)? };
        let edge = unsafe { self.d2d.CreateSolidColorBrush(&color(1.0, 1.0, 1.0, 0.14), None)? };
        let white = unsafe { self.d2d.CreateSolidColorBrush(&color(1.0, 1.0, 1.0, 1.0), None)? };
        let track = unsafe { self.d2d.CreateSolidColorBrush(&color(1.0, 1.0, 1.0, 0.25), None)? };
        let bar = unsafe { self.d2d.CreateSolidColorBrush(&color(0.47, 0.6, 0.87, 1.0), None)? };
        let ellipsis = unsafe { self.write.CreateEllipsisTrimmingSign(&self.mono)? };
        let text_left = padding + icon + 10.0;
        let text_width = row_width - text_left - padding - if self.rows_can_cancel(rows) { button + 10.0 } else { 0.0 };
        // What each row needs, so that the stack can end at the bottom.
        let mut laid_out = Vec::with_capacity(rows.len());
        for row in rows {
            let wide: Vec<u16> = row.text.encode_utf16().collect();
            let layout = unsafe { self.write.CreateTextLayout(&wide, &self.mono, text_width.max(1.0), 36.0)? };
            unsafe {
                layout.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
                let trimming = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 };
                layout.SetTrimming(&trimming, &ellipsis)?;
            }
            let mut metrics = DWRITE_TEXT_METRICS::default();
            unsafe { layout.GetMetrics(&mut metrics)? };
            let text_height = metrics.height.clamp(16.0, 36.0);
            let has_bar = row.fraction.is_some();
            laid_out.push((layout, text_height, text_height + 2.0 * padding + if has_bar { 10.0 } else { 0.0 }));
        }
        let total: f32 = laid_out.iter().map(|(_, _, row_height)| row_height).sum::<f32>() + gap * (rows.len() - 1) as f32;
        let mut top = (height - margin - total).max(0.0);
        for (row, (layout, text_height, row_height)) in rows.iter().zip(laid_out) {
            let rect = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F { left, top, right: left + row_width, bottom: top + row_height },
                radiusX: 12.0,
                radiusY: 12.0,
            };
            unsafe {
                self.d2d.FillRoundedRectangle(&rect, &panel);
                self.d2d.DrawRoundedRectangle(&rect, &edge, 1.0, None);
            }
            let tint = row.kind.tint();
            let tint = unsafe { self.d2d.CreateSolidColorBrush(&color(tint.0, tint.1, tint.2, 1.0), None)? };
            self.draw_transfer_icon(row.kind, left + padding, top + padding + (text_height - icon).max(0.0) / 2.0, icon, &tint);
            unsafe {
                self.d2d.DrawTextLayout(Vector2::new(left + text_left, top + padding), &layout, &white, D2D1_DRAW_TEXT_OPTIONS_NONE);
            }
            if let Some(fraction) = row.fraction {
                let bar_top = top + padding + text_height + 4.0;
                let bar_width = row_width - text_left - padding;
                let track_rect = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F { left: left + text_left, top: bar_top, right: left + text_left + bar_width, bottom: bar_top + 4.0 },
                    radiusX: 2.0,
                    radiusY: 2.0,
                };
                let filled = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F { right: left + text_left + bar_width * fraction.clamp(0.0, 1.0), ..track_rect.rect },
                    ..track_rect
                };
                unsafe {
                    self.d2d.FillRoundedRectangle(&track_rect, &track);
                    self.d2d.FillRoundedRectangle(&filled, &bar);
                }
            }
            if !row.cancels.is_empty() {
                let (cx, cy) = (left + row_width - padding - button / 2.0, top + padding + text_height / 2.0);
                let grey = unsafe { self.d2d.CreateSolidColorBrush(&color(1.0, 1.0, 1.0, 0.45), None)? };
                let ink = unsafe { self.d2d.CreateSolidColorBrush(&color(0.10, 0.10, 0.12, 1.0), None)? };
                unsafe {
                    self.d2d.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx, cy), radiusX: 8.0, radiusY: 8.0 }, &grey);
                    self.d2d.DrawLine(Vector2::new(cx - 3.0, cy - 3.0), Vector2::new(cx + 3.0, cy + 3.0), &ink, 1.5, None);
                    self.d2d.DrawLine(Vector2::new(cx + 3.0, cy - 3.0), Vector2::new(cx - 3.0, cy + 3.0), &ink, 1.5, None);
                }
                self.cancel_buttons.push(CancelButton {
                    bounds: (cx - button / 2.0 - 4.0, top, left + row_width, top + row_height),
                    transfers: row.cancels.clone(),
                });
            }
            top += row_height + gap;
        }
        Ok(())
    }

    fn rows_can_cancel(&self, rows: &[TransferRow]) -> bool {
        rows.iter().any(|row| !row.cancels.is_empty())
    }

    /// The symbol of a transfer (`TransferBadge.symbol`), drawn from lines and shapes in a square of `size` DIPs.
    fn draw_transfer_icon(&self, kind: TransferKind, x: f32, y: f32, size: f32, brush: &ID2D1SolidColorBrush) {
        let at = |fx: f32, fy: f32| Vector2::new(x + size * fx, y + size * fy);
        let line = |from: Vector2, to: Vector2| unsafe { self.d2d.DrawLine(from, to, brush, 1.5, None) };
        let circle = || unsafe {
            self.d2d.DrawEllipse(&D2D1_ELLIPSE { point: at(0.5, 0.5), radiusX: size * 0.46, radiusY: size * 0.46 }, brush, 1.5, None)
        };
        match kind {
            TransferKind::Queued => {
                circle();
                line(at(0.5, 0.25), at(0.5, 0.5));
                line(at(0.5, 0.5), at(0.7, 0.62));
            }
            TransferKind::Sending | TransferKind::Receiving => {
                let page = D2D_RECT_F { left: x + size * 0.18, top: y + size * 0.06, right: x + size * 0.82, bottom: y + size * 0.94 };
                unsafe { self.d2d.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: page, radiusX: 2.0, radiusY: 2.0 }, brush, 1.5, None) };
                let (from, to) = if kind == TransferKind::Sending { (0.72, 0.38) } else { (0.38, 0.72) };
                line(at(0.5, from), at(0.5, to));
                let tip = if kind == TransferKind::Sending { 0.38 } else { 0.72 };
                let dy = if kind == TransferKind::Sending { 0.12 } else { -0.12 };
                line(at(0.5, tip), at(0.38, tip + dy));
                line(at(0.5, tip), at(0.62, tip + dy));
            }
            TransferKind::Finished => {
                circle();
                line(at(0.3, 0.52), at(0.45, 0.67));
                line(at(0.45, 0.67), at(0.72, 0.36));
            }
            TransferKind::Cancelled => {
                circle();
                line(at(0.35, 0.35), at(0.65, 0.65));
                line(at(0.65, 0.35), at(0.35, 0.65));
            }
            TransferKind::Failed => {
                line(at(0.5, 0.1), at(0.95, 0.9));
                line(at(0.95, 0.9), at(0.05, 0.9));
                line(at(0.05, 0.9), at(0.5, 0.1));
                line(at(0.5, 0.4), at(0.5, 0.62));
                line(at(0.5, 0.75), at(0.5, 0.76));
            }
            TransferKind::Summary => {}
        }
    }

    /// The text being composed, underlined as composed text is, in a box as tall as the remote line and starting at the
    /// remote caret, so that it does not jump when it is committed. The clause being converted is bold and blue.
    fn draw_composing(&mut self, composing: &Composing, width: f32, height: f32) -> Result<()> {
        let composition = composing.composition;
        let line_height = composing.caret.map_or(18.0, |caret| caret.height).clamp(14.0, 64.0);
        // The remote line is about 1.3 times as tall as its text where the font size is not known.
        let font_size = composing.font_size.unwrap_or(line_height / 1.3).clamp(9.0, 64.0);
        let format = unsafe {
            self.write.CreateTextFormat(
                w!("Segoe UI"),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                font_size,
                w!("en-us"),
            )?
        };
        let wide: Vec<u16> = composition.text.encode_utf16().collect();
        let layout = unsafe { self.write.CreateTextLayout(&wide, &format, 4000.0, 4000.0)? };
        let (ink, background, edge, accent) = if composing.is_dark {
            ((0.96, 0.96, 0.96), (0.17, 0.17, 0.18), (0.4, 0.4, 0.42), (0.55, 0.7, 1.0))
        } else {
            ((0.05, 0.05, 0.05), (1.0, 1.0, 1.0), (0.7, 0.7, 0.72), (0.0, 0.35, 0.8))
        };
        let rgb = |(r, g, b): (f32, f32, f32)| D2D1_COLOR_F { r, g, b, a: 1.0 };
        let text_brush = unsafe { self.d2d.CreateSolidColorBrush(&rgb(ink), None)? };
        let accent_brush = unsafe { self.d2d.CreateSolidColorBrush(&rgb(accent), None)? };
        let whole = DWRITE_TEXT_RANGE { startPosition: 0, length: composition.length as u32 };
        unsafe {
            layout.SetUnderline(true, whole)?;
            if let Some((start, end)) = composition.target {
                let target = DWRITE_TEXT_RANGE { startPosition: start as u32, length: (end - start) as u32 };
                layout.SetFontWeight(DWRITE_FONT_WEIGHT_SEMI_BOLD, target)?;
                layout.SetDrawingEffect(&accent_brush, target)?;
            }
        }
        let mut metrics = DWRITE_TEXT_METRICS::default();
        unsafe { layout.GetMetrics(&mut metrics)? };
        let padding = 2.0;
        let (box_width, box_height) = (metrics.width.ceil().max(8.0) + 2.0 * padding, (metrics.height.ceil() + 2.0).max(line_height));
        let (caret_left, caret_middle) = match composing.caret {
            Some(caret) => (caret.left, caret.top + caret.height / 2.0),
            None => (24.0, height - 24.0 - 9.0),
        };
        let left = caret_left.clamp(0.0, (width - box_width).max(0.0));
        let top = (caret_middle - box_height / 2.0).clamp(0.0, (height - box_height).max(0.0));
        let rect = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F { left, top, right: left + box_width, bottom: top + box_height },
            radiusX: 3.0,
            radiusY: 3.0,
        };
        let fill = unsafe { self.d2d.CreateSolidColorBrush(&rgb(background), None)? };
        let outline = unsafe { self.d2d.CreateSolidColorBrush(&rgb(edge), None)? };
        let text_top = top + (box_height - metrics.height) / 2.0;
        unsafe {
            self.d2d.FillRoundedRectangle(&rect, &fill);
            self.d2d.DrawRoundedRectangle(&rect, &outline, 0.5, None);
            self.d2d.DrawTextLayout(Vector2::new(left + padding, text_top), &layout, &text_brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
        }
        // The caret inside the text, as a thin line.
        let mut hit = DWRITE_HIT_TEST_METRICS::default();
        let (mut x, mut y) = (0.0f32, 0.0f32);
        if unsafe { layout.HitTestTextPosition(composition.cursor as u32, false, &mut x, &mut y, &mut hit) }.is_ok() {
            let caret_x = left + padding + x;
            unsafe {
                self.d2d.DrawLine(Vector2::new(caret_x, text_top + y), Vector2::new(caret_x, text_top + y + hit.height), &text_brush, 1.0, None);
            }
        }
        self.composing_box = Some((left, top, left + box_width, top + box_height));
        Ok(())
    }

    fn draw_content(&mut self, content: &Content, width: f32, height: f32) -> Result<()> {
        let color = |r, g, b, a| D2D1_COLOR_F { r, g, b, a };
        let panel = unsafe { self.d2d.CreateSolidColorBrush(&color(0.0, 0.0, 0.0, 0.55), None)? };
        if !content.lines.is_empty() {
            let (padding, margin, gap) = (8.0, 12.0, 2.0);
            let mut laid_out = Vec::new();
            let (mut text_width, mut text_height) = (0.0f32, 0.0f32);
            for (text, severity) in content.lines {
                let (layout, w, h) = self.layout(text, &self.mono)?;
                text_width = text_width.max(w);
                text_height += h + gap;
                laid_out.push((layout, *severity, h));
            }
            text_height -= gap;
            let (box_width, box_height) = (text_width + 2.0 * padding, text_height + 2.0 * padding);
            let left = if matches!(content.corner, OverlayCorner::TopLeading | OverlayCorner::BottomLeading) {
                margin
            } else {
                width - margin - box_width
            };
            let top = if matches!(content.corner, OverlayCorner::TopLeading | OverlayCorner::TopTrailing) {
                margin
            } else {
                height - margin - box_height
            };
            let rect = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F { left, top, right: left + box_width, bottom: top + box_height },
                radiusX: 8.0,
                radiusY: 8.0,
            };
            unsafe { self.d2d.FillRoundedRectangle(&rect, &panel) };
            let mut y = top + padding;
            for (layout, severity, line_height) in laid_out {
                let ink = match severity {
                    Severity::Normal => color(1.0, 1.0, 1.0, 1.0),
                    Severity::Warning => color(1.0, 0.75, 0.3, 1.0),
                    Severity::Critical => color(1.0, 0.45, 0.4, 1.0),
                };
                let brush = unsafe { self.d2d.CreateSolidColorBrush(&ink, None)? };
                unsafe {
                    self.d2d.DrawTextLayout(Vector2::new(left + padding, y), &layout, &brush, D2D1_DRAW_TEXT_OPTIONS_NONE)
                };
                y += line_height + gap;
            }
        }
        self.draw_transfers(content.transfers, width, height)?;
        if let Some(composing) = &content.composing {
            self.draw_composing(composing, width, height)?;
        }
        if let Some(status) = content.status {
            // Wrapped like the other clients' card (360 pt at most, less in a narrow window); one line was cut off at both
            // sides (review R8, 2026-12-03).
            let wrap = 360.0_f32.min(width - 2.0 * 24.0 - 24.0).max(80.0);
            let (layout, w, h) = self.wrapped_layout(status, &self.body, wrap)?;
            let action = match content.action_label {
                Some(label) => Some(self.layout(label, &self.body)?),
                None => None,
            };
            let secondary = match (content.action_label, content.secondary_label) {
                (Some(_), Some(label)) => Some(self.layout(label, &self.body)?),
                _ => None,
            };
            let (padding_x, padding_y) = (24.0, 16.0);
            let (btn_pad_x, btn_pad_y, btn_gap) = (16.0, 8.0, 12.0);
            let btn_size = action.as_ref().map(|(_, bw, bh)| (bw + 2.0 * btn_pad_x, bh + 2.0 * btn_pad_y));
            let secondary_size = secondary.as_ref().map(|(_, bw, bh)| (bw + 2.0 * btn_pad_x, bh + 2.0 * btn_pad_y));
            // The buttons sit side by side, the main one first; one above the other where the window is too narrow for
            // that, as the Mac's `ViewThatFits` and Android's `FlowRow` (review 2026-12-08: they ran off both sides).
            let side_w = btn_size.map_or(0.0, |(bw, _)| bw) + secondary_size.map_or(0.0, |(sw, _)| btn_gap + sw);
            let is_stacked = secondary_size.is_some() && side_w > width - 2.0 * padding_x - 24.0;
            let (row_w, buttons_h) = match (btn_size, secondary_size) {
                (Some((bw, bh)), Some((sw, sh))) if is_stacked => (bw.max(sw), bh + btn_gap + sh),
                (Some((_, bh)), Some((_, sh))) => (side_w, bh.max(sh)),
                (Some((_, bh)), None) => (side_w, bh),
                _ => (0.0, 0.0),
            };
            // Side by side the two are as tall as the taller one.
            let btn_size = btn_size.map(|(bw, bh)| (bw, if is_stacked { bh } else { secondary_size.map_or(bh, |(_, sh)| bh.max(sh)) }));
            let content_w = w.max(row_w);
            let content_h = h + btn_size.map_or(0.0, |_| btn_gap + buttons_h);
            let (box_width, box_height) = (content_w + 2.0 * padding_x, content_h + 2.0 * padding_y);
            let (left, top) = ((width - box_width) / 2.0, (height - box_height) / 2.0);
            let card = unsafe { self.d2d.CreateSolidColorBrush(&color(0.08, 0.08, 0.1, 0.78), None)? };
            let white = unsafe { self.d2d.CreateSolidColorBrush(&color(1.0, 1.0, 1.0, 1.0), None)? };
            let rect = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F { left, top, right: left + box_width, bottom: top + box_height },
                radiusX: 16.0,
                radiusY: 16.0,
            };
            // The lines are centred in the layout's own width, which is wider than the widest of them.
            let text_left = left + (box_width - wrap) / 2.0;
            unsafe {
                self.d2d.FillRoundedRectangle(&rect, &card);
                self.d2d.DrawTextLayout(
                    Vector2::new(text_left, top + padding_y),
                    &layout,
                    &white,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
            }
            if let (Some((btn_layout, _, _)), Some((bw, bh))) = (action, btn_size) {
                let btn_left = left + (box_width - if is_stacked { bw } else { row_w }) / 2.0;
                let btn_top = top + padding_y + h + btn_gap;
                let brand_color = if content.is_dark {
                    color(0x6A as f32 / 255.0, 0x8E as f32 / 255.0, 0xCF as f32 / 255.0, 1.0)
                } else {
                    color(0x56 as f32 / 255.0, 0x74 as f32 / 255.0, 0xB9 as f32 / 255.0, 1.0)
                };
                let brand = unsafe { self.d2d.CreateSolidColorBrush(&brand_color, None)? };
                let btn_rect = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F { left: btn_left, top: btn_top, right: btn_left + bw, bottom: btn_top + bh },
                    radiusX: 8.0,
                    radiusY: 8.0,
                };
                unsafe {
                    self.d2d.FillRoundedRectangle(&btn_rect, &brand);
                    self.d2d.DrawTextLayout(
                        Vector2::new(btn_left + btn_pad_x, btn_top + btn_pad_y),
                        &btn_layout,
                        &white,
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                    );
                }
                self.action_button = Some((btn_left, btn_top, btn_left + bw, btn_top + bh));
                if let (Some((sec_layout, _, _)), Some((sw, sh))) = (secondary, secondary_size) {
                    // Quieter than the main button: an outline on the card, as the Mac's bordered button.
                    let (sec_left, sec_top, sec_h) = if is_stacked {
                        (left + (box_width - sw) / 2.0, btn_top + bh + btn_gap, sh)
                    } else {
                        (btn_left + bw + btn_gap, btn_top, bh)
                    };
                    let outline = unsafe { self.d2d.CreateSolidColorBrush(&color(1.0, 1.0, 1.0, 0.55), None)? };
                    let sec_rect = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: sec_left + 0.5, top: sec_top + 0.5, right: sec_left + sw - 0.5, bottom: sec_top + sec_h - 0.5 },
                        radiusX: 8.0,
                        radiusY: 8.0,
                    };
                    unsafe {
                        self.d2d.DrawRoundedRectangle(&sec_rect, &outline, 1.0, None);
                        self.d2d.DrawTextLayout(
                            Vector2::new(sec_left + btn_pad_x, sec_top + btn_pad_y),
                            &sec_layout,
                            &white,
                            D2D1_DRAW_TEXT_OPTIONS_NONE,
                        );
                    }
                    self.secondary_button = Some((sec_left, sec_top, sec_left + sw, sec_top + sec_h));
                }
            }
        }
        draw_border(&self.d2d, content.border, content.is_dark, width, height, content.corner_radius)
    }
}

/// Makes `bitmap` the target of `context` and draws in DIPs of `dpi` on it. `SetTarget` keeps the context's own DPI (96 unless
/// set), whatever DPI the bitmap was made with: without `SetDpi` the overlay was drawn at 100 % in the top-left part of the
/// window at any other scale, while its buttons were hit-tested where they belong (W-112).
fn bind_target(context: &ID2D1DeviceContext, bitmap: &ID2D1Bitmap1, dpi: f32) {
    unsafe {
        context.SetTarget(bitmap);
        context.SetDpi(dpi, dpi);
    }
}

/// Stroke inside the client area; this changes neither the video fit nor any input/resize hit regions.
fn draw_border(target: &ID2D1RenderTarget, border: Option<BorderColor>, dark: bool, width: f32, height: f32, radius: f32) -> Result<()> {
    let Some(border) = border else { return Ok(()) };
    if width <= 0.0 || height <= 0.0 { return Ok(()); }
    let index = match border { BorderColor::Accent => 0, BorderColor::Server { index } => index };
    let (r, g, b) = dm_client_core::server_color::rgb(index, dark);
    let brush = unsafe { target.CreateSolidColorBrush(&D2D1_COLOR_F { r, g, b, a: 1.0 }, None)? };
    let stroke = 2.0f32.min(width).min(height);
    let inset = stroke / 2.0;
    let rect = D2D_RECT_F { left: inset, top: inset, right: width - inset, bottom: height - inset };
    if radius > 0.0 {
        // The stroke follows the corners Windows 11 gives the window, so that its ends are not cut off by them.
        let radius = (radius - inset).max(0.0);
        unsafe { target.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect, radiusX: radius, radiusY: radius }, &brush, stroke, None) };
    } else {
        unsafe { target.DrawRectangle(&rect, &brush, stroke, None) };
    }
    Ok(())
}

/// Released before the window is destroyed (spike S22: an exit with these alive left a process spinning).
impl Drop for Overlay {
    fn drop(&mut self) {
        unsafe { self.d2d.SetTarget(None) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Direct2D::{D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE};
    use windows::Win32::Graphics::Imaging::{CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory, WICBitmapCacheOnLoad};
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};

    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) { unsafe { CoUninitialize() }; }
    }

    /// WARP device and an offscreen bitmap: no HWND, GPU, capture, connection, cursor or input is used by this test.
    #[test]
    fn the_device_context_draws_in_dips_of_the_target_dpi() {
        use windows::Win32::Foundation::HMODULE;
        use windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U;
        use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;
        use windows::Win32::Graphics::Direct3D11::{D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice};
        let mut device = None;
        unsafe {
            D3D11CreateDevice(None, D3D_DRIVER_TYPE_WARP, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut device), None, None)
        }
        .unwrap();
        let dxgi: IDXGIDevice = device.unwrap().cast().unwrap();
        let factory: ID2D1Factory1 = unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None) }.unwrap();
        let context = unsafe { factory.CreateDevice(&dxgi).unwrap().CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE) }.unwrap();
        for scale in [1.0f32, 1.5, 1.75] {
            let dpi = 96.0 * scale;
            let properties = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: dpi,
                dpiY: dpi,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET,
                colorContext: std::mem::ManuallyDrop::new(None),
            };
            let (width, height) = ((280.0 * scale) as u32, (400.0 * scale) as u32);
            let bitmap = unsafe { context.CreateBitmap(D2D_SIZE_U { width, height }, None, 0, &properties) }.unwrap();
            bind_target(&context, &bitmap, dpi);
            let size = unsafe { context.GetSize() };
            assert!((size.width - 280.0).abs() < 0.01 && (size.height - 400.0).abs() < 0.01, "{scale}: {}x{}", size.width, size.height);
            unsafe { context.SetTarget(None) };
        }
    }

    /// Software bitmap only: no HWND, GPU, capture, connection, cursor or input is used by this test.
    #[test]
    fn native_inner_border_pixels_are_two_dips_and_clear_when_disabled_at_each_dpi() {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok().unwrap();
        let _apartment = Apartment;
        let wic: IWICImagingFactory = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }.unwrap();
        let factory: ID2D1Factory1 = unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None) }.unwrap();
        for scale in [1.0f32, 1.5, 2.0] {
            let (width, height) = ((32.0 * scale) as u32, (24.0 * scale) as u32);
            let bitmap = unsafe { wic.CreateBitmap(width, height, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad) }.unwrap();
            let properties = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0 * scale, dpiY: 96.0 * scale, ..Default::default()
            };
            let target = unsafe { factory.CreateWicBitmapRenderTarget(&bitmap, &properties) }.unwrap();
            for dark in [false, true] {
                let accent = if dark { [207u8, 142, 106, 255] } else { [185u8, 116, 86, 255] };
                let server = if dark { [161u8, 135, 245, 255] } else { [97u8, 69, 184, 255] };
                for (border, expected) in [
                    (Some(BorderColor::Accent), accent),
                    (Some(BorderColor::Server { index: 4 }), server),
                    (Some(BorderColor::Server { index: 10 }), server),
                    (None, [0u8; 4]), // The same target previously held a visible border.
                ] {
                    unsafe {
                        target.BeginDraw();
                        target.Clear(Some(&D2D1_COLOR_F::default()));
                    }
                    draw_border(&target, border, dark, 32.0, 24.0, 0.0).unwrap();
                    unsafe { target.EndDraw(None, None) }.unwrap();
                    let mut pixels = vec![0u8; (width * height * 4) as usize];
                    unsafe { bitmap.CopyPixels(std::ptr::null(), width * 4, &mut pixels) }.unwrap();
                    let edge = (2.0 * scale) as u32;
                    for y in 0..height {
                        for x in 0..width {
                            let is_edge = x < edge || x >= width - edge || y < edge || y >= height - edge;
                            let wanted = if is_edge { expected } else { [0; 4] };
                            let start = ((y * width + x) * 4) as usize;
                            for (actual, expected) in pixels[start..start + 4].iter().zip(wanted) {
                                assert!(actual.abs_diff(expected) <= 1, "{scale}x {dark} {border:?} pixel {x},{y}: {actual} vs {expected}");
                            }
                        }
                    }
                }
            }
        }
    }
}

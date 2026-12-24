//! Direct2D + DirectWrite drawing shared by the Windows server's and client's settings windows: geometry,
//! the palette (light, dark, high contrast), text measuring, the `Canvas` primitives, the pictures of
//! `dm_core::settings_thumbnail` and key caps. Each app keeps only its own text formats (`Canvas<F>`'s `F`)
//! and the drawing nobody else has (G-83 J, 2026-12-07: the two copies had drifted apart).

use dm_core::settings_thumbnail::{self, ShapeKind};
use dm_protocol::ServerPlatform;
use windows::Win32::Foundation::COLORREF;
pub use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_BEZIER_SEGMENT, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED,
    D2D1_GRADIENT_STOP,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_CAP_STYLE_ROUND,
    D2D1_DASH_STYLE_DASH, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2,
    D2D1_LINE_JOIN_ROUND, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT, D2D1_STROKE_STYLE_PROPERTIES1,
    ID2D1Bitmap, ID2D1Factory1, ID2D1HwndRenderTarget, ID2D1LinearGradientBrush, ID2D1SolidColorBrush,
    ID2D1StrokeStyle,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_TEXT_METRICS, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
    DWRITE_WORD_WRAPPING_WRAP, IDWriteFactory, IDWriteTextFormat,
};
use windows::Win32::Graphics::Gdi::{
    COLOR_GRAYTEXT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_WINDOW, COLOR_WINDOWTEXT, GetSysColor,
};
use windows::Win32::Graphics::Imaging::{
    GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom,
};
use windows::Win32::UI::WindowsAndMessaging::HICON;
use windows::core::{PCWSTR, Result};
use windows_numerics::Vector2;

// MARK: Geometry and colours

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }

    pub fn d2d(&self) -> D2D_RECT_F {
        D2D_RECT_F { left: self.x, top: self.y, right: self.x + self.w, bottom: self.y + self.h }
    }

    pub fn inset(&self, by: f32) -> Self {
        Self::new(self.x + by, self.y + by, (self.w - 2.0 * by).max(0.0), (self.h - 2.0 * by).max(0.0))
    }

    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    pub fn intersect(&self, other: Self) -> Option<Self> {
        let (x0, x1) = (self.x.max(other.x), (self.x + self.w).min(other.x + other.w));
        let (y0, y1) = (self.y.max(other.y), (self.y + self.h).min(other.y + other.h));
        (x1 > x0 && y1 > y0).then(|| Self::new(x0, y0, x1 - x0, y1 - y0))
    }
}

pub const fn color(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

pub fn with_alpha(c: D2D1_COLOR_F, a: f32) -> D2D1_COLOR_F {
    color(c.r, c.g, c.b, a)
}

pub const WHITE: D2D1_COLOR_F = color(1.0, 1.0, 1.0, 1.0);
const GRADIENT_START: D2D1_COLOR_F = color(0.467, 0.600, 0.867, 1.0);
const GRADIENT_END: D2D1_COLOR_F = color(0.337, 0.455, 0.725, 1.0);

/// The GDI colour of `c` (for native controls painted with GDI, such as an edit box).
pub fn color_to_colorref(c: D2D1_COLOR_F) -> COLORREF {
    let r = (c.r.clamp(0.0, 1.0) * 255.0).round() as u32;
    let g = (c.g.clamp(0.0, 1.0) * 255.0).round() as u32;
    let b = (c.b.clamp(0.0, 1.0) * 255.0).round() as u32;
    COLORREF(r | (g << 8) | (b << 16))
}

/// The system colours a high-contrast theme asks for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct SystemColors {
    pub window: u32,
    pub text: u32,
    pub highlight: u32,
    pub highlight_text: u32,
    pub disabled: u32,
}

impl SystemColors {
    pub fn current() -> Self {
        unsafe {
            Self {
                window: GetSysColor(COLOR_WINDOW),
                text: GetSysColor(COLOR_WINDOWTEXT),
                highlight: GetSysColor(COLOR_HIGHLIGHT),
                highlight_text: GetSysColor(COLOR_HIGHLIGHTTEXT),
                disabled: GetSysColor(COLOR_GRAYTEXT),
            }
        }
    }
}

fn system_color(rgb: u32) -> D2D1_COLOR_F {
    color((rgb & 255) as f32 / 255.0, ((rgb >> 8) & 255) as f32 / 255.0, ((rgb >> 16) & 255) as f32 / 255.0, 1.0)
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub background: D2D1_COLOR_F,
    pub sidebar: D2D1_COLOR_F,
    pub section: D2D1_COLOR_F,
    pub field: D2D1_COLOR_F,
    pub field_hover: D2D1_COLOR_F,
    pub border: D2D1_COLOR_F,
    pub divider: D2D1_COLOR_F,
    pub text: D2D1_COLOR_F,
    pub secondary: D2D1_COLOR_F,
    pub disabled: D2D1_COLOR_F,
    pub hover: D2D1_COLOR_F,
    pub brand: D2D1_COLOR_F,
    pub selection: D2D1_COLOR_F,
    pub selection_text: D2D1_COLOR_F,
    pub success: D2D1_COLOR_F,
    pub warning: D2D1_COLOR_F,
    pub danger: D2D1_COLOR_F,
    pub button_text: D2D1_COLOR_F,
    pub scrollbar: D2D1_COLOR_F,
    pub scrollbar_hover: D2D1_COLOR_F,
}

/// The settings windows' colours: the system colours in high contrast, otherwise the light or dark set.
pub fn appearance_palette(dark: bool, contrast: Option<SystemColors>) -> Palette {
    if let Some(c) = contrast {
        let (background, text, highlight, highlight_text, disabled) = (
            system_color(c.window),
            system_color(c.text),
            system_color(c.highlight),
            system_color(c.highlight_text),
            system_color(c.disabled),
        );
        return Palette {
            background,
            sidebar: background,
            section: background,
            field: background,
            field_hover: background,
            border: text,
            divider: text,
            text,
            secondary: text,
            disabled,
            hover: background,
            brand: highlight,
            selection: highlight,
            selection_text: highlight_text,
            success: text,
            warning: text,
            danger: text,
            button_text: highlight_text,
            scrollbar: text,
            scrollbar_hover: highlight,
        };
    }
    if dark {
        Palette {
            background: color(0.11, 0.11, 0.122, 1.0),
            sidebar: color(0.145, 0.145, 0.16, 1.0),
            section: color(0.145, 0.145, 0.16, 1.0),
            field: color(0.195, 0.195, 0.215, 1.0),
            field_hover: color(0.24, 0.24, 0.27, 1.0),
            border: color(1.0, 1.0, 1.0, 0.14),
            divider: color(1.0, 1.0, 1.0, 0.08),
            text: color(1.0, 1.0, 1.0, 1.0),
            secondary: color(0.67, 0.67, 0.70, 1.0),
            disabled: color(0.47, 0.47, 0.50, 1.0),
            hover: color(1.0, 1.0, 1.0, 0.07),
            brand: color(0.416, 0.557, 0.812, 1.0),
            selection: color(0.416, 0.557, 0.812, 0.22),
            selection_text: color(1.0, 1.0, 1.0, 1.0),
            success: color(0.21, 0.72, 0.49, 1.0),
            warning: color(0.95, 0.68, 0.24, 1.0),
            danger: color(0.95, 0.36, 0.28, 1.0),
            button_text: WHITE,
            scrollbar: color(1.0, 1.0, 1.0, 0.24),
            scrollbar_hover: color(1.0, 1.0, 1.0, 0.44),
        }
    } else {
        Palette {
            background: color(0.953, 0.957, 0.968, 1.0),
            sidebar: color(0.922, 0.932, 0.952, 1.0),
            section: color(1.0, 1.0, 1.0, 1.0),
            field: color(0.965, 0.970, 0.982, 1.0),
            field_hover: color(0.925, 0.935, 0.960, 1.0),
            border: color(0.0, 0.0, 0.0, 0.15),
            divider: color(0.0, 0.0, 0.0, 0.08),
            text: color(0.09, 0.15, 0.26, 1.0),
            secondary: color(0.38, 0.41, 0.46, 1.0),
            disabled: color(0.60, 0.62, 0.66, 1.0),
            hover: color(0.0, 0.0, 0.0, 0.05),
            brand: color(0.337, 0.455, 0.725, 1.0),
            selection: color(0.337, 0.455, 0.725, 0.18),
            selection_text: color(0.09, 0.15, 0.26, 1.0),
            success: color(0.15, 0.62, 0.40, 1.0),
            warning: color(0.76, 0.46, 0.04, 1.0),
            danger: color(0.84, 0.18, 0.08, 1.0),
            button_text: WHITE,
            scrollbar: color(0.0, 0.0, 0.0, 0.22),
            scrollbar_hover: color(0.0, 0.0, 0.0, 0.42),
        }
    }
}

// MARK: Text

/// A text format: wrapping, or one line cut with an ellipsis.
pub fn make_format(
    write: &IDWriteFactory,
    name: PCWSTR,
    weight: DWRITE_FONT_WEIGHT,
    size: f32,
    locale: PCWSTR,
    wrap: bool,
) -> Result<IDWriteTextFormat> {
    let format = unsafe { write.CreateTextFormat(name, None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, locale)? };
    unsafe {
        if wrap {
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
        } else {
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            let trimming = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 };
            let sign = write.CreateEllipsisTrimmingSign(&format)?;
            format.SetTrimming(&trimming, &sign)?;
        }
    }
    Ok(format)
}

pub fn measure_width(write: &IDWriteFactory, format: &IDWriteTextFormat, text: &str) -> f32 {
    let wide: Vec<u16> = text.encode_utf16().collect();
    let Ok(layout) = (unsafe { write.CreateTextLayout(&wide, format, 10_000.0, 200.0) }) else { return 0.0 };
    let mut metrics = DWRITE_TEXT_METRICS::default();
    if unsafe { layout.GetMetrics(&mut metrics) }.is_ok() { metrics.widthIncludingTrailingWhitespace.max(metrics.width) } else { 0.0 }
}

pub fn measure_wrapped_height(write: &IDWriteFactory, format: &IDWriteTextFormat, text: &str, width: f32) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    let wide: Vec<u16> = text.encode_utf16().collect();
    let Ok(layout) = (unsafe { write.CreateTextLayout(&wide, format, width.max(1.0), 10_000.0) }) else { return 18.0 };
    let mut metrics = DWRITE_TEXT_METRICS::default();
    if unsafe { layout.GetMetrics(&mut metrics) }.is_ok() { metrics.height.ceil() } else { 18.0 }
}

/// Converts a Win32 `HICON` into a Direct2D bitmap via WIC.
pub fn bitmap_from_hicon(wic: &IWICImagingFactory, target: &ID2D1HwndRenderTarget, icon: HICON) -> Option<ID2D1Bitmap> {
    unsafe {
        let wic_bitmap = wic.CreateBitmapFromHICON(icon).ok()?;
        let converter = wic.CreateFormatConverter().ok()?;
        converter.Initialize(&wic_bitmap, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
        target.CreateBitmapFromWicBitmap(&converter, None).ok()
    }
}

// MARK: Canvas

/// One frame's drawing context. `F` is the app's set of text formats.
pub struct Canvas<'a, F> {
    pub target: &'a ID2D1HwndRenderTarget,
    pub factory: &'a ID2D1Factory1,
    pub write: &'a IDWriteFactory,
    pub formats: &'a F,
    pub palette: Palette,
    pub dark: bool,
    pub high_contrast: bool,
    dashed: Option<ID2D1StrokeStyle>,
}

impl<'a, F> Canvas<'a, F> {
    pub fn new(
        target: &'a ID2D1HwndRenderTarget,
        factory: &'a ID2D1Factory1,
        write: &'a IDWriteFactory,
        formats: &'a F,
        palette: Palette,
        dark: bool,
        high_contrast: bool,
    ) -> Self {
        let props = D2D1_STROKE_STYLE_PROPERTIES1 {
            startCap: D2D1_CAP_STYLE_ROUND,
            endCap: D2D1_CAP_STYLE_ROUND,
            dashCap: D2D1_CAP_STYLE_ROUND,
            lineJoin: D2D1_LINE_JOIN_ROUND,
            dashStyle: D2D1_DASH_STYLE_DASH,
            ..Default::default()
        };
        let dashed: Option<ID2D1StrokeStyle> = unsafe { factory.CreateStrokeStyle(&props, None) }.ok().map(Into::into);
        Self { target, factory, write, formats, palette, dark, high_contrast, dashed }
    }

    pub fn brush(&self, c: D2D1_COLOR_F) -> Option<ID2D1SolidColorBrush> {
        let c = if self.high_contrast { with_alpha(c, 1.0) } else { c };
        unsafe { self.target.CreateSolidColorBrush(&c, None) }.ok()
    }

    pub fn fill_rect(&self, rect: Rect, c: D2D1_COLOR_F) {
        if let Some(brush) = self.brush(c) {
            unsafe { self.target.FillRectangle(&rect.d2d(), &brush) };
        }
    }

    pub fn fill_rounded(&self, rect: Rect, radius: f32, c: D2D1_COLOR_F) {
        if let Some(brush) = self.brush(c) {
            let rounded = D2D1_ROUNDED_RECT { rect: rect.d2d(), radiusX: radius, radiusY: radius };
            unsafe { self.target.FillRoundedRectangle(&rounded, &brush) };
        }
    }

    pub fn outline_rounded(&self, rect: Rect, radius: f32, c: D2D1_COLOR_F, width: f32) {
        self.outline_rounded_styled(rect, radius, c, width, false);
    }

    pub fn outline_rounded_styled(&self, rect: Rect, radius: f32, c: D2D1_COLOR_F, width: f32, is_dashed: bool) {
        if let Some(brush) = self.brush(c) {
            let rounded = D2D1_ROUNDED_RECT { rect: rect.d2d(), radiusX: radius, radiusY: radius };
            let style = if is_dashed { self.dashed.as_ref() } else { None };
            unsafe { self.target.DrawRoundedRectangle(&rounded, &brush, width, style) };
        }
    }

    pub fn fill_ellipse(&self, rect: Rect, c: D2D1_COLOR_F) {
        if let Some(brush) = self.brush(c) {
            let (cx, cy) = rect.center();
            let ellipse = D2D1_ELLIPSE { point: Vector2::new(cx, cy), radiusX: rect.w / 2.0, radiusY: rect.h / 2.0 };
            unsafe { self.target.FillEllipse(&ellipse, &brush) };
        }
    }

    pub fn outline_ellipse(&self, rect: Rect, c: D2D1_COLOR_F, width: f32, is_dashed: bool) {
        if let Some(brush) = self.brush(c) {
            let (cx, cy) = rect.center();
            let ellipse = D2D1_ELLIPSE { point: Vector2::new(cx, cy), radiusX: rect.w / 2.0, radiusY: rect.h / 2.0 };
            let style = if is_dashed { self.dashed.as_ref() } else { None };
            unsafe { self.target.DrawEllipse(&ellipse, &brush, width, style) };
        }
    }

    pub fn dot(&self, cx: f32, cy: f32, radius: f32, c: D2D1_COLOR_F) {
        if let Some(brush) = self.brush(c) {
            let ellipse = D2D1_ELLIPSE { point: Vector2::new(cx, cy), radiusX: radius, radiusY: radius };
            unsafe { self.target.FillEllipse(&ellipse, &brush) };
        }
    }

    pub fn line(&self, from: (f32, f32), to: (f32, f32), c: D2D1_COLOR_F, width: f32) {
        if let Some(brush) = self.brush(c) {
            unsafe { self.target.DrawLine(Vector2::new(from.0, from.1), Vector2::new(to.0, to.1), &brush, width, None) };
        }
    }

    pub fn fill_triangle(&self, a: (f32, f32), b: (f32, f32), c: (f32, f32), col: D2D1_COLOR_F) {
        let Some(brush) = self.brush(col) else { return };
        let Ok(geometry) = (unsafe { self.factory.CreatePathGeometry() }) else { return };
        let Ok(sink) = (unsafe { geometry.Open() }) else { return };
        unsafe {
            sink.BeginFigure(Vector2::new(a.0, a.1), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLine(Vector2::new(b.0, b.1));
            sink.AddLine(Vector2::new(c.0, c.1));
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            let _ = sink.Close();
            self.target.FillGeometry(&geometry, &brush, None);
        }
    }

    fn gradient(&self, rect: Rect) -> Option<ID2D1LinearGradientBrush> {
        let stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: GRADIENT_START },
            D2D1_GRADIENT_STOP { position: 1.0, color: GRADIENT_END },
        ];
        let collection = unsafe { self.target.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) }.ok()?;
        let properties = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: Vector2::new(rect.x, rect.y),
            endPoint: Vector2::new(rect.x + rect.w, rect.y + rect.h),
        };
        unsafe { self.target.CreateLinearGradientBrush(&properties, None, &collection) }.ok()
    }

    /// The brand gradient (the plain brand colour in high contrast).
    pub fn fill_gradient(&self, rect: Rect, radius: f32) {
        if self.high_contrast {
            self.fill_rounded(rect, radius, self.palette.brand);
            return;
        }
        if let Some(brush) = self.gradient(rect) {
            let rounded = D2D1_ROUNDED_RECT { rect: rect.d2d(), radiusX: radius, radiusY: radius };
            unsafe { self.target.FillRoundedRectangle(&rounded, &brush) };
        }
    }

    pub fn text(&self, text: &str, rect: Rect, format: &IDWriteTextFormat, c: D2D1_COLOR_F) {
        if let Some(brush) = self.brush(c) {
            let wide: Vec<u16> = text.encode_utf16().collect();
            unsafe { self.target.DrawText(&wide, format, &rect.d2d(), &brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL) };
        }
    }

    pub fn bitmap(&self, bitmap: &ID2D1Bitmap, dest: Rect) {
        unsafe { self.target.DrawBitmap(bitmap, Some(&dest.d2d()), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None) };
    }

    pub fn push_clip(&self, rect: Rect) {
        unsafe { self.target.PushAxisAlignedClip(&rect.d2d(), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
    }

    pub fn pop_clip(&self) {
        unsafe { self.target.PopAxisAlignedClip() };
    }

    /// Crisp anti-aliased checkmark inside `rect`.
    pub fn checkmark(&self, rect: Rect, c: D2D1_COLOR_F) {
        let p0 = (rect.x + rect.w * 0.22, rect.y + rect.h * 0.52);
        let p1 = (rect.x + rect.w * 0.43, rect.y + rect.h * 0.73);
        let p2 = (rect.x + rect.w * 0.80, rect.y + rect.h * 0.28);
        self.line(p0, p1, c, 2.0);
        self.line(p1, p2, c, 2.0);
    }

    /// Crisp downward chevron centered at `(cx, cy)`.
    pub fn chevron(&self, cx: f32, cy: f32, half: f32, c: D2D1_COLOR_F) {
        let y0 = cy - half * 0.45;
        let y1 = cy + half * 0.45;
        self.line((cx - half, y0), (cx, y1), c, 1.5);
        self.line((cx, y1), (cx + half, y0), c, 1.5);
    }

    /// Server icon (`ServerIcon`): brand gradient rounded square with Mac / Windows / stack glyph.
    pub fn server_icon(&self, rect: Rect, platform: Option<ServerPlatform>) {
        self.fill_gradient(rect, rect.w * 0.2237);
        let glyph = rect.inset(rect.w * 0.26);
        let ink = self.palette.button_text;
        match platform {
            Some(ServerPlatform::Windows) => {
                let gap = glyph.w * 0.08;
                let side = (glyph.w - gap) / 2.0;
                for (col, row) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
                    self.fill_rounded(Rect::new(glyph.x + col * (side + gap), glyph.y + row * (side + gap), side, side), glyph.w * 0.06, ink);
                }
            }
            Some(ServerPlatform::MacOs) => self.glyph_apple(glyph.inset(-rect.w * 0.03), ink),
            None => {
                let stroke = (glyph.w * 0.08).max(1.2);
                let (w, h) = (glyph.w * 0.6, glyph.h * 0.46);
                self.outline_rounded(Rect::new(glyph.x + glyph.w * 0.08, glyph.y + glyph.h * 0.1, w, h), glyph.w * 0.08, ink, stroke);
                self.outline_rounded(Rect::new(glyph.x + glyph.w * 0.32, glyph.y + glyph.h * 0.4, w, h), glyph.w * 0.08, ink, stroke);
            }
        }
    }

    fn glyph_apple(&self, rect: Rect, c: D2D1_COLOR_F) {
        let Some(brush) = self.brush(c) else { return };
        let Ok(geometry) = (unsafe { self.factory.CreatePathGeometry() }) else { return };
        let Ok(sink) = (unsafe { geometry.Open() }) else { return };
        let pt = |x: f32, y: f32| Vector2::new(rect.x + rect.w * x, rect.y + rect.h * y);
        let curve = |a: (f32, f32), b: (f32, f32), c: (f32, f32)| D2D1_BEZIER_SEGMENT {
            point1: pt(a.0, a.1),
            point2: pt(b.0, b.1),
            point3: pt(c.0, c.1),
        };
        unsafe {
            sink.BeginFigure(pt(0.50, 0.30), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddBezier(&curve((0.58, 0.24), (0.72, 0.22), (0.84, 0.30)));
            sink.AddBezier(&curve((0.70, 0.38), (0.72, 0.58), (0.88, 0.64)));
            sink.AddBezier(&curve((0.84, 0.80), (0.72, 0.96), (0.62, 0.96)));
            sink.AddBezier(&curve((0.56, 0.96), (0.54, 0.92), (0.50, 0.92)));
            sink.AddBezier(&curve((0.46, 0.92), (0.44, 0.96), (0.38, 0.96)));
            sink.AddBezier(&curve((0.26, 0.96), (0.10, 0.76), (0.10, 0.58)));
            sink.AddBezier(&curve((0.10, 0.40), (0.24, 0.26), (0.38, 0.26)));
            sink.AddBezier(&curve((0.43, 0.26), (0.47, 0.30), (0.50, 0.30)));
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.BeginFigure(pt(0.52, 0.20), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddBezier(&curve((0.52, 0.10), (0.58, 0.02), (0.68, 0.0)));
            sink.AddBezier(&curve((0.68, 0.10), (0.62, 0.19), (0.52, 0.20)));
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            let _ = sink.Close();
            self.target.FillGeometry(&geometry, &brush, None);
        }
    }
}

// MARK: Pictures of the shared thumbnail table (`dm_core::settings_thumbnail`, P-settings-thumbnail)

/// The colour of a table role (`screen`, `window`, `accent`, `outline`, `muted` …) in the light or dark set.
pub fn role_color(role: &str, is_dark: bool) -> D2D1_COLOR_F {
    let (r, g, b) = settings_thumbnail::role_rgb(role, is_dark).unwrap_or((128, 128, 128));
    color(f32::from(r) / 255.0, f32::from(g) / 255.0, f32::from(b) / 255.0, 1.0)
}

fn mix_color(a: D2D1_COLOR_F, b: D2D1_COLOR_F, amount: f32) -> D2D1_COLOR_F {
    let t = amount.clamp(0.0, 1.0);
    color(b.r + (a.r - b.r) * t, b.g + (a.g - b.g) * t, b.b + (a.b - b.b) * t, 1.0)
}

/// The height of a table picture drawn `width` wide.
pub fn thumbnail_height(width: f32) -> f32 {
    width * (settings_thumbnail::height() / settings_thumbnail::width()) as f32
}

/// Draws the table picture `name` with its top left at `(x, y)`, `width` wide.
pub fn paint_thumbnail<F>(c: &Canvas<F>, x: f32, y: f32, width: f32, name: &str) {
    paint_thumbnail_faded(c, x, y, width, name, 1.0);
}

/// Like `paint_thumbnail`, mixed toward the picture's screen colour by `1 - opacity`.
pub fn paint_thumbnail_faded<F>(c: &Canvas<F>, x: f32, y: f32, width: f32, name: &str, opacity: f32) {
    let screen = role_color("screen", c.dark);
    let tone = |role: &str| {
        let base = role_color(role, c.dark);
        if (opacity - 1.0).abs() < 0.001 { base } else { mix_color(base, screen, opacity) }
    };
    paint_shapes_toned(c, x, y, width, &settings_thumbnail::shapes(name), tone);
}

/// Draws `shapes` (on the table's 160 × 100 grid, such as `gamepad_locator`'s) with their top left at `(x, y)`, `width` wide.
pub fn paint_shapes<F>(c: &Canvas<F>, x: f32, y: f32, width: f32, shapes: &[settings_thumbnail::Shape]) {
    paint_shapes_toned(c, x, y, width, shapes, |role| role_color(role, c.dark));
}

fn paint_shapes_toned<F>(c: &Canvas<F>, x: f32, y: f32, width: f32, shapes: &[settings_thumbnail::Shape], tone: impl Fn(&str) -> D2D1_COLOR_F) {
    let scale = width / settings_thumbnail::width() as f32;
    for shape in shapes {
        let rect = Rect::new(
            x + shape.x as f32 * scale,
            y + shape.y as f32 * scale,
            shape.width as f32 * scale,
            shape.height as f32 * scale,
        );
        let radius = shape.corner_radius as f32 * scale;
        if let Some(fill) = shape.fill.as_deref() {
            match shape.kind {
                ShapeKind::Ellipse => c.fill_ellipse(rect, tone(fill)),
                ShapeKind::Rect => c.fill_rounded(rect, radius, tone(fill)),
            }
        }
        if let Some(stroke) = shape.stroke.as_deref() {
            let sw = (shape.stroke_width as f32 * scale).max(1.0);
            match shape.kind {
                ShapeKind::Ellipse => c.outline_ellipse(rect, tone(stroke), sw, shape.is_dashed),
                ShapeKind::Rect => c.outline_rounded_styled(rect, radius, tone(stroke), sw, shape.is_dashed),
            }
        }
    }
}

// MARK: Key caps

/// The app's text format for the label of a key cap.
pub trait KeyCapFormats {
    fn cap(&self) -> &IDWriteTextFormat;
}

/// Space between the lines of a key-cap rule that wraps.
pub const RULE_CAPS_LINE_GAP: f32 = 6.0;

pub fn cap_width<F: KeyCapFormats>(write: &IDWriteFactory, formats: &F, height: f32, text: &str, min_width: Option<f32>) -> f32 {
    let w = measure_width(write, formats.cap(), text);
    (w + height * 0.65).ceil().max(min_width.unwrap_or(height))
}

/// A key cap with `text`; returns its right edge.
pub fn paint_cap<F: KeyCapFormats>(c: &Canvas<F>, x: f32, y: f32, height: f32, text: &str, is_accent: bool, min_width: Option<f32>) -> f32 {
    let width = cap_width(c.write, c.formats, height, text, min_width);
    let rect = Rect::new(x, y, width, height);
    paint_cap_in(c, rect, rect, text, is_accent);
    x + width
}

/// A key cap at most `max_width` wide (and at least `min_width`, as `paint_cap`): a longer text is cut with an ellipsis
/// (the key-cap format trims) instead of running over what is beside the cap. Returns its right edge.
#[allow(clippy::too_many_arguments)]
pub fn paint_cap_within<F: KeyCapFormats>(
    c: &Canvas<F>,
    x: f32,
    y: f32,
    height: f32,
    text: &str,
    is_accent: bool,
    min_width: Option<f32>,
    max_width: f32,
) -> f32 {
    let natural = cap_width(c.write, c.formats, height, text, min_width);
    let width = natural.min(max_width.max(height));
    let rect = Rect::new(x, y, width, height);
    if width >= natural {
        paint_cap_in(c, rect, rect, text, is_accent);
    } else {
        // The cap's own padding around the text it keeps.
        let pad = height * 0.325;
        paint_cap_in(c, rect, Rect::new(x + pad, y, (width - pad * 2.0).max(0.0), height), text, is_accent);
    }
    x + width
}

fn paint_cap_in<F: KeyCapFormats>(c: &Canvas<F>, rect: Rect, text_rect: Rect, text: &str, is_accent: bool) {
    let radius = (rect.h * 0.22).max(3.0);
    let fill = if is_accent { c.palette.brand } else { role_color("window", c.dark) };
    let stroke = if is_accent { c.palette.brand } else { role_color("outline", c.dark) };
    let fg = if is_accent { c.palette.button_text } else { c.palette.text };
    c.fill_rounded(rect, radius, fill);
    c.outline_rounded(rect, radius, stroke, 1.0);
    c.text(text, text_rect, c.formats.cap(), fg);
}

fn paint_arrow_right<F>(c: &Canvas<F>, x: f32, cy: f32, length: f32, head: f32) {
    let ink = role_color("muted", c.dark);
    c.line((x, cy), (x + length, cy), ink, 1.8);
    c.fill_triangle((x + length + head, cy), (x + length, cy - head * 0.8), (x + length, cy + head * 0.8), ink);
}

/// How many lines `paint_rule` takes for these caps in `width`.
pub fn rule_line_count<F: KeyCapFormats>(write: &IDWriteFactory, formats: &F, width: f32, height: f32, from: &str, to: &[String]) -> i32 {
    let gap = (height * 0.22).max(3.0);
    let from_w = cap_width(write, formats, height, from, None);
    let arrow_len = height * 0.5;
    let head = (height * 0.22).max(3.0);
    let mut x = from_w + gap * 2.0 + arrow_len + head + gap * 2.0;
    let mut line = 0;
    for cap in to {
        let cw = cap_width(write, formats, height, cap, None);
        if x > 0.0 && x + cw > width {
            line += 1;
            x = 0.0;
        }
        x += cw + gap;
    }
    line + 1
}

/// `from` → `to…` as key caps; the last cap of `to` is the accent one.
pub fn paint_rule<F: KeyCapFormats>(c: &Canvas<F>, left: f32, top: f32, width: f32, height: f32, from: &str, to: &[String]) {
    let gap = (height * 0.22).max(3.0);
    let from_right = paint_cap(c, left, top, height, from, false, None);
    let mut x = from_right + gap * 2.0;
    let arrow_len = height * 0.5;
    let head = (height * 0.22).max(3.0);
    paint_arrow_right(c, x, top + height / 2.0, arrow_len, head);
    x += arrow_len + head + gap * 2.0;
    let mut line = 0;
    for (index, cap) in to.iter().enumerate() {
        let cw = cap_width(c.write, c.formats, height, cap, None);
        if x > left && x + cw > left + width {
            line += 1;
            x = left;
        }
        let cap_top = top + line as f32 * (height + RULE_CAPS_LINE_GAP);
        x = paint_cap(c, x, cap_top, height, cap, index + 1 == to.len(), None) + gap;
    }
}

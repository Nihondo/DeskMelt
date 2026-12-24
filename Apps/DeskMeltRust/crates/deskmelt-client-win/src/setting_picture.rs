//! GDI key-cap and button helpers used by the onboarding sheets (`onboarding.rs`).
//! The settings window's graphical previews now live in `settings_d2d.rs` (Direct2D).

use dm_client_core::settings_thumbnail;
use windows::Win32::Foundation::{COLORREF, RECT};
use windows::Win32::Graphics::Gdi::{
    CreatePen, CreateSolidBrush, DT_CALCRECT, DT_CENTER, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DeleteObject, DrawTextW,
    Ellipse, GetStockObject, HDC, HFONT, NULL_BRUSH, PS_DASH, PS_SOLID, RoundRect, SelectObject, SetBkMode, SetTextColor,
    TRANSPARENT,
};

fn color(role: &str, is_dark: bool) -> COLORREF {
    let (red, green, blue) = settings_thumbnail::role_rgb(role, is_dark).unwrap_or((128, 128, 128));
    COLORREF(u32::from(red) | (u32::from(green) << 8) | (u32::from(blue) << 16))
}

struct Piece {
    rect: (i32, i32, i32, i32),
    radius: i32,
    is_ellipse: bool,
    fill: Option<COLORREF>,
    stroke: Option<(COLORREF, i32, bool)>,
}

fn paint_pieces(hdc: HDC, pieces: &[Piece]) {
    unsafe {
        for piece in pieces {
            let (left, top, right, bottom) = piece.rect;
            let fill = piece.fill.map(|fill| CreateSolidBrush(fill));
            let pen = piece.stroke.map(|(stroke, width, is_dashed)| CreatePen(if is_dashed { PS_DASH } else { PS_SOLID }, width, stroke));
            let previous_brush = SelectObject(hdc, fill.map_or_else(|| GetStockObject(NULL_BRUSH), Into::into));
            let previous_pen = SelectObject(hdc, pen.map_or_else(|| GetStockObject(windows::Win32::Graphics::Gdi::NULL_PEN), Into::into));
            if piece.is_ellipse {
                let _ = Ellipse(hdc, left, top, right, bottom);
            } else {
                let _ = RoundRect(hdc, left, top, right, bottom, piece.radius * 2, piece.radius * 2);
            }
            SelectObject(hdc, previous_brush);
            SelectObject(hdc, previous_pen);
            if let Some(fill) = fill {
                let _ = DeleteObject(fill.into());
            }
            if let Some(pen) = pen {
                let _ = DeleteObject(pen.into());
            }
        }
    }
}

fn text_color(is_accent: bool, is_dark: bool) -> COLORREF {
    if is_accent || is_dark { COLORREF(0x00FF_FFFF) } else { COLORREF(0x0020_2020) }
}

fn cap_width(hdc: HDC, font: HFONT, height: i32, text: &str, min_width: Option<i32>) -> i32 {
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    unsafe {
        let previous_font = SelectObject(hdc, font.into());
        let mut measure = RECT::default();
        DrawTextW(hdc, &mut wide, &mut measure, DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX);
        SelectObject(hdc, previous_font);
        (measure.right - measure.left + (height / 3) * 2).max(min_width.unwrap_or(height))
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_cap(hdc: HDC, font: HFONT, (x, y): (i32, i32), height: i32, text: &str, is_accent: bool, is_dark: bool, min_width: Option<i32>) -> i32 {
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    unsafe {
        let previous_font = SelectObject(hdc, font.into());
        let width = cap_width(hdc, font, height, text, min_width);
        paint_pieces(hdc, &[Piece {
            rect: (x, y, x + width, y + height),
            radius: (height / 5).max(3),
            is_ellipse: false,
            fill: Some(color(if is_accent { "accent" } else { "window" }, is_dark)),
            stroke: Some((color(if is_accent { "accent" } else { "outline" }, is_dark), 1, false)),
        }]);
        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, text_color(is_accent, is_dark));
        let mut inside = RECT { left: x, top: y, right: x + width, bottom: y + height };
        DrawTextW(hdc, &mut wide, &mut inside, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
        SelectObject(hdc, previous_font);
        x + width
    }
}

/// Key caps in a row that ends at `right` (used by `onboarding.rs`'s shortcut sheet), `height` high.
pub fn paint_caps_right(hdc: HDC, font: HFONT, (right, top): (i32, i32), height: i32, caps: &[&str], is_dark: bool) {
    let gap = (height / 6).max(2);
    let widths: Vec<i32> = caps.iter().map(|cap| cap_width(hdc, font, height, cap, None)).collect();
    let total = widths.iter().sum::<i32>() + gap * (caps.len() as i32 - 1).max(0);
    let mut x = right - total;
    for cap in caps {
        x = paint_cap(hdc, font, (x, top), height, cap, false, is_dark, None) + gap;
    }
}

/// Rounded button / segment in GDI (used by `onboarding.rs`).
pub fn paint_segment(hdc: HDC, font: HFONT, (left, top, right, bottom): (i32, i32, i32, i32), text: &str, is_selected: bool, has_focus: bool, is_dark: bool) {
    let height = bottom - top;
    let frame = if has_focus || is_selected { color("accent", is_dark) } else { color("outline", is_dark) };
    paint_pieces(hdc, &[Piece {
        rect: (left, top, right, bottom),
        radius: (height / 4).max(3),
        is_ellipse: false,
        fill: Some(color(if is_selected { "accent" } else { "window" }, is_dark)),
        stroke: Some((frame, if has_focus { 3 } else { 1 }, false)),
    }]);
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    unsafe {
        let previous = SelectObject(hdc, font.into());
        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, text_color(is_selected, is_dark));
        let mut inside = RECT { left, top, right, bottom };
        DrawTextW(hdc, &mut wide, &mut inside, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
        SelectObject(hdc, previous);
    }
}

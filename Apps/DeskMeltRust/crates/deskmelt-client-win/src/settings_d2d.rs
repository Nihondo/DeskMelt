//! The client settings window's text formats and graphical previews (Direct2D + DirectWrite).
//!
//! The drawing base (geometry, palette, `Canvas`, the pictures of the shared thumbnail table, key caps) is
//! `dm_win::d2d`, shared with the server's settings window (G-83 J, 2026-12-07); this file keeps the client's
//! own pictures: the keyboard diagrams of `dm_client_core::keyboard_diagram`, option cards, legends and the
//! "Identify Keyboard" figure.

use dm_client_core::keyboard_diagram::{self, Layout};
use dm_client_core::overlay::Language;
use dm_client_core::settings_form::{self, Field, Preview};
pub use dm_win::d2d::*;
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_TRAILING, IDWriteFactory, IDWriteTextFormat,
};
use windows::core::{Result, w};

/// The settings window's drawing context with the client's text formats.
pub type Canvas<'a> = dm_win::d2d::Canvas<'a, Formats>;

pub struct Formats {
    pub heading: IDWriteTextFormat,
    pub body: IDWriteTextFormat,
    pub body_vcenter: IDWriteTextFormat,
    pub body_right_vcenter: IDWriteTextFormat,
    pub wrap: IDWriteTextFormat,
    pub note: IDWriteTextFormat,
    pub button: IDWriteTextFormat,
    pub button_bold: IDWriteTextFormat,
    pub card_label: IDWriteTextFormat,
    pub card_label_bold: IDWriteTextFormat,
    pub legend: IDWriteTextFormat,
    pub cap: IDWriteTextFormat,
    pub icon: IDWriteTextFormat,
    pub about_title: IDWriteTextFormat,
    pub about_sub: IDWriteTextFormat,
    pub info_value: IDWriteTextFormat,
    pub mono: IDWriteTextFormat,
}

impl KeyCapFormats for Formats {
    fn cap(&self) -> &IDWriteTextFormat {
        &self.cap
    }
}

impl Formats {
    pub fn new(write: &IDWriteFactory, language: Language) -> Result<Self> {
        let ui = w!("Segoe UI");
        let locale = match language {
            Language::English => w!("en-us"),
            Language::Japanese => w!("ja-jp"),
        };
        let normal = DWRITE_FONT_WEIGHT_NORMAL;
        let semi = DWRITE_FONT_WEIGHT_SEMI_BOLD;

        let heading = make_format(write, ui, semi, 14.5, locale, false)?;
        let body = make_format(write, ui, normal, 13.5, locale, false)?;
        let body_vcenter = make_format(write, ui, normal, 13.5, locale, false)?;
        let body_right_vcenter = make_format(write, ui, normal, 13.5, locale, false)?;
        let wrap = make_format(write, ui, normal, 13.5, locale, true)?;
        let note = make_format(write, ui, normal, 12.5, locale, true)?;
        let button = make_format(write, ui, normal, 13.0, locale, false)?;
        let button_bold = make_format(write, ui, semi, 13.0, locale, false)?;
        let card_label = make_format(write, ui, normal, 12.0, locale, false)?;
        let card_label_bold = make_format(write, ui, semi, 12.0, locale, false)?;
        let legend = make_format(write, ui, normal, 12.0, locale, false)?;
        let cap = make_format(write, ui, semi, 11.5, locale, false)?;
        let icon = make_format(write, w!("Segoe MDL2 Assets"), normal, 15.0, w!("en-us"), false)?;
        let about_title = make_format(write, ui, semi, 18.0, locale, false)?;
        let about_sub = make_format(write, ui, normal, 13.0, locale, true)?;
        let info_value = make_format(write, ui, normal, 13.0, locale, true)?;
        let mono = make_format(write, w!("Consolas"), normal, 12.0, locale, true)?;

        unsafe {
            body_vcenter.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            body_right_vcenter.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            body_right_vcenter.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
            button.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            button.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            button_bold.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            button_bold.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            card_label.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            card_label.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            card_label_bold.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            card_label_bold.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            legend.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            cap.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            cap.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            icon.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            icon.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            about_title.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            about_sub.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            info_value.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
        }

        Ok(Self {
            heading,
            body,
            body_vcenter,
            body_right_vcenter,
            wrap,
            note,
            button,
            button_bold,
            card_label,
            card_label_bold,
            legend,
            cap,
            icon,
            about_title,
            about_sub,
            info_value,
            mono,
        })
    }
}

// MARK: Graphical settings artwork (Direct2D)

pub const THUMB_WIDTH: f32 = 128.0;
pub const THUMB_HEIGHT: f32 = THUMB_WIDTH * 100.0 / 160.0;
pub const MODIFIER_ROW_HEIGHT: f32 = 24.0;
pub const RULE_CAPS_HEIGHT: f32 = 24.0;

fn paint_keyboard_layout(c: &Canvas, x: f32, y: f32, width: f32, layout: Layout) {
    let unit = width / keyboard_diagram::UNITS_WIDE as f32;
    let gap = unit * 0.07;
    let highlighted = keyboard_diagram::distinguishing(layout);
    for (index, key) in keyboard_diagram::keys(layout).into_iter().enumerate() {
        let is_hl = highlighted.contains(&index);
        let fill = role_color(if is_hl { "accent" } else { "window" }, c.dark);
        let stroke = role_color(if is_hl { "accent" } else { "outline" }, c.dark);
        let radius = (unit * 0.16).max(1.0);
        for r in &key.rects {
            let rect = Rect::new(
                x + r.x as f32 * unit + gap,
                y + r.y as f32 * unit + gap,
                (r.width as f32 * unit - 2.0 * gap).max(1.0),
                (r.height as f32 * unit - 2.0 * gap).max(1.0),
            );
            c.fill_rounded(rect, radius, fill);
            c.outline_rounded(rect, radius, stroke, 0.8);
        }
    }
}

pub fn paint_keyboard(c: &Canvas, x: f32, y: f32, width: f32, layout: Option<Layout>) {
    match layout {
        Some(layout) => paint_keyboard_layout(c, x, y, width, layout),
        None => {
            let height = width * keyboard_diagram::ROW_COUNT as f32 / keyboard_diagram::UNITS_WIDE as f32;
            let half = width / 2.0;
            for (layout, clip_x) in [(Layout::Ansi, x), (Layout::Jis, x + half)] {
                c.push_clip(Rect::new(clip_x, y, half, height));
                paint_keyboard_layout(c, x, y, width, layout);
                c.pop_clip();
            }
        }
    }
}

pub fn paint_option(c: &Canvas, x: f32, y: f32, width: f32, field: Field, index: i32) {
    match field.preview() {
        Some(Preview::Thumbnails(names)) => {
            if let Some(name) = usize::try_from(index).ok().and_then(|i| names.get(i)) {
                paint_thumbnail(c, x, y, width, name);
            }
        }
        Some(Preview::Keyboard) => paint_keyboard(c, x, y, width, settings_form::keyboard_layout_preview(index)),
        Some(Preview::ModifierKeys | Preview::FadedWindow) | None => {}
    }
}

pub fn paint_faded_window(c: &Canvas, x: f32, y: f32, width: f32, opacity: f32) {
    paint_thumbnail(c, x, y, width, "fadeScreen");
    paint_thumbnail_faded(c, x, y, width, "fadeInactiveWindow", opacity);
    paint_thumbnail(c, x, y, width, "fadeActiveWindow");
}

pub fn preview_height(field: Field) -> Option<f32> {
    match field.preview()? {
        Preview::Thumbnails(_) | Preview::FadedWindow => Some(THUMB_HEIGHT),
        Preview::Keyboard => Some(THUMB_WIDTH * keyboard_diagram::ROW_COUNT as f32 / keyboard_diagram::UNITS_WIDE as f32),
        Preview::ModifierKeys => Some(2.0 * MODIFIER_ROW_HEIGHT + 4.0),
    }
}

pub fn paint_modifier_keys(c: &Canvas, left: f32, top: f32, index: i32) {
    for (row, (pc_key, mac_key)) in settings_form::modifier_mapping_preview(index).into_iter().enumerate() {
        paint_rule(c, left, top + row as f32 * (MODIFIER_ROW_HEIGHT + 4.0), 300.0, MODIFIER_ROW_HEIGHT, pc_key, &[mac_key.to_string()]);
    }
}

pub fn paint_caps_label(c: &Canvas, rect: Rect, caps: &[&str], description: &str) {
    let cap_h = (rect.h - 4.0).clamp(18.0, 22.0);
    let cap_y = rect.y + (rect.h - cap_h) / 2.0;
    let gap = (cap_h * 0.2).max(3.0);
    let mut x = rect.x;
    for cap in caps {
        x = paint_cap(c, x, cap_y, cap_h, cap, false, None) + gap;
    }
    let text_rect = Rect::new(x + gap, rect.y, (rect.x + rect.w - (x + gap)).max(0.0), rect.h);
    c.text(description, text_rect, &c.formats.body_vcenter, c.palette.text);
}

pub fn paint_legend(c: &Canvas, left: f32, top: f32, total_width: f32, names: &[(&str, &str)]) -> f32 {
    let gap = 12.0;
    let count = names.len().max(1) as f32;
    let pic_w = ((total_width - gap * (count - 1.0)) / count).min(THUMB_WIDTH);
    let pic_h = pic_w * 100.0 / 160.0;
    let used = pic_w * count + gap * (count - 1.0);
    let start_x = left + (total_width - used) / 2.0;
    for (index, (picture, name)) in names.iter().enumerate() {
        let x = start_x + index as f32 * (pic_w + gap);
        paint_thumbnail(c, x, top, pic_w, picture);
        c.text(name, Rect::new(x, top + pic_h + 4.0, pic_w, 18.0), &c.formats.legend, c.palette.secondary);
    }
    pic_h + 22.0
}

pub fn legend_height(total_width: f32, count: usize) -> f32 {
    let gap = 12.0;
    let count = count.max(1) as f32;
    let pic_w = ((total_width - gap * (count - 1.0)) / count).min(THUMB_WIDTH);
    pic_w * 100.0 / 160.0 + 22.0
}

#[allow(clippy::too_many_arguments)]
pub fn paint_card(
    c: &Canvas,
    rect: Rect,
    field: Field,
    index: i32,
    label: &str,
    is_selected: bool,
    is_hovered: bool,
    has_focus: bool,
) {
    let pad = settings_form::CARD_PADDING as f32;
    let label_h = settings_form::CARD_LABEL_HEIGHT as f32;
    let frame_rect = Rect::new(rect.x, rect.y, rect.w, rect.h - label_h);
    let stroke_width = if is_selected { 2.5 } else if has_focus { 2.0 } else { 1.0 };
    let border = if is_selected || has_focus {
        c.palette.brand
    } else if is_hovered {
        with_alpha(c.palette.brand, 0.55)
    } else {
        role_color("outline", c.dark)
    };
    let inset = stroke_width / 2.0;
    c.fill_rounded(frame_rect.inset(inset), 8.0, role_color("screen", c.dark));
    if is_hovered && !is_selected {
        c.fill_rounded(frame_rect.inset(inset), 8.0, c.palette.hover);
    }
    c.outline_rounded(frame_rect.inset(inset), 8.0, border, stroke_width);

    let picture_width = (rect.w - 2.0 * pad).max(1.0);
    paint_option(c, rect.x + pad, rect.y + pad, picture_width, field, index);

    let label_rect = Rect::new(rect.x, rect.y + rect.h - label_h, rect.w, label_h);
    let (fmt, fg) = if is_selected { (&c.formats.card_label_bold, c.palette.text) } else { (&c.formats.card_label, c.palette.secondary) };
    c.text(label, label_rect, fmt, fg);
}

pub enum IdentifyFigure {
    RightOfLeftShift,
    LeftOfRightShift,
    Found(Layout),
}

pub fn identify_height(figure: &IdentifyFigure, width: f32) -> f32 {
    match figure {
        IdentifyFigure::Found(_) => (width * keyboard_diagram::ROW_COUNT as f32 / keyboard_diagram::UNITS_WIDE as f32).ceil(),
        _ => {
            let key = width / 7.0;
            (key + key * 2.0 / 3.0 + key / 4.0 + 4.0).ceil()
        }
    }
}

pub fn paint_identify(c: &Canvas, left: f32, top: f32, width: f32, figure: &IdentifyFigure) {
    match figure {
        IdentifyFigure::Found(layout) => paint_keyboard(c, left, top, width, Some(*layout)),
        IdentifyFigure::RightOfLeftShift | IdentifyFigure::LeftOfRightShift => {
            let key = width / 7.0;
            let shift_w = key * 3.0;
            let arrow = key * 2.0 / 3.0;
            let key_top = top + arrow + key / 4.0;
            let is_left = matches!(figure, IdentifyFigure::RightOfLeftShift);
            let (shift_x, asked_x) = if is_left { (left, left + shift_w + key / 4.0) } else { (left + key + key / 4.0, left) };
            paint_cap(c, shift_x, key_top, key, "Shift", false, Some(shift_w));
            paint_cap(c, asked_x, key_top, key, "?", true, Some(key));
            let middle = asked_x + key / 2.0;
            let shaft = (key / 8.0).max(2.0);
            let accent = c.palette.brand;
            c.fill_rect(Rect::new(middle - shaft, top, shaft * 2.0, arrow * 0.55), accent);
            c.fill_triangle((middle - key * 0.25, top + arrow * 0.5), (middle + key * 0.25, top + arrow * 0.5), (middle, top + arrow), accent);
        }
    }
}
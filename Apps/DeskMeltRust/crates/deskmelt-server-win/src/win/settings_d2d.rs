//! The server settings window's text formats and pictures (Direct2D + DirectWrite).
//!
//! The drawing base (geometry, palette, `Canvas`, the pictures of the shared thumbnail table, key caps) and the
//! dark popup menus are `dm_win::d2d` and `dm_win::menu_theme`, shared with the client's settings window
//! (G-83 J, 2026-12-07: this file used to hold a copy of each).

pub use dm_win::d2d::*;
pub use dm_win::menu_theme::{MenuTheme, draw as draw_menu, measure as measure_menu};
pub use dm_win::theme::high_contrast;
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_TRAILING, IDWriteFactory,
    IDWriteTextFormat,
};
use windows::core::{Result, w};

/// The settings window's drawing context with the server's text formats.
pub type Canvas<'a> = dm_win::d2d::Canvas<'a, Formats>;

pub struct Formats {
    pub title: IDWriteTextFormat,
    pub heading: IDWriteTextFormat,
    pub badge: IDWriteTextFormat,
    pub body: IDWriteTextFormat,
    pub body_vcenter: IDWriteTextFormat,
    pub body_right_vcenter: IDWriteTextFormat,
    pub status_right: IDWriteTextFormat,
    pub wrap: IDWriteTextFormat,
    pub note: IDWriteTextFormat,
    pub button: IDWriteTextFormat,
    pub button_semibold: IDWriteTextFormat,
    pub cap: IDWriteTextFormat,
    pub icon: IDWriteTextFormat,
    pub mono_right: IDWriteTextFormat,
    pub code_center: IDWriteTextFormat,
    pub about_title: IDWriteTextFormat,
    pub about_sub: IDWriteTextFormat,
    pub info_value: IDWriteTextFormat,
}

impl KeyCapFormats for Formats {
    fn cap(&self) -> &IDWriteTextFormat {
        &self.cap
    }
}

impl Formats {
    pub fn new(write: &IDWriteFactory) -> Result<Self> {
        let ui = w!("Segoe UI");
        let is_ja = dm_win::locale::preferred_ui_languages()
            .first()
            .is_some_and(|tag| tag.to_ascii_lowercase().starts_with("ja"));
        let locale = if is_ja { w!("ja-jp") } else { w!("en-us") };
        let normal = DWRITE_FONT_WEIGHT_NORMAL;
        let semi = DWRITE_FONT_WEIGHT_SEMI_BOLD;
        let bold = DWRITE_FONT_WEIGHT_BOLD;

        let title = make_format(write, ui, bold, 20.0, locale, false)?;
        let heading = make_format(write, ui, semi, 14.0, locale, false)?;
        let badge = make_format(write, ui, bold, 12.5, w!("en-us"), false)?;
        let body = make_format(write, ui, normal, 13.5, locale, false)?;
        let body_vcenter = make_format(write, ui, normal, 13.5, locale, false)?;
        let body_right_vcenter = make_format(write, ui, normal, 13.5, locale, false)?;
        let status_right = make_format(write, ui, semi, 13.0, locale, false)?;
        let wrap = make_format(write, ui, normal, 13.5, locale, true)?;
        let note = make_format(write, ui, normal, 12.5, locale, true)?;
        let button = make_format(write, ui, normal, 13.0, locale, false)?;
        let button_semibold = make_format(write, ui, semi, 13.0, locale, false)?;
        let cap = make_format(write, ui, semi, 11.5, locale, false)?;
        let icon = make_format(write, w!("Segoe MDL2 Assets"), normal, 15.0, w!("en-us"), false)?;
        let mono_right = make_format(write, w!("Consolas"), normal, 14.0, w!("en-us"), false)?;
        let code_center = make_format(write, w!("Consolas"), semi, 18.0, w!("en-us"), false)?;
        let about_title = make_format(write, ui, semi, 18.0, locale, false)?;
        let about_sub = make_format(write, ui, normal, 13.0, locale, true)?;
        let info_value = make_format(write, ui, normal, 13.0, locale, true)?;

        unsafe {
            badge.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            badge.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            body_vcenter.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            body_right_vcenter.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            body_right_vcenter.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
            status_right.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            status_right.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
            button.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            button.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            button_semibold.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            button_semibold.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            cap.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            cap.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            icon.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            icon.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            mono_right.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
            mono_right.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            code_center.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            code_center.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            about_title.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            about_sub.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            info_value.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
        }

        Ok(Self {
            title,
            heading,
            badge,
            body,
            body_vcenter,
            body_right_vcenter,
            status_right,
            wrap,
            note,
            button,
            button_semibold,
            cap,
            icon,
            mono_right,
            code_center,
            about_title,
            about_sub,
            info_value,
        })
    }
}

// MARK: Server pictures

pub const COMMAND_ROW_HEIGHT: f32 = 24.0;
pub const COMMAND_PICTURE_HEIGHT: f32 = COMMAND_ROW_HEIGHT * 2.0 + 4.0;
pub const TAILSCALE_WIDTH: f32 = 148.0;
/// The thumbnail table's pictures are 160 × 100.
pub const TAILSCALE_HEIGHT: f32 = TAILSCALE_WIDTH * 100.0 / 160.0;

/// The Command key mapping as key-cap rules, like the client's modifier-key picture (`paint_modifier_keys`).
pub fn paint_command_keys(c: &Canvas, left: f32, top: f32, rows: &[(String, String)]) {
    for (index, (from, to)) in rows.iter().enumerate() {
        let y = top + index as f32 * (COMMAND_ROW_HEIGHT + 4.0);
        paint_rule(c, left, y, 300.0, COMMAND_ROW_HEIGHT, from, std::slice::from_ref(to));
    }
}

/// Who can connect: the table's `tailscaleOwnDevices` / `tailscaleOtherUsers`, as on the Mac server.
pub fn paint_tailscale(c: &Canvas, left: f32, top: f32, width: f32, allows_others: bool) {
    let name = if allows_others { "tailscaleOtherUsers" } else { "tailscaleOwnDevices" };
    paint_thumbnail(c, left, top, width, name);
}

//! Drop-down list combo boxes (`CBS_DROPDOWNLIST`) in the dark theme (W-106). `DarkMode_CFD` darkens a combo box with an
//! edit field, but a drop-down list kept the light visual style (a white field with black text in the dark settings window,
//! 2026-12-05), so its face is painted here: the field colour, a thin border (the brand colour while it has the focus or is
//! open), the chosen item's text and a chevron. The list that drops down gets no visual style and its colours from
//! `WM_CTLCOLORLISTBOX`, which the combo box itself is asked and answers here: a themed list painted itself white whatever
//! the answer (checked on windows-pc, `docs/tests/w106-dark-combo-20261205/`). Applied only in the dark theme; a window made
//! again for the light theme makes its combo boxes again, without this.

use std::cell::Cell;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{HDC, SetBkColor};
use windows::Win32::UI::Controls::{COMBOBOXINFO, GetComboBoxInfo, SetWindowTheme};
use windows::core::w;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreatePen, CreateSolidBrush, DT_END_ELLIPSIS, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DeleteObject, DrawTextW,
    EndPaint, FillRect, GetStockObject, HBRUSH, HFONT, InvalidateRect, LineTo, MoveToEx, NULL_BRUSH, PAINTSTRUCT, PS_SOLID,
    RoundRect, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, IsWindowEnabled};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    CB_GETCURSEL, CB_GETDROPPEDSTATE, CB_GETLBTEXT, CB_GETLBTEXTLEN, GetClientRect, GetParent,
    SendMessageW, WM_CTLCOLORLISTBOX, WM_CTLCOLORSTATIC,
    WM_ENABLE, WM_ERASEBKGND, WM_GETFONT, WM_KILLFOCUS, WM_NCDESTROY, WM_PAINT, WM_SETFOCUS,
};

use crate::add_server::{DARK_BACKGROUND, DARK_FIELD, DARK_TEXT};

const SUBCLASS_ID: usize = 0x4443_4D42;
const BORDER: COLORREF = rgb(78, 78, 84);
const FOCUS_BORDER: COLORREF = rgb(119, 153, 221);
const DISABLED_TEXT: COLORREF = rgb(120, 120, 126);
const CHEVRON: COLORREF = rgb(190, 190, 196);

thread_local! {
    /// The brush of the drop-down list's background, made once and kept for the life of the thread (the UI thread).
    static LIST_BRUSH: Cell<Option<HBRUSH>> = const { Cell::new(None) };
}

const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF(r as u32 | (g as u32) << 8 | (b as u32) << 16)
}

/// Paints `combo`'s face in the dark theme from now on.
pub fn apply(combo: HWND) {
    unsafe {
        let _ = SetWindowSubclass(combo, Some(procedure), SUBCLASS_ID, 0);
        let mut info = COMBOBOXINFO { cbSize: size_of::<COMBOBOXINFO>() as u32, ..Default::default() };
        // No visual style for the list: a themed one painted itself white whatever `WM_CTLCOLORLISTBOX` answered.
        if GetComboBoxInfo(combo, &mut info).is_ok() && !info.hwndList.is_invalid() {
            let _ = SetWindowTheme(info.hwndList, w!(""), w!(""));
        }
        let _ = InvalidateRect(Some(combo), None, true);
    }
}

unsafe extern "system" fn procedure(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM, _id: usize, _data: usize) -> LRESULT {
    match message {
        WM_PAINT => {
            paint(window);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_CTLCOLORLISTBOX => {
            let dc = HDC(wparam.0 as *mut _);
            unsafe {
                SetTextColor(dc, DARK_TEXT);
                SetBkColor(dc, DARK_FIELD);
            }
            let brush = LIST_BRUSH.with(|cell| {
                cell.get().unwrap_or_else(|| {
                    let brush = unsafe { CreateSolidBrush(DARK_FIELD) };
                    cell.set(Some(brush));
                    brush
                })
            });
            LRESULT(brush.0 as isize)
        }
        WM_SETFOCUS | WM_KILLFOCUS | WM_ENABLE => {
            let result = unsafe { DefSubclassProc(window, message, wparam, lparam) };
            unsafe {
                let _ = InvalidateRect(Some(window), None, false);
            }
            result
        }
        WM_NCDESTROY => {
            unsafe {
                let _ = RemoveWindowSubclass(window, Some(procedure), SUBCLASS_ID);
                DefSubclassProc(window, message, wparam, lparam)
            }
        }
        _ => unsafe { DefSubclassProc(window, message, wparam, lparam) },
    }
}

/// The chosen item's text (empty when nothing is chosen).
fn chosen_text(window: HWND) -> Vec<u16> {
    unsafe {
        let index = SendMessageW(window, CB_GETCURSEL, None, None).0;
        if index < 0 {
            return Vec::new();
        }
        let length = SendMessageW(window, CB_GETLBTEXTLEN, Some(WPARAM(index as usize)), None).0;
        if length <= 0 {
            return Vec::new();
        }
        let mut text = vec![0u16; length as usize + 1];
        let copied = SendMessageW(window, CB_GETLBTEXT, Some(WPARAM(index as usize)), Some(LPARAM(text.as_mut_ptr() as isize))).0;
        text.truncate(copied.max(0) as usize);
        text
    }
}

fn paint(window: HWND) {
    let mut paint = PAINTSTRUCT::default();
    let dc = unsafe { BeginPaint(window, &mut paint) };
    let scale = unsafe { GetDpiForWindow(window) }.max(96) as f32 / 96.0;
    let s = |value: f32| (value * scale).round() as i32;
    let mut area = RECT::default();
    unsafe {
        let _ = GetClientRect(window, &mut area);
        // Behind the rounded corners: what the parent paints under its labels.
        let parent_brush = GetParent(window)
            .ok()
            .map(|parent| HBRUSH(SendMessageW(parent, WM_CTLCOLORSTATIC, Some(WPARAM(dc.0 as usize)), Some(LPARAM(window.0 as isize))).0 as *mut _))
            .filter(|brush| !brush.is_invalid());
        match parent_brush {
            Some(brush) => {
                FillRect(dc, &area, brush);
            }
            None => {
                let brush = CreateSolidBrush(DARK_BACKGROUND);
                FillRect(dc, &area, brush);
                let _ = DeleteObject(brush.into());
            }
        }
        let is_active = GetFocus() == window || SendMessageW(window, CB_GETDROPPEDSTATE, None, None).0 != 0;
        let is_enabled = IsWindowEnabled(window).as_bool();
        let pen = CreatePen(PS_SOLID, 1, if is_active { FOCUS_BORDER } else { BORDER });
        let fill = CreateSolidBrush(DARK_FIELD);
        let (previous_pen, previous_brush) = (SelectObject(dc, pen.into()), SelectObject(dc, fill.into()));
        let corner = s(8.0);
        let _ = RoundRect(dc, area.left, area.top, area.right, area.bottom, corner, corner);
        SelectObject(dc, GetStockObject(NULL_BRUSH));
        SelectObject(dc, previous_pen);
        let _ = DeleteObject(pen.into());

        // The text, in the combo box's own font.
        let font = HFONT(SendMessageW(window, WM_GETFONT, None, None).0 as *mut _);
        let previous_font = (!font.is_invalid()).then(|| SelectObject(dc, font.into()));
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, if is_enabled { DARK_TEXT } else { DISABLED_TEXT });
        let chevron_width = s(26.0);
        let mut text_area = RECT { left: area.left + s(9.0), top: area.top, right: area.right - chevron_width, bottom: area.bottom };
        let mut text = chosen_text(window);
        if !text.is_empty() {
            DrawTextW(dc, &mut text, &mut text_area, DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX);
        }
        if let Some(previous) = previous_font {
            SelectObject(dc, previous);
        }

        // The chevron.
        let stroke = s(1.5).max(1);
        let chevron = CreatePen(PS_SOLID, stroke, if is_enabled { CHEVRON } else { DISABLED_TEXT });
        let previous = SelectObject(dc, chevron.into());
        let (centre_x, centre_y, half) = (area.right - chevron_width / 2 - s(2.0), (area.top + area.bottom) / 2, s(4.0));
        let _ = MoveToEx(dc, centre_x - half, centre_y - half / 2, None);
        let _ = LineTo(dc, centre_x, centre_y + half / 2);
        let _ = LineTo(dc, centre_x + half + 1, centre_y - half / 2 - 1);
        SelectObject(dc, previous);
        let _ = DeleteObject(chevron.into());
        SelectObject(dc, previous_brush);
        let _ = DeleteObject(fill.into());
        let _ = EndPaint(window, &paint);
    }
}

//! The six rounded boxes of the code "Pair with Code" shows on a server (G-94; `OneTimeCodeField` on the Mac and iPad):
//! one child window that takes the keys — digits, Backspace, Ctrl+V — and draws one digit in each box. Its window text
//! is the digits, so `GetWindowTextW` reads it like an EDIT's, and it tells its parent of a change with `WM_COMMAND` /
//! `EN_CHANGE`, as an EDIT does.

use std::cell::Cell;

use dm_client_core::main_view::{SIX_DIGITS, six_digits};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreatePen, CreateSolidBrush, DT_CENTER, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DeleteObject, DrawTextW,
    EndPaint, FillRect, HFONT, InvalidateRect, PAINTSTRUCT, PS_SOLID, RoundRect, SelectObject, SetBkMode, SetTextColor,
    TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::Ime::{ImmAssociateContextEx, HIMC};
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DLGC_WANTCHARS, DefWindowProcW, GWLP_USERDATA, GetClientRect, GetParent, GetWindowLongPtrW,
    GetWindowTextLengthW, GetWindowTextW, HMENU, IDC_ARROW, LoadCursorW, RegisterClassW, SendMessageW, SetWindowLongPtrW,
    SetWindowTextW, WINDOW_STYLE, WM_CHAR, WM_COMMAND, WM_ERASEBKGND, WM_GETDLGCODE, WM_KILLFOCUS, WM_LBUTTONDOWN,
    WM_NCDESTROY, WM_PAINT, WM_PASTE, WM_SETFOCUS, WM_SETTEXT, WNDCLASSW, WS_CHILD, WS_TABSTOP, WS_VISIBLE,
};
use windows::core::{HSTRING, PCWSTR, w};

const EN_CHANGE: usize = 0x0300;
/// A box and the space after it, in DIPs.
const BOX_WIDTH: f32 = 40.0;
const BOX_GAP: f32 = 8.0;
/// The width of all six boxes, in DIPs.
pub const WIDTH: i32 = (BOX_WIDTH * SIX_DIGITS as f32 + BOX_GAP * (SIX_DIGITS - 1) as f32) as i32;

struct State {
    id: i32,
    scale: f32,
    font: HFONT,
    dark: bool,
    has_focus: Cell<bool>,
}

const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF(r as u32 | (g as u32) << 8 | (b as u32) << 16)
}

/// Makes the boxes at `rect` (DIPs) of `parent`; `font` stays the caller's.
pub fn create(parent: HWND, id: i32, rect: (i32, i32, i32, i32), scale: f32, font: HFONT, dark: bool) -> HWND {
    let Ok(instance) = (unsafe { GetModuleHandleW(None) }) else { return HWND::default() };
    let class = WNDCLASSW {
        lpfnWndProc: Some(procedure),
        hInstance: instance.into(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: w!("DeskMeltCodeBoxes"),
        ..Default::default()
    };
    unsafe { RegisterClassW(&class) };
    let s = |value: i32| (value as f32 * scale).round() as i32;
    let window = unsafe {
        CreateWindowExW(
            Default::default(),
            w!("DeskMeltCodeBoxes"),
            PCWSTR::null(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(0),
            s(rect.0),
            s(rect.1),
            s(rect.2),
            s(rect.3),
            Some(parent),
            Some(HMENU(id as usize as *mut _)),
            Some(instance.into()),
            None,
        )
    }
    .unwrap_or_default();
    if window.is_invalid() {
        // No window to own the state: it would never be freed (`WM_NCDESTROY`).
        return window;
    }
    let state = Box::new(State { id, scale, font, dark, has_focus: Cell::new(false) });
    unsafe { SetWindowLongPtrW(window, GWLP_USERDATA, Box::into_raw(state) as isize) };
    // No input method for the boxes: with Japanese input on, a digit would otherwise wait as a full-width one for
    // Enter. The digits come straight as WM_CHAR, whatever mode the IME is in (G-94).
    let _ = unsafe { ImmAssociateContextEx(window, HIMC::default(), 0) };
    window
}

fn state<'a>(window: HWND) -> Option<&'a State> {
    unsafe { (GetWindowLongPtrW(window, GWLP_USERDATA) as *const State).as_ref() }
}

fn digits_of(window: HWND) -> String {
    unsafe {
        let length = GetWindowTextLengthW(window).max(0) as usize;
        let mut buffer = vec![0u16; length + 1];
        let copied = GetWindowTextW(window, &mut buffer).max(0) as usize;
        String::from_utf16_lossy(&buffer[..copied])
    }
}

/// Puts `digits` in the boxes and tells the parent, as an EDIT does after a change.
fn set_digits(window: HWND, state: &State, digits: &str) {
    if digits == digits_of(window) {
        return;
    }
    unsafe {
        let _ = SetWindowTextW(window, &HSTRING::from(digits));
        if let Ok(parent) = GetParent(window) {
            SendMessageW(parent, WM_COMMAND, Some(WPARAM((EN_CHANGE << 16) | state.id as usize)), Some(LPARAM(window.0 as isize)));
        }
    }
}

fn paste(window: HWND, state: &State) {
    let Some(content) = dm_win::clipboard::read(window) else { return };
    let Some(text) = content
        .representations
        .iter()
        .find(|representation| representation.uti == dm_core::clipboard::TEXT)
        .and_then(|representation| String::from_utf8(representation.data.clone()).ok())
    else {
        return;
    };
    // Six digits pasted fill every box; fewer are added after what is there.
    let pasted = six_digits(&text);
    let digits = if pasted.len() == SIX_DIGITS { pasted } else { six_digits(&(digits_of(window) + &pasted)) };
    set_digits(window, state, &digits);
}

fn paint(window: HWND, state: &State) {
    let mut paint = PAINTSTRUCT::default();
    let dc = unsafe { BeginPaint(window, &mut paint) };
    let mut client = RECT::default();
    unsafe {
        let _ = GetClientRect(window, &mut client);
    }
    let s = |value: f32| (value * state.scale).round() as i32;
    let (background, fill, border, text) = if state.dark {
        (rgb(28, 28, 31), rgb(46, 46, 51), rgb(76, 76, 84), rgb(255, 255, 255))
    } else {
        (rgb(255, 255, 255), rgb(240, 241, 245), rgb(196, 198, 206), rgb(0, 0, 0))
    };
    let brand = rgb(86, 116, 185);
    let digits: Vec<char> = digits_of(window).chars().collect();
    let current = digits.len().min(SIX_DIGITS - 1);
    unsafe {
        let brush = CreateSolidBrush(background);
        FillRect(dc, &client, brush);
        let _ = DeleteObject(brush.into());
        SetBkMode(dc, TRANSPARENT);
        let old_font = SelectObject(dc, state.font.into());
        SetTextColor(dc, text);
        for index in 0..SIX_DIGITS {
            let left = s(index as f32 * (BOX_WIDTH + BOX_GAP));
            let frame = RECT { left, top: 0, right: left + s(BOX_WIDTH), bottom: client.bottom };
            let is_current = state.has_focus.get() && index == current;
            let pen = CreatePen(PS_SOLID, if is_current { s(2.0).max(2) } else { 1 }, if is_current { brand } else { border });
            let box_brush = CreateSolidBrush(fill);
            let (old_pen, old_brush) = (SelectObject(dc, pen.into()), SelectObject(dc, box_brush.into()));
            let radius = s(12.0);
            let _ = RoundRect(dc, frame.left, frame.top, frame.right, frame.bottom, radius, radius);
            SelectObject(dc, old_pen);
            SelectObject(dc, old_brush);
            let _ = DeleteObject(pen.into());
            let _ = DeleteObject(box_brush.into());
            if let Some(digit) = digits.get(index) {
                let mut units: Vec<u16> = digit.to_string().encode_utf16().collect();
                let mut area = frame;
                DrawTextW(dc, &mut units, &mut area, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
            }
        }
        SelectObject(dc, old_font);
        let _ = EndPaint(window, &paint);
    }
}

unsafe extern "system" fn procedure(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if message == WM_NCDESTROY {
        let pointer = unsafe { SetWindowLongPtrW(window, GWLP_USERDATA, 0) } as *mut State;
        if !pointer.is_null() {
            drop(unsafe { Box::from_raw(pointer) });
        }
        return unsafe { DefWindowProcW(window, message, wparam, lparam) };
    }
    let Some(state) = state(window) else { return unsafe { DefWindowProcW(window, message, wparam, lparam) } };
    let redraw = || unsafe {
        let _ = InvalidateRect(Some(window), None, false);
    };
    match message {
        // The dialog manager passes the characters on (Tab and Enter still move and submit).
        WM_GETDLGCODE => LRESULT(DLGC_WANTCHARS as isize),
        WM_CHAR => {
            let digits = digits_of(window);
            match wparam.0 as u32 {
                // Backspace takes the last digit away.
                0x08 => {
                    let mut digits = digits;
                    digits.pop();
                    set_digits(window, state, &digits);
                }
                // Ctrl+V.
                0x16 => paste(window, state),
                unit => {
                    if let Some(character) = char::from_u32(unit)
                        && digits.len() < SIX_DIGITS
                    {
                        set_digits(window, state, &six_digits(&format!("{digits}{character}")));
                    }
                }
            }
            LRESULT(0)
        }
        WM_PASTE => {
            paste(window, state);
            LRESULT(0)
        }
        WM_SETTEXT => {
            let result = unsafe { DefWindowProcW(window, message, wparam, lparam) };
            redraw();
            result
        }
        WM_SETFOCUS | WM_KILLFOCUS => {
            state.has_focus.set(message == WM_SETFOCUS);
            redraw();
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let _ = unsafe { SetFocus(Some(window)) };
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            paint(window, state);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

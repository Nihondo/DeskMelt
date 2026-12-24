//! "Unlock…": the password of the remote machine's user, typed into its lock screen by the server (`unlockScreen`).
//! A small window like `add_server`'s, with a password EDIT. The password goes to the connection and is not kept
//! (the field is cleared before the window closes).

use std::cell::RefCell;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, COLOR_WINDOW, CreateFontW, CreateSolidBrush, DEFAULT_CHARSET, DEFAULT_PITCH, DeleteObject, EndPaint, FF_DONTCARE, FW_NORMAL,
    FW_SEMIBOLD, FillRect, GetSysColor, GetSysColorBrush, HBRUSH, HDC, HFONT, OUT_DEFAULT_PRECIS, PAINTSTRUCT, SetBkColor, SetTextColor,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::SetWindowTheme;
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::{
    BS_DEFPUSHBUTTON, BS_PUSHBUTTON, CreateWindowExW, DefWindowProcW, DestroyWindow, EN_CHANGE, ES_AUTOHSCROLL, ES_PASSWORD, GetClientRect, GetDlgItem, GetWindowTextLengthW, IDC_ARROW, IsDialogMessageW,
    LoadCursorW, MSG, RegisterClassW, SW_SHOW, SWP_NOMOVE, SWP_NOZORDER, SendMessageW, SetForegroundWindow, SetWindowPos, SetWindowTextW, ShowWindow, WINDOW_STYLE, WM_CLOSE, WM_COMMAND,
    WM_CTLCOLOREDIT, WM_CTLCOLORSTATIC, WM_DESTROY, WM_ERASEBKGND, WNDCLASSW, WS_BORDER, WS_CAPTION, WS_EX_CONTROLPARENT, WS_POPUP, WS_SYSMENU, WS_TABSTOP,
};
use windows::core::{HSTRING, PCWSTR, w};

use dm_client_core::main_view;

use crate::add_server::{DARK_BACKGROUND, DARK_FIELD, DARK_TEXT, IconSymbol, WM_RECREATE, center_over_main, child, current_scale, paint_symbol_icon, recreate_position, request_recreate, suggested_position};

const EM_SETCUEBANNER: u32 = 0x1501;

const SS_PATHELLIPSIS: u32 = 0x8000;
const ID_PASSWORD: i32 = 201;
const ID_OK: i32 = 1;
const ID_CANCEL: i32 = 2;

/// The server icon of the header: where it is and how big, in DIPs (the window paints it itself).
const ICON: (i32, i32, i32) = (16, 16, 44);

struct Form {
    hwnd: HWND,
    server: u32,
    /// The server's name, to make the window again when the DPI or the theme changes.
    name: String,
    password: HWND,
    font: HFONT,
    heading_font: HFONT,
    scale: f32,
    dark: bool,
    background: HBRUSH,
    field: HBRUSH,
}

thread_local! {
    static FORM: RefCell<Option<Form>> = const { RefCell::new(None) };
}

/// For the message loop: lets the form handle Tab, Enter and Escape. Returns whether the message was taken.
pub fn handle_message(message: &MSG) -> bool {
    let window = FORM.with(|slot| slot.borrow().as_ref().map(|form| form.hwnd));
    window.is_some_and(|window| unsafe { IsDialogMessageW(window, message) }.as_bool())
}

/// Asks for the password of the server `server` (named `name` in the window).
pub fn show(server: u32, name: &str) {
    if let Some(window) = FORM.with(|slot| slot.borrow().as_ref().map(|form| form.hwnd)) {
        // One at a time: the open one is brought forward, and closed first when it is for another server.
        let same = FORM.with(|slot| slot.borrow().as_ref().is_some_and(|form| form.server == server));
        if same {
            unsafe {
                let _ = SetForegroundWindow(window);
            }
            return;
        }
        close();
    }
    if let Err(error) = create(server, name, None) {
        dm_win::log!("cannot make the unlock window: {error}");
    }
}

fn create(server: u32, name: &str, at: Option<(i32, i32)>) -> windows::core::Result<()> {
    let instance = unsafe { GetModuleHandleW(None)? };
    let class = WNDCLASSW {
        lpfnWndProc: Some(window_proc),
        hInstance: instance.into(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW)? },
        hbrBackground: unsafe { GetSysColorBrush(COLOR_WINDOW) },
        lpszClassName: w!("DeskMeltUnlock"),
        ..Default::default()
    };
    unsafe { RegisterClassW(&class) };
    let language = crate::add_server::language();
    let title = HSTRING::from(main_view::unlock_title(language, name));
    let style = WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_BORDER;
    let hwnd = unsafe { CreateWindowExW(WS_EX_CONTROLPARENT, w!("DeskMeltUnlock"), PCWSTR(title.as_ptr()), style, at.map_or(200, |at| at.0), at.map_or(200, |at| at.1), 400, 220, None, None, Some(instance.into()), None)? };
    crate::app_icon::set_window_icons(hwnd);
    let scale = unsafe { GetDpiForWindow(hwnd) } as f32 / 96.0;
    let make_font = |weight: i32| unsafe {
        CreateFontW(
            -(15.0 * scale).round() as i32,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
            w!("Segoe UI"),
        )
    };
    let font = make_font(FW_NORMAL.0 as i32);
    let heading_font = make_font(FW_SEMIBOLD.0 as i32);
    let dark = crate::store::is_dark_theme();
    let label = WINDOW_STYLE(0);
    // What the Mac client's `UnlockView` shows: a padlock and who is unlocked, then what happens to the password.
    let text_left = ICON.0 + ICON.2 + 12;
    child(hwnd, w!("STATIC"), &main_view::unlock_title(language, name), WINDOW_STYLE(SS_PATHELLIPSIS), 0, (text_left, ICON.1 + 10, 372 - text_left - 16, 24), scale, heading_font, false);
    child(hwnd, w!("STATIC"), main_view::pick(language, main_view::UNLOCK_NOTE), label, 0, (16, 76, 340, 44), scale, font, false);
    let password = child(hwnd, w!("EDIT"), "", WS_TABSTOP | WINDOW_STYLE((ES_AUTOHSCROLL | ES_PASSWORD) as u32), ID_PASSWORD, (16, 128, 340, 26), scale, font, true);
    let cue = HSTRING::from(main_view::pick(language, main_view::PASSWORD));
    unsafe { SendMessageW(password, EM_SETCUEBANNER, Some(WPARAM(1)), Some(LPARAM(cue.as_ptr() as isize))) };
    child(hwnd, w!("BUTTON"), main_view::pick(language, main_view::CANCEL), WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32), ID_CANCEL, (172, 174, 92, 32), scale, font, false);
    let ok = child(hwnd, w!("BUTTON"), main_view::pick(language, main_view::UNLOCK), WS_TABSTOP | WINDOW_STYLE(BS_DEFPUSHBUTTON as u32), ID_OK, (272, 174, 92, 32), scale, font, false);
    unsafe {
        let _ = EnableWindow(ok, false);
    }
    let mut frame = RECT { left: 0, top: 0, right: (372.0 * scale) as i32, bottom: (222.0 * scale) as i32 };
    unsafe {
        let _ = AdjustWindowRectExForDpi(&mut frame, style, false, WS_EX_CONTROLPARENT, (96.0 * scale) as u32);
        let _ = SetWindowPos(hwnd, None, 0, 0, frame.right - frame.left, frame.bottom - frame.top, SWP_NOMOVE | SWP_NOZORDER);
    }
    if at.is_none() {
        center_over_main(hwnd);
    }
    let (background, field) = if dark {
        unsafe { (CreateSolidBrush(DARK_BACKGROUND), CreateSolidBrush(DARK_FIELD)) }
    } else {
        unsafe { (GetSysColorBrush(COLOR_WINDOW), GetSysColorBrush(COLOR_WINDOW)) }
    };
    if dark {
        unsafe {
            dm_win::theme::set_dark_title_bar(hwnd, true);
            let _ = SetWindowTheme(password, w!("DarkMode_CFD"), PCWSTR::null());
            for id in [ID_OK, ID_CANCEL] {
                if let Ok(button) = GetDlgItem(Some(hwnd), id) {
                    let _ = SetWindowTheme(button, w!("DarkMode_Explorer"), PCWSTR::null());
                }
            }
        }
    }
    FORM.with(|slot| *slot.borrow_mut() = Some(Form { hwnd, server, name: name.to_string(), password, font, heading_font, scale, dark, background, field }));
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(password));
    }
    Ok(())
}

fn close() {
    if let Some(window) = FORM.with(|slot| slot.borrow().as_ref().map(|form| form.hwnd)) {
        unsafe {
            let _ = DestroyWindow(window);
        }
    }
}

fn submit() {
    let Some((server, password_window)) = FORM.with(|slot| slot.borrow().as_ref().map(|form| (form.server, form.password))) else { return };
    // `add_server::text_of` trims; a password may start or end with a space, so the raw text is read here.
    let password = raw_text_of(password_window);
    unsafe {
        let _ = SetWindowTextW(password_window, w!(""));
    }
    close();
    if !password.is_empty() {
        crate::app::unlock(server, password);
    }
}

fn raw_text_of(window: HWND) -> String {
    use windows::Win32::UI::WindowsAndMessaging::GetWindowTextW;
    unsafe {
        let length = GetWindowTextLengthW(window).max(0) as usize;
        let mut buffer = vec![0u16; length + 1];
        let copied = GetWindowTextW(window, &mut buffer).max(0) as usize;
        String::from_utf16_lossy(&buffer[..copied])
    }
}

fn update_ok_enabled(window: HWND) {
    unsafe {
        if let (Ok(password), Ok(ok)) = (GetDlgItem(Some(window), ID_PASSWORD), GetDlgItem(Some(window), ID_OK)) {
            let _ = EnableWindow(ok, GetWindowTextLengthW(password) > 0);
        }
    }
}

/// The DPI or the theme changed: the window is made again at the new scale, with the password typed so far.
fn recreate(at: Option<(i32, i32)>) {
    use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;
    let Some((hwnd, server, name, password)) = FORM.with(|slot| slot.borrow().as_ref().map(|form| (form.hwnd, form.server, form.name.clone(), form.password))) else { return };
    let typed = raw_text_of(password);
    let mut rect = RECT::default();
    let position = at.or_else(|| unsafe { GetWindowRect(hwnd, &mut rect) }.ok().map(|()| (rect.left, rect.top)));
    close();
    if let Err(error) = create(server, &name, position) {
        dm_win::log!("cannot make the unlock window again: {error}");
        return;
    }
    if let Some(field) = FORM.with(|slot| slot.borrow().as_ref().map(|form| form.password)) {
        let text = HSTRING::from(typed);
        unsafe {
            let _ = SetWindowTextW(field, PCWSTR(text.as_ptr()));
        }
    }
}

fn environment_changed() -> bool {
    FORM.with(|slot| slot.borrow().as_ref().is_some_and(|form| {
        (current_scale(form.hwnd) - form.scale).abs() > 0.01 || crate::store::is_dark_theme() != form.dark
    }))
}

unsafe extern "system" fn window_proc(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    use windows::Win32::UI::WindowsAndMessaging::{WM_DPICHANGED, WM_PAINT, WM_SETTINGCHANGE, WM_THEMECHANGED};
    match message {
        WM_DPICHANGED => {
            request_recreate(window, suggested_position(lparam));
            LRESULT(0)
        }
        WM_SETTINGCHANGE | WM_THEMECHANGED => {
            if environment_changed() {
                request_recreate(window, None);
            }
            unsafe { DefWindowProcW(window, message, wparam, lparam) }
        }
        WM_RECREATE => {
            recreate(recreate_position(wparam, lparam));
            LRESULT(0)
        }
        WM_PAINT => {
            let scale = FORM.with(|slot| slot.borrow().as_ref().map(|form| form.scale));
            let mut ps = PAINTSTRUCT::default();
            let hdc = unsafe { BeginPaint(window, &mut ps) };
            if let Some(scale) = scale {
                let s = |value: i32| (value as f32 * scale).round() as i32;
                paint_symbol_icon(hdc, (s(ICON.0), s(ICON.1), s(ICON.2)), scale, IconSymbol::Lock);
            }
            let _ = unsafe { EndPaint(window, &ps) };
            LRESULT(0)
        }
        WM_COMMAND => {
            let control = (wparam.0 & 0xFFFF) as i32;
            let notification = ((wparam.0 >> 16) & 0xFFFF) as u32;
            match control {
                ID_PASSWORD if notification == EN_CHANGE => update_ok_enabled(window),
                ID_OK => submit(),
                ID_CANCEL => close(),
                _ => {}
            }
            LRESULT(0)
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT => {
            let dc = HDC(wparam.0 as *mut _);
            let colours = FORM.with(|slot| slot.borrow().as_ref().map(|form| (form.dark, form.background, form.field)));
            match colours {
                Some((true, background, field)) => unsafe {
                    let is_field = message == WM_CTLCOLOREDIT;
                    SetTextColor(dc, DARK_TEXT);
                    SetBkColor(dc, if is_field { DARK_FIELD } else { DARK_BACKGROUND });
                    LRESULT(if is_field { field.0 } else { background.0 } as isize)
                },
                _ => unsafe {
                    SetBkColor(dc, COLORREF(GetSysColor(COLOR_WINDOW)));
                    LRESULT(GetSysColorBrush(COLOR_WINDOW).0 as isize)
                },
            }
        }
        WM_ERASEBKGND => {
            let background = FORM.with(|slot| slot.borrow().as_ref().map(|form| form.background));
            match background {
                Some(brush) => {
                    let mut area = RECT::default();
                    unsafe {
                        let _ = GetClientRect(window, &mut area);
                        FillRect(HDC(wparam.0 as *mut _), &area, brush);
                    }
                    LRESULT(1)
                }
                None => unsafe { DefWindowProcW(window, message, wparam, lparam) },
            }
        }
        WM_CLOSE => {
            close();
            LRESULT(0)
        }
        WM_DESTROY => {
            FORM.with(|slot| {
                if let Some(form) = slot.borrow_mut().take() {
                    unsafe {
                        let _ = DeleteObject(form.font.into());
                        let _ = DeleteObject(form.heading_font.into());
                        if form.dark {
                            let _ = DeleteObject(form.background.into());
                            let _ = DeleteObject(form.field.into());
                        }
                    }
                }
            });
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

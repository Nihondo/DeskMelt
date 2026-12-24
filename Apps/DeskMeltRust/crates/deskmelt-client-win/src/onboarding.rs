//! The welcome tutorial, the shortcut sheet and the first window's hint (G-76 / W-101), the Windows client's counterparts of
//! the Mac's `WelcomeView`, `ShortcutSheetView` and `HintCallout`. They are windows of their own, drawn like the Mac's: the
//! brand gradient icon, a centred title and text, page dots, buttons in the brand colour (owner-drawn, as the settings
//! window's segments) and the check box. Each runs modally over its owner, as a task dialog did, so the caller goes on when it
//! is closed. The words and the rules are in `dm_client_core::onboarding` (P-onboarding).
//!
//! A change of the DPI or the theme while one is open is not followed (they are short-lived; the next one is made for the new
//! state).
use dm_client_core::onboarding::{self, Event, WelcomePage};
use dm_client_core::overlay::Language;
use std::cell::{Cell, RefCell};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, COLOR_WINDOW, CreateFontW, CreatePen, CreateSolidBrush, DEFAULT_CHARSET,
    DEFAULT_PITCH, DT_CALCRECT, DT_CENTER, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK, DeleteObject, DrawTextW, Ellipse,
    EndPaint, FF_DONTCARE, FF_MODERN, FIXED_PITCH, FW_NORMAL, FW_SEMIBOLD, FillRect, GetDC, GetMonitorInfoW, GetStockObject,
    GetSysColor, GetSysColorBrush, GetTextExtentPoint32W, HBRUSH, HDC, HFONT, InvalidateRect, LineTo, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY,
    MONITORINFO, MonitorFromWindow, MoveToEx, NULL_BRUSH, NULL_PEN, OUT_DEFAULT_PRECIS, PAINTSTRUCT, PS_SOLID, ReleaseDC, RoundRect,
    SelectObject, SetBkColor, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, GetFocus, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::{
    CS_DROPSHADOW, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect, GetMessageW, GetWindowRect,
    GetDlgCtrlID, IDC_ARROW, IsChild, IsDialogMessageW, IsIconic, IsWindow, IsWindowVisible, KillTimer, LoadCursorW, MSG, PostQuitMessage, RegisterClassW, SW_HIDE,
    SW_SHOW, SWP_NOZORDER, SetForegroundWindow, SetTimer, SetWindowPos, SetWindowTextW, ShowWindow, TranslateMessage,
    WA_INACTIVE, WINDOW_STYLE, WM_ACTIVATE, WM_CLOSE, WM_COMMAND, WM_CTLCOLORSTATIC, WM_DESTROY, WM_ERASEBKGND, WM_PAINT, WNDCLASSW, WS_CAPTION,
    WS_EX_CONTROLPARENT, WS_EX_TOOLWINDOW, WS_POPUP, WS_SYSMENU, WS_TABSTOP,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::add_server::{DARK_BACKGROUND, DARK_FIELD, DARK_SECONDARY, DARK_TEXT, IconSymbol, LIGHT_SECONDARY, child, paint_symbol_icon};

const BACK: i32 = 101;
const NEXT: i32 = 102;
const ADD_SERVER: i32 = 103;
/// "Close" on the first page (where "Back" is on the others).
const CLOSE: i32 = 104;
const SHORTCUTS: i32 = 105;
/// "Done" of the shortcut sheet, "OK" of a hint.
const DONE: i32 = 106;
/// "Close" beside "Add Server…" on the last page.
const FINISH: i32 = 107;
const DONT_SHOW_AGAIN: i32 = 108;
/// What Enter and Escape send (`IsDialogMessageW`).
const ID_OK: i32 = 1;
const ID_CANCEL: i32 = 2;

const SS_CENTER: u32 = 0x0001;
const SS_NOPREFIX: u32 = 0x0080;
const SS_OWNERDRAW: u32 = 0x000D;
const BS_OWNERDRAW: u32 = 0x000B;
const BN_CLICKED: usize = 0;
/// An owner-drawn button reports a quick second click as a double click: it counts as a click too.
const BN_DOUBLECLICKED: usize = 5;
const WM_DRAWITEM: u32 = 0x002B;
const ODS_FOCUS: u32 = 0x0010;
const ODS_NOFOCUSRECT: u32 = 0x0200;
/// `DWMWCP_ROUND`: the hint's popup gets Windows 11's round corners.
const ROUND_CORNERS: i32 = 2;

/// The tutorial's width in DIPs (the Mac's window is 520 × 460) and its margins.
const WELCOME_WIDTH: i32 = 520;
const SHEET_WIDTH: i32 = 520;
const HINT_WIDTH: i32 = 380;
const MARGIN: i32 = 28;

const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF(r as u32 | (g as u32) << 8 | (b as u32) << 16)
}

/// `DeskMeltTheme.brand` (`#5674B9`, `#6A8ECF` in the dark), the outline of a check box, the shortcut list's card and its lines.
fn brand(dark: bool) -> COLORREF {
    if dark { rgb(106, 142, 207) } else { rgb(86, 116, 185) }
}

fn outline(dark: bool) -> COLORREF {
    if dark { rgb(120, 120, 128) } else { rgb(150, 153, 160) }
}

fn card_colour(dark: bool) -> COLORREF {
    if dark { DARK_FIELD } else { rgb(244, 245, 248) }
}

fn separator(dark: bool) -> COLORREF {
    if dark { rgb(64, 64, 70) } else { rgb(224, 226, 232) }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Welcome,
    Shortcuts,
    Hint,
}

/// The open window: its controls, what is painted (in pixels) and the tutorial's page.
struct Sheet {
    hwnd: HWND,
    owner: Option<HWND>,
    kind: Kind,
    scale: f32,
    dark: bool,
    fonts: Vec<HFONT>,
    font: HFONT,
    heading_font: HFONT,
    background: HBRUSH,
    card: HBRUSH,
    /// Grey texts, texts in the brand colour, texts on the shortcut list's card.
    secondary: Vec<HWND>,
    accent: Vec<HWND>,
    on_card: Vec<HWND>,
    /// The owner-drawn buttons: the control and whether it is the main one (filled with the brand colour).
    buttons: Vec<(HWND, bool)>,
    /// The shortcut list's keys: owner-drawn statics whose text ("Ctrl+Alt+Shift+D") is painted as key caps and read by
    /// screen readers as it is.
    key_caps: Vec<HWND>,
    cap_font: HFONT,
    icon: (i32, i32, i32, IconSymbol),
    card_rect: Option<RECT>,
    separators: Vec<(i32, i32, i32)>,
    dots_y: i32,
    pages: Vec<WelcomePage>,
    page: usize,
    title: HWND,
    body: HWND,
    check: HWND,
    check_label: String,
    dont_show_again: bool,
    /// The control that had the keyboard focus when the window was last deactivated: it gets it back on activation.
    last_focus: Option<HWND>,
}

thread_local! {
    static SHEET: RefCell<Option<Sheet>> = const { RefCell::new(None) };
    /// What closed the last window (a button's ID) and whether "Don't show this again" was checked.
    static RESULT: Cell<(i32, bool)> = const { Cell::new((0, false)) };
    /// What the launch timer does once the message loop runs: whether "Identify Keyboard" follows the tutorial.
    static ASKS_KEYBOARD_AFTER: Cell<bool> = const { Cell::new(false) };
    static PENDING_HINT_VIEWER: Cell<Option<isize>> = const { Cell::new(None) };
    /// The server screen's hint (G-80): a timer is armed, and the hint was found seen (no timer is armed again until the
    /// hints are reset).
    static SERVER_HINT_PENDING: Cell<bool> = const { Cell::new(false) };
    static SERVER_HINT_SEEN: Cell<bool> = const { Cell::new(false) };
}

fn text(language: Language, sentence: dm_client_core::localized::Text) -> String {
    sentence.get(language).to_string()
}

/// A window of this module is open: another one waits (a hint while the tutorial is open is not shown).
fn is_showing() -> bool {
    SHEET.with(|slot| slot.try_borrow().map_or(true, |sheet| sheet.is_some()))
}

fn make_font(scale: f32, size: f32, weight: i32, is_fixed: bool) -> HFONT {
    unsafe {
        CreateFontW(
            -(size * scale).round() as i32,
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
            if is_fixed { (FIXED_PITCH.0 | FF_MODERN.0) as u32 } else { (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32 },
            if is_fixed { w!("Consolas") } else { w!("Segoe UI") },
        )
    }
}

/// The size of `text` in `font`, in pixels; wrapped at `wrap` pixels when it is given.
fn measure(window: HWND, font: HFONT, text: &str, wrap: Option<i32>) -> (i32, i32) {
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    unsafe {
        let dc = GetDC(Some(window));
        let previous = SelectObject(dc, font.into());
        let size = match wrap {
            Some(width) => {
                let mut area = RECT { left: 0, top: 0, right: width, bottom: 0 };
                DrawTextW(dc, &mut wide, &mut area, DT_CALCRECT | DT_WORDBREAK | DT_CENTER | DT_NOPREFIX);
                (area.right, area.bottom)
            }
            None => {
                let mut size = SIZE::default();
                let _ = GetTextExtentPoint32W(dc, &wide, &mut size);
                (size.cx, size.cy)
            }
        };
        SelectObject(dc, previous);
        ReleaseDC(Some(window), dc);
        size
    }
}

/// A button's width in DIPs: its text with room on both sides, at least `minimum`.
fn button_width(window: HWND, font: HFONT, scale: f32, caption: &str, minimum: i32) -> i32 {
    let (width, _) = measure(window, font, caption, None);
    ((width as f32 / scale).ceil() as i32 + 36).max(minimum)
}

fn set_text(window: HWND, value: &str) {
    let value = HSTRING::from(value);
    unsafe {
        let _ = SetWindowTextW(window, PCWSTR(value.as_ptr()));
    }
}

fn register_classes() -> windows::core::Result<()> {
    let instance = unsafe { GetModuleHandleW(None)? };
    let cursor = unsafe { LoadCursorW(None, IDC_ARROW)? };
    for (name, style) in [(w!("DeskMeltOnboarding"), Default::default()), (w!("DeskMeltHint"), CS_DROPSHADOW)] {
        let class = WNDCLASSW {
            style,
            lpfnWndProc: Some(window_proc),
            hInstance: instance.into(),
            hCursor: cursor,
            hbrBackground: unsafe { GetSysColorBrush(COLOR_WINDOW) },
            lpszClassName: name,
            ..Default::default()
        };
        unsafe { RegisterClassW(&class) };
    }
    Ok(())
}

/// Makes the (hidden) window of `kind` over `owner`, where it gets the owner's DPI; it is laid out and placed afterwards.
fn make_window(kind: Kind, owner: Option<HWND>, title: &str) -> windows::core::Result<HWND> {
    register_classes()?;
    let mut at = (200, 200);
    if let Some(owner) = owner {
        let mut rect = RECT::default();
        if unsafe { GetWindowRect(owner, &mut rect) }.is_ok() {
            at = (rect.left + 40, rect.top + 40);
        }
    }
    let (class, style, extended) = match kind {
        Kind::Hint => (w!("DeskMeltHint"), WS_POPUP, WS_EX_CONTROLPARENT | WS_EX_TOOLWINDOW),
        _ => (w!("DeskMeltOnboarding"), WS_POPUP | WS_CAPTION | WS_SYSMENU, WS_EX_CONTROLPARENT),
    };
    let title = HSTRING::from(title);
    let instance = unsafe { GetModuleHandleW(None)? };
    let hwnd = unsafe { CreateWindowExW(extended, class, PCWSTR(title.as_ptr()), style, at.0, at.1, 400, 300, owner, None, Some(instance.into()), None)? };
    if kind != Kind::Hint {
        crate::app_icon::set_window_icons(hwnd);
    }
    Ok(hwnd)
}

/// Sizes the window to a client area of `size` DIPs and puts it over its owner (the hint near the top of it).
fn size_and_place(hwnd: HWND, owner: Option<HWND>, kind: Kind, scale: f32, size: (i32, i32)) {
    let s = |value: i32| (value as f32 * scale).round() as i32;
    let (style, extended) = match kind {
        Kind::Hint => (WS_POPUP, WS_EX_CONTROLPARENT | WS_EX_TOOLWINDOW),
        _ => (WS_POPUP | WS_CAPTION | WS_SYSMENU, WS_EX_CONTROLPARENT),
    };
    let mut frame = RECT { left: 0, top: 0, right: s(size.0), bottom: s(size.1) };
    unsafe {
        let _ = AdjustWindowRectExForDpi(&mut frame, style, false, extended, (96.0 * scale) as u32);
    }
    let (width, height) = (frame.right - frame.left, frame.bottom - frame.top);
    let mut area = RECT::default();
    let visible_owner = owner.filter(|owner| unsafe { IsWindowVisible(*owner) }.as_bool());
    let has_area = match visible_owner {
        Some(owner) => unsafe { GetWindowRect(owner, &mut area) }.is_ok(),
        None => unsafe {
            let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTOPRIMARY);
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let found = GetMonitorInfoW(monitor, &mut info).as_bool();
            area = info.rcWork;
            found
        },
    };
    let (x, y) = if has_area {
        let x = area.left + ((area.right - area.left) - width) / 2;
        let y = if kind == Kind::Hint { area.top + s(64) } else { area.top + ((area.bottom - area.top) - height) / 2 };
        // Inside the work area of the monitor the owner is on (a monitor left of or above the primary one has negative
        // coordinates), not at the primary monitor's corner.
        let work = unsafe {
            let monitor = MonitorFromWindow(visible_owner.unwrap_or(hwnd), MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            GetMonitorInfoW(monitor, &mut info).as_bool().then_some(info.rcWork)
        };
        match work {
            Some(work) => (x.min(work.right - width).max(work.left), y.min(work.bottom - height).max(work.top)),
            None => (x, y),
        }
    } else {
        (200, 200)
    };
    unsafe {
        let _ = SetWindowPos(hwnd, None, x, y, width, height, SWP_NOZORDER);
    }
}

/// The parts every window of this module has: the scale, the theme, the fonts and the brushes.
fn new_sheet(hwnd: HWND, owner: Option<HWND>, kind: Kind) -> Sheet {
    let scale = unsafe { GetDpiForWindow(hwnd) } as f32 / 96.0;
    let dark = crate::store::is_dark_theme();
    let font = make_font(scale, 15.0, FW_NORMAL.0 as i32, false);
    let heading_font = make_font(scale, 15.0, FW_SEMIBOLD.0 as i32, false);
    let (background, card) = unsafe {
        (if dark { CreateSolidBrush(DARK_BACKGROUND) } else { CreateSolidBrush(COLORREF(GetSysColor(COLOR_WINDOW))) }, CreateSolidBrush(card_colour(dark)))
    };
    if dark && kind != Kind::Hint {
        dm_win::theme::set_dark_title_bar(hwnd, true);
    }
    Sheet {
        hwnd,
        owner,
        kind,
        scale,
        dark,
        fonts: vec![font, heading_font],
        font,
        heading_font,
        background,
        card,
        secondary: Vec::new(),
        accent: Vec::new(),
        on_card: Vec::new(),
        buttons: Vec::new(),
        key_caps: Vec::new(),
        cap_font: font,
        icon: (0, 0, 0, IconSymbol::Stack),
        card_rect: None,
        separators: Vec::new(),
        dots_y: 0,
        pages: Vec::new(),
        page: 0,
        title: HWND::default(),
        body: HWND::default(),
        check: HWND::default(),
        check_label: String::new(),
        dont_show_again: false,
        last_focus: None,
    }
}

fn button(sheet: &mut Sheet, caption: &str, id: i32, rect: (i32, i32, i32, i32), is_main: bool) -> HWND {
    let control = child(sheet.hwnd, w!("BUTTON"), caption, WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW), id, rect, sheet.scale, sheet.font, false);
    sheet.buttons.push((control, is_main));
    control
}

/// The symbol of each page of the tutorial, as the Mac's SF Symbols; the first page shows the app icon, as on the Mac.
fn page_symbol(index: usize) -> IconSymbol {
    [IconSymbol::AppIcon, IconSymbol::Rack, IconSymbol::Keyboard, IconSymbol::WindowPlus].get(index).copied().unwrap_or(IconSymbol::AppIcon)
}

/// The tutorial: the icon, the title and the text of a page (the text's height is that of the longest page, so that nothing moves
/// between the pages), the page dots, the buttons and "Don't show this again".
fn make_welcome(owner: Option<HWND>, shows_again: bool) -> windows::core::Result<HWND> {
    let language = crate::store::language();
    let hwnd = make_window(Kind::Welcome, owner, "DeskMelt")?;
    let mut sheet = new_sheet(hwnd, owner, Kind::Welcome);
    let scale = sheet.scale;
    let s = |value: i32| (value as f32 * scale).round() as i32;
    let title_font = make_font(scale, 22.0, FW_SEMIBOLD.0 as i32, false);
    sheet.fonts.push(title_font);
    sheet.pages = onboarding::welcome_pages(language);
    let body_width = WELCOME_WIDTH - 2 * 40;
    let body_height = sheet
        .pages
        .iter()
        .map(|page| (measure(hwnd, sheet.font, &page.text, Some(s(body_width))).1 as f32 / scale).ceil() as i32 + 2)
        .max()
        .unwrap_or(60);
    sheet.icon = (s((WELCOME_WIDTH - 120) / 2), s(36), s(120), page_symbol(0));
    sheet.title = child(hwnd, w!("STATIC"), "", WINDOW_STYLE(SS_CENTER | SS_NOPREFIX), 0, (MARGIN, 178, WELCOME_WIDTH - 2 * MARGIN, 32), scale, title_font, false);
    sheet.body = child(hwnd, w!("STATIC"), "", WINDOW_STYLE(SS_CENTER | SS_NOPREFIX), 0, (40, 220, body_width, body_height), scale, sheet.font, false);
    sheet.secondary.push(sheet.body);
    let dots_y = 220 + body_height + 20;
    sheet.dots_y = s(dots_y);
    let buttons_y = dots_y + 7 + 26;
    let (back, close, next, add_server, finish) = (
        text(language, dm_client_core::localized::Text("Back")),
        text(language, dm_client_core::localized::Text("Close")),
        text(language, dm_client_core::localized::Text("Next")),
        text(language, dm_client_core::localized::Text("Add Server…")),
        text(language, dm_client_core::localized::Text("Close")),
    );
    let width = |caption: &str| button_width(hwnd, sheet.font, scale, caption, 100);
    let (back_width, close_width, next_width, add_width, finish_width) = (width(&back), width(&close), width(&next), width(&add_server), width(&finish));
    // In the order of Tab: the left button, then the right ones, then the check box.
    button(&mut sheet, &back, BACK, (MARGIN, buttons_y, back_width, 34), false);
    button(&mut sheet, &close, CLOSE, (MARGIN, buttons_y, close_width, 34), false);
    let add_left = WELCOME_WIDTH - MARGIN - add_width;
    button(&mut sheet, &finish, FINISH, (add_left - 10 - finish_width, buttons_y, finish_width, 34), false);
    button(&mut sheet, &next, NEXT, (WELCOME_WIDTH - MARGIN - next_width, buttons_y, next_width, 34), true);
    button(&mut sheet, &add_server, ADD_SERVER, (add_left, buttons_y, add_width, 34), true);
    sheet.check_label = text(language, dm_client_core::localized::Text("Don't show this again"));
    sheet.dont_show_again = !shows_again;
    let check_width = (measure(hwnd, sheet.font, &sheet.check_label, None).0 as f32 / scale).ceil() as i32 + 30;
    let check_y = buttons_y + 34 + 16;
    let check_label = sheet.check_label.clone();
    sheet.check = button(&mut sheet, &check_label, DONT_SHOW_AGAIN, ((WELCOME_WIDTH - check_width) / 2, check_y, check_width, 24), false);
    size_and_place(hwnd, owner, Kind::Welcome, scale, (WELCOME_WIDTH, check_y + 24 + 22));
    SHEET.with(|slot| *slot.borrow_mut() = Some(sheet));
    show_page();
    name_check();
    Ok(hwnd)
}

/// Shows the tutorial's current page: its title and text, the buttons it has, its symbol and dot.
fn show_page() {
    let Some((hwnd, index, count, page, title, body, buttons, icon, dots_y)) = SHEET.with(|slot| {
        let mut slot = slot.borrow_mut();
        let sheet = slot.as_mut()?;
        sheet.icon.3 = page_symbol(sheet.page);
        let page = sheet.pages.get(sheet.page)?.clone();
        let buttons: Vec<HWND> = sheet.buttons.iter().map(|(control, _)| *control).collect();
        Some((sheet.hwnd, sheet.page, sheet.pages.len(), page, sheet.title, sheet.body, buttons, sheet.icon, sheet.dots_y))
    }) else { return };
    let is_last = index + 1 == count;
    set_text(title, &page.title);
    set_text(body, &page.text);
    for control in buttons {
        let is_shown = match unsafe { GetDlgCtrlID(control) } {
            BACK => index > 0,
            CLOSE => index == 0,
            NEXT => !is_last,
            ADD_SERVER | FINISH => is_last,
            _ => true,
        };
        unsafe {
            let _ = ShowWindow(control, if is_shown { SW_SHOW } else { SW_HIDE });
        }
    }
    focus_main();
    let (x, y, size, _) = icon;
    unsafe {
        let _ = InvalidateRect(Some(hwnd), Some(&RECT { left: x, top: y, right: x + size + 1, bottom: y + size + 1 }), true);
        let mut area = RECT::default();
        let _ = GetClientRect(hwnd, &mut area);
        let _ = InvalidateRect(Some(hwnd), Some(&RECT { left: 0, top: dots_y - 4, right: area.right, bottom: dots_y + 16 }), true);
    }
}

/// Puts the keyboard focus on the main button that is shown (Enter presses it as well).
fn focus_main() {
    let buttons = SHEET.with(|slot| slot.borrow().as_ref().map(|sheet| sheet.buttons.clone())).unwrap_or_default();
    if let Some((control, _)) = buttons.into_iter().find(|(control, is_main)| *is_main && unsafe { IsWindowVisible(*control) }.as_bool()) {
        unsafe {
            let _ = SetFocus(Some(control));
        }
    }
}

/// The check box is an owner-drawn button (a themed check box's text stays black on a dark background): its name says whether
/// it is checked, for a screen reader.
fn name_check() {
    let Some((check, label, checked, language)) =
        SHEET.with(|slot| slot.borrow().as_ref().map(|sheet| (sheet.check, sheet.check_label.clone(), sheet.dont_show_again, crate::store::language())))
    else { return };
    let name = if checked { format!("{label}, {}", text(language, dm_client_core::localized::Text("checked"))) } else { label };
    set_text(check, &name);
    unsafe {
        let _ = InvalidateRect(Some(check), None, true);
    }
}

/// The shortcut sheet: a header with the keyboard icon, then the shortcuts as rows of a card (what it does, the keys), and
/// "Done".
fn make_shortcuts(owner: Option<HWND>) -> windows::core::Result<HWND> {
    let language = crate::store::language();
    let title = text(language, dm_client_core::localized::Text("Shortcuts"));
    let hwnd = make_window(Kind::Shortcuts, owner, &title)?;
    let mut sheet = new_sheet(hwnd, owner, Kind::Shortcuts);
    let scale = sheet.scale;
    let s = |value: i32| (value as f32 * scale).round() as i32;
    let title_font = make_font(scale, 19.0, FW_SEMIBOLD.0 as i32, false);
    let cap_font = make_font(scale, 12.0, FW_SEMIBOLD.0 as i32, false);
    sheet.fonts.extend([title_font, cap_font]);
    sheet.cap_font = cap_font;
    sheet.icon = (s(24), s(20), s(44), IconSymbol::Keyboard);
    child(hwnd, w!("STATIC"), &title, WINDOW_STYLE(SS_NOPREFIX), 0, (82, 30, SHEET_WIDTH - 82 - 24, 28), scale, title_font, false);
    const ROW: i32 = onboarding::SHORTCUT_SHEET_ROW;
    let (card_left, card_top, card_right) = (24, 84, SHEET_WIDTH - 24);
    let rows = onboarding::shortcut_rows(language);
    for (index, (keys, action)) in rows.iter().enumerate() {
        let top = card_top + index as i32 * ROW;
        let action = child(hwnd, w!("STATIC"), action, WINDOW_STYLE(SS_NOPREFIX), 0, (card_left + 14, top + 8, 250, 20), scale, sheet.font, false);
        // The keys as key caps, like the settings' shortcut rows (`setting_picture::paint_caps_right`).
        let keys = child(hwnd, w!("STATIC"), keys, WINDOW_STYLE(SS_OWNERDRAW), 0, (card_left + 14 + 254, top + 6, card_right - card_left - 28 - 254, 22), scale, cap_font, false);
        sheet.on_card.push(action);
        sheet.key_caps.push(keys);
        if index + 1 < rows.len() {
            sheet.separators.push((s(card_left + 14), s(card_right - 14), s(top + ROW)));
        }
    }
    let card_bottom = card_top + rows.len() as i32 * ROW;
    sheet.card_rect = Some(RECT { left: s(card_left), top: s(card_top), right: s(card_right), bottom: s(card_bottom) });
    let done = text(language, dm_client_core::localized::Text("Done"));
    let done_width = button_width(hwnd, sheet.font, scale, &done, 100);
    let done_y = card_bottom + 20;
    button(&mut sheet, &done, DONE, (SHEET_WIDTH - 24 - done_width, done_y, done_width, 34), true);
    // The height follows the rows; `onboarding::SHORTCUT_SHEET_MAX_HEIGHT` is the most it may be (G-80), and the fixed list
    // stays under it (`dm_client_core::onboarding` tests that), so the sheet never needs to scroll.
    let height = done_y + 34 + 20;
    debug_assert!(height <= onboarding::SHORTCUT_SHEET_MAX_HEIGHT, "the shortcut sheet is {height} DIP high");
    size_and_place(hwnd, owner, Kind::Shortcuts, scale, (SHEET_WIDTH, height.min(onboarding::SHORTCUT_SHEET_MAX_HEIGHT)));
    SHEET.with(|slot| *slot.borrow_mut() = Some(sheet));
    Ok(hwnd)
}

/// A hint: a small popup near the top of the window it is about, with the light bulb and its heading in the brand colour, its
/// text, "Shortcuts" (when `shows_shortcuts`) and "OK".
fn make_hint(owner: HWND, title: &str, message: &str, shows_shortcuts: bool) -> windows::core::Result<HWND> {
    let language = crate::store::language();
    let hwnd = make_window(Kind::Hint, Some(owner), title)?;
    let mut sheet = new_sheet(hwnd, Some(owner), Kind::Hint);
    let scale = sheet.scale;
    let s = |value: i32| (value as f32 * scale).round() as i32;
    sheet.icon = (s(16), s(16), s(28), IconSymbol::Lightbulb);
    let heading = child(hwnd, w!("STATIC"), title, WINDOW_STYLE(SS_NOPREFIX), 0, (54, 20, HINT_WIDTH - 54 - 16, 22), scale, sheet.heading_font, false);
    sheet.accent.push(heading);
    let text_width = HINT_WIDTH - 32;
    let (_, height) = measure(hwnd, sheet.font, message, Some(s(text_width)));
    let height = (height as f32 / scale).ceil() as i32 + 2;
    child(hwnd, w!("STATIC"), message, WINDOW_STYLE(SS_NOPREFIX), 0, (16, 56, text_width, height), scale, sheet.font, false);
    let buttons_y = 56 + height + 14;
    let (shortcuts, ok) = (text(language, dm_client_core::localized::Text("Shortcuts")), "OK".to_string());
    let ok_width = button_width(hwnd, sheet.font, scale, &ok, 80);
    let shortcuts_width = button_width(hwnd, sheet.font, scale, &shortcuts, 80);
    let ok_left = HINT_WIDTH - 16 - ok_width;
    if shows_shortcuts {
        button(&mut sheet, &shortcuts, SHORTCUTS, (ok_left - 8 - shortcuts_width, buttons_y, shortcuts_width, 30), false);
    }
    button(&mut sheet, &ok, DONE, (ok_left, buttons_y, ok_width, 30), true);
    unsafe {
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, (&ROUND_CORNERS as *const i32).cast(), size_of::<i32>() as u32);
    }
    size_and_place(hwnd, Some(owner), Kind::Hint, scale, (HINT_WIDTH, buttons_y + 30 + 16));
    SHEET.with(|slot| *slot.borrow_mut() = Some(sheet));
    Ok(hwnd)
}

/// Shows `hwnd` and runs its messages until it is closed, with its owner disabled meanwhile (as a task dialog did); Tab,
/// Enter and Escape work through `IsDialogMessageW`. Returns the button that closed it and the check box.
fn run_modal(hwnd: HWND, owner: Option<HWND>) -> (i32, bool) {
    RESULT.with(|cell| cell.set((ID_CANCEL, false)));
    unsafe {
        if let Some(owner) = owner {
            let _ = EnableWindow(owner, false);
        }
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        focus_main();
        let mut message = MSG::default();
        while IsWindow(Some(hwnd)).as_bool() {
            let got = GetMessageW(&mut message, None, 0, 0).0;
            if got == 0 {
                // The app is ending: the main loop must see the quit too.
                PostQuitMessage(message.wParam.0 as i32);
                break;
            }
            if got == -1 {
                break;
            }
            if !IsDialogMessageW(hwnd, &message).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        if let Some(owner) = owner {
            // Enabled again in `finish` before the window goes, so that the owner is activated, not another app.
            let _ = EnableWindow(owner, true);
        }
        // Left by a quit, not by `finish`: the window still goes, with its fonts and brushes (`WM_DESTROY`).
        if IsWindow(Some(hwnd)).as_bool() {
            let _ = DestroyWindow(hwnd);
        }
    }
    RESULT.with(Cell::get)
}

/// Closes the open window with the button `id`.
fn finish(id: i32) {
    let Some((hwnd, owner, checked)) = SHEET.with(|slot| slot.borrow().as_ref().map(|sheet| (sheet.hwnd, sheet.owner, sheet.dont_show_again))) else { return };
    RESULT.with(|cell| cell.set((id, checked)));
    unsafe {
        if let Some(owner) = owner {
            let _ = EnableWindow(owner, true);
        }
        let _ = DestroyWindow(hwnd);
        if let Some(owner) = owner {
            let _ = SetForegroundWindow(owner);
        }
    }
}

/// A button was pressed (or Enter / Escape).
fn command(id: i32) {
    let Some((kind, page, count)) = SHEET.with(|slot| slot.borrow().as_ref().map(|sheet| (sheet.kind, sheet.page, sheet.pages.len()))) else { return };
    match id {
        // Enter: owner-drawn buttons are never the dialog's default push button, so the dialog manager sends IDOK
        // whichever has the focus. A focused button (Back, Close, Shortcuts…) is the one Enter presses.
        ID_OK => command(focused_button().unwrap_or(match kind {
            Kind::Welcome if page + 1 < count => NEXT,
            Kind::Welcome => ADD_SERVER,
            _ => DONE,
        })),
        ID_CANCEL => finish(if kind == Kind::Welcome { CLOSE } else { DONE }),
        BACK | NEXT => {
            SHEET.with(|slot| {
                if let Some(sheet) = slot.borrow_mut().as_mut() {
                    sheet.page = if id == BACK { sheet.page.saturating_sub(1) } else { (sheet.page + 1).min(sheet.pages.len().saturating_sub(1)) };
                }
            });
            show_page();
        }
        DONT_SHOW_AGAIN => {
            SHEET.with(|slot| {
                if let Some(sheet) = slot.borrow_mut().as_mut() {
                    sheet.dont_show_again = !sheet.dont_show_again;
                }
            });
            name_check();
        }
        _ => finish(id),
    }
}

/// The id of the push button that has the focus (not the "Don't show again" box), if one has.
fn focused_button() -> Option<i32> {
    let focus = unsafe { GetFocus() };
    let is_button = SHEET.with(|slot| slot.borrow().as_ref().is_some_and(|sheet| sheet.buttons.iter().any(|(button, _)| *button == focus)));
    let id = unsafe { GetDlgCtrlID(focus) };
    (is_button && !matches!(id, 0 | ID_OK | ID_CANCEL | DONT_SHOW_AGAIN)).then_some(id)
}

/// `DRAWITEMSTRUCT`: what an owner-drawn control asks its parent to paint.
#[repr(C)]
struct DrawItem {
    control_type: u32,
    control_id: u32,
    item_id: u32,
    item_action: u32,
    item_state: u32,
    item: HWND,
    dc: HDC,
    rect: RECT,
    data: usize,
}

/// Paints a button (`setting_picture::paint_segment`: the main one filled with the brand colour, the others outlined) or the
/// check box (a rounded box, filled with a white tick when checked, and its text).
fn draw_item(lparam: LPARAM) {
    let Some(item) = (unsafe { (lparam.0 as *const DrawItem).as_ref() }) else { return };
    if draw_key_caps(item) {
        return;
    }
    let Some((dark, scale, font, background, is_main, label, checked)) = SHEET.with(|slot| {
        let slot = slot.borrow();
        let sheet = slot.as_ref()?;
        let is_main = sheet.buttons.iter().find(|(control, _)| *control == item.item).map(|(_, is_main)| *is_main)?;
        Some((sheet.dark, sheet.scale, sheet.font, sheet.background, is_main, sheet.check_label.clone(), sheet.dont_show_again))
    }) else { return };
    let has_focus = item.item_state & ODS_FOCUS != 0 && item.item_state & ODS_NOFOCUSRECT == 0;
    let rect = item.rect;
    unsafe {
        FillRect(item.dc, &rect, background);
    }
    if item.control_id as i32 != DONT_SHOW_AGAIN {
        let caption = crate::add_server::text_of(item.item);
        crate::setting_picture::paint_segment(item.dc, font, (rect.left, rect.top, rect.right, rect.bottom), &caption, is_main, has_focus, dark);
        return;
    }
    let s = |value: f32| (value * scale).round() as i32;
    let side = s(16.0);
    let top = rect.top + (rect.bottom - rect.top - side) / 2;
    let box_rect = (rect.left + s(2.0), top, rect.left + s(2.0) + side, top + side);
    unsafe {
        let frame = if checked || has_focus { brand(dark) } else { outline(dark) };
        let pen = CreatePen(PS_SOLID, if has_focus { s(2.0) } else { s(1.0).max(1) }, frame);
        let fill = CreateSolidBrush(if checked { brand(dark) } else if dark { DARK_FIELD } else { COLORREF(GetSysColor(COLOR_WINDOW)) });
        let (previous_pen, previous_brush) = (SelectObject(item.dc, pen.into()), SelectObject(item.dc, fill.into()));
        let _ = RoundRect(item.dc, box_rect.0, box_rect.1, box_rect.2, box_rect.3, s(5.0), s(5.0));
        SelectObject(item.dc, previous_pen);
        SelectObject(item.dc, previous_brush);
        let _ = DeleteObject(pen.into());
        let _ = DeleteObject(fill.into());
        if checked {
            let tick = CreatePen(PS_SOLID, s(2.0).max(2), COLORREF(0x00FF_FFFF));
            let previous = SelectObject(item.dc, tick.into());
            let (x, y) = (box_rect.0, box_rect.1);
            let _ = MoveToEx(item.dc, x + s(3.5), y + s(8.5), None);
            let _ = LineTo(item.dc, x + s(6.5), y + s(11.5));
            let _ = LineTo(item.dc, x + s(12.5), y + s(4.5));
            SelectObject(item.dc, previous);
            let _ = DeleteObject(tick.into());
        }
        let mut wide: Vec<u16> = label.encode_utf16().collect();
        let previous = SelectObject(item.dc, font.into());
        SetBkMode(item.dc, TRANSPARENT);
        SetTextColor(item.dc, if dark { DARK_TEXT } else { COLORREF(0x0020_2020) });
        let mut area = RECT { left: box_rect.2 + s(8.0), top: rect.top, right: rect.right, bottom: rect.bottom };
        DrawTextW(item.dc, &mut wide, &mut area, DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX);
        SelectObject(item.dc, previous);
    }
}

/// Paints a row's keys of the shortcut list as key caps on the card, ending at the control's right edge; false when `item`
/// is not one of them.
fn draw_key_caps(item: &DrawItem) -> bool {
    let Some((dark, font, card)) = SHEET.with(|slot| {
        let slot = slot.borrow();
        let sheet = slot.as_ref()?;
        sheet.key_caps.contains(&item.item).then_some((sheet.dark, sheet.cap_font, sheet.card))
    }) else { return false };
    let rect = item.rect;
    unsafe {
        FillRect(item.dc, &rect, card);
    }
    let text = crate::add_server::text_of(item.item);
    let caps: Vec<&str> = text.split('+').collect();
    crate::setting_picture::paint_caps_right(item.dc, font, (rect.right, rect.top), rect.bottom - rect.top, &caps, dark);
    true
}

/// Paints what is not a control: the icon, the page dots, the shortcut list's card and its lines, the hint's frame.
fn paint(hdc: HDC) {
    let Some((hwnd, kind, scale, dark, icon, card_rect, separators, dots_y, page, count)) = SHEET.with(|slot| {
        let slot = slot.borrow();
        let sheet = slot.as_ref()?;
        Some((sheet.hwnd, sheet.kind, sheet.scale, sheet.dark, sheet.icon, sheet.card_rect, sheet.separators.clone(), sheet.dots_y, sheet.page, sheet.pages.len()))
    }) else { return };
    let s = |value: f32| (value * scale).round() as i32;
    unsafe {
        if let Some(card) = card_rect {
            let brush = CreateSolidBrush(card_colour(dark));
            let pen = CreatePen(PS_SOLID, 1, separator(dark));
            let (previous_pen, previous_brush) = (SelectObject(hdc, pen.into()), SelectObject(hdc, brush.into()));
            let _ = RoundRect(hdc, card.left, card.top, card.right, card.bottom, s(20.0), s(20.0));
            SelectObject(hdc, previous_pen);
            SelectObject(hdc, previous_brush);
            let _ = DeleteObject(pen.into());
            let _ = DeleteObject(brush.into());
            let line = CreateSolidBrush(separator(dark));
            for (left, right, y) in separators {
                FillRect(hdc, &RECT { left, top: y, right, bottom: y + 1 }, line);
            }
            let _ = DeleteObject(line.into());
        }
        if icon.2 > 0 {
            paint_symbol_icon(hdc, (icon.0, icon.1, icon.2), scale, icon.3);
        }
        if kind == Kind::Welcome && count > 0 {
            let (dot, gap) = (s(7.0), s(8.0));
            let mut area = RECT::default();
            let _ = GetClientRect(hwnd, &mut area);
            let total = count as i32 * dot + (count as i32 - 1) * gap;
            let left = (area.right - total) / 2;
            let previous_pen = SelectObject(hdc, GetStockObject(NULL_PEN));
            for index in 0..count {
                let colour = if index == page { brand(dark) } else if dark { rgb(80, 80, 86) } else { rgb(205, 207, 212) };
                let brush = CreateSolidBrush(colour);
                let previous = SelectObject(hdc, brush.into());
                let x = left + index as i32 * (dot + gap);
                let _ = Ellipse(hdc, x, dots_y, x + dot + 1, dots_y + dot + 1);
                SelectObject(hdc, previous);
                let _ = DeleteObject(brush.into());
            }
            SelectObject(hdc, previous_pen);
        }
        if kind == Kind::Hint {
            // A thin frame (Windows 10 draws none around a popup; Windows 11 rounds the corners and adds its own).
            let mut area = RECT::default();
            let _ = GetClientRect(hwnd, &mut area);
            let pen = CreatePen(PS_SOLID, 1, separator(dark));
            let (previous_pen, previous_brush) = (SelectObject(hdc, pen.into()), SelectObject(hdc, GetStockObject(NULL_BRUSH)));
            let _ = windows::Win32::Graphics::Gdi::Rectangle(hdc, area.left, area.top, area.right, area.bottom);
            SelectObject(hdc, previous_pen);
            SelectObject(hdc, previous_brush);
            let _ = DeleteObject(pen.into());
        }
    }
}

/// Activation, as a dialog box does it: the focus goes back to the control that had it, or to the main button (the default
/// handling would put it on the window itself, where Tab and Space do nothing visible).
fn activated(window: HWND, is_active: bool) {
    if !is_active {
        let focus = unsafe { GetFocus() };
        let is_ours = !focus.is_invalid() && unsafe { IsChild(window, focus) }.as_bool();
        SHEET.with(|slot| {
            if let Some(sheet) = slot.borrow_mut().as_mut() {
                sheet.last_focus = is_ours.then_some(focus);
            }
        });
        return;
    }
    let last = SHEET.with(|slot| slot.borrow().as_ref().and_then(|sheet| sheet.last_focus));
    match last.filter(|control| unsafe { IsWindowVisible(*control) }.as_bool()) {
        Some(control) => unsafe {
            let _ = SetFocus(Some(control));
        },
        None => focus_main(),
    }
}

unsafe extern "system" fn window_proc(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_ACTIVATE => {
            activated(window, (wparam.0 & 0xFFFF) as u32 != WA_INACTIVE);
            LRESULT(0)
        }
        WM_COMMAND => {
            let (id, code) = ((wparam.0 & 0xFFFF) as i32, wparam.0 >> 16);
            if code == BN_CLICKED || code == BN_DOUBLECLICKED {
                command(id);
            }
            LRESULT(0)
        }
        WM_DRAWITEM => {
            draw_item(lparam);
            LRESULT(1)
        }
        WM_CTLCOLORSTATIC => {
            let dc = HDC(wparam.0 as *mut _);
            let control = HWND(lparam.0 as *mut _);
            let colours = SHEET.with(|slot| {
                slot.borrow().as_ref().map(|sheet| {
                    (sheet.dark, sheet.background, sheet.card, sheet.secondary.contains(&control), sheet.accent.contains(&control), sheet.on_card.contains(&control))
                })
            });
            match colours {
                Some((dark, background, card, is_secondary, is_accent, is_on_card)) => unsafe {
                    let text = match (is_accent, is_secondary, dark) {
                        (true, _, _) => brand(dark),
                        (false, true, true) => DARK_SECONDARY,
                        (false, true, false) => LIGHT_SECONDARY,
                        (false, false, true) => DARK_TEXT,
                        (false, false, false) => COLORREF(0x0020_2020),
                    };
                    SetTextColor(dc, text);
                    SetBkColor(dc, if is_on_card { card_colour(dark) } else if dark { DARK_BACKGROUND } else { COLORREF(GetSysColor(COLOR_WINDOW)) });
                    LRESULT(if is_on_card { card.0 } else { background.0 } as isize)
                },
                None => unsafe { DefWindowProcW(window, message, wparam, lparam) },
            }
        }
        WM_ERASEBKGND => {
            let background = SHEET.with(|slot| slot.borrow().as_ref().map(|sheet| sheet.background));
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
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = unsafe { BeginPaint(window, &mut ps) };
            paint(hdc);
            let _ = unsafe { EndPaint(window, &ps) };
            LRESULT(0)
        }
        WM_CLOSE => {
            command(ID_CANCEL);
            LRESULT(0)
        }
        WM_DESTROY => {
            let sheet = SHEET.with(|slot| slot.borrow_mut().take());
            if let Some(sheet) = sheet {
                unsafe {
                    for font in sheet.fonts {
                        let _ = DeleteObject(font.into());
                    }
                    let _ = DeleteObject(sheet.background.into());
                    let _ = DeleteObject(sheet.card.into());
                }
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

/// The welcome tutorial: page by page, with "Don't show this again"; the last page offers "Add Server…".
pub fn show_welcome(owner: Option<HWND>) {
    if is_showing() {
        return;
    }
    let Some(settings) = crate::app::current_settings() else { return };
    let owner = owner.or_else(crate::main_window::hwnd);
    let window = match make_welcome(owner, settings.shows_welcome_on_launch) {
        Ok(window) => window,
        Err(error) => {
            dm_win::log!("onboarding: cannot make the tutorial: {error}");
            return;
        }
    };
    let (pressed, dont_show_again) = run_modal(window, owner);
    if settings.shows_welcome_on_launch == dont_show_again {
        crate::app::change_settings(|settings| settings.shows_welcome_on_launch = !dont_show_again);
    }
    if pressed == ADD_SERVER {
        crate::app::show_servers();
        crate::add_server::show();
    }
}

/// The shortcut sheet: the reserved shortcuts, made from the DeskMelt menu's own list.
pub fn show_shortcuts(owner: Option<HWND>) {
    if is_showing() {
        return;
    }
    let owner = owner.or_else(crate::main_window::hwnd);
    match make_shortcuts(owner) {
        Ok(window) => {
            run_modal(window, owner);
        }
        Err(error) => dm_win::log!("onboarding: cannot make the shortcut sheet: {error}"),
    }
}

/// The hint of the first remote window, over `viewer` once it is on the screen; shown once (`seen_hints`). A viewer is made
/// while the app's state may be borrowed, so the settings are read later, from a timer.
pub fn offer_window_hint(viewer: HWND) {
    if PENDING_HINT_VIEWER.with(|cell| cell.replace(Some(viewer.0 as isize))).is_none() {
        // After the window has been drawn and its message handling for the open has returned.
        unsafe { SetTimer(None, 0, 700, Some(show_pending_hint)) };
    }
}

unsafe extern "system" fn show_pending_hint(_window: HWND, _message: u32, id: usize, _time: u32) {
    unsafe {
        let _ = KillTimer(None, id);
    }
    let Some(viewer) = PENDING_HINT_VIEWER.with(Cell::take) else { return };
    let viewer = HWND(viewer as *mut _);
    let Some(settings) = crate::app::current_settings() else { return };
    if is_showing() || crate::app::is_automation() || !unsafe { IsWindowVisible(viewer) }.as_bool() {
        return;
    }
    let Some(hint) = onboarding::hint_for(Event::WindowOpened, &settings.seen_hints) else { return };
    crate::app::change_settings(|settings| settings.seen_hints = onboarding::marking(hint, &settings.seen_hints));
    let (title, message) = onboarding::hint_text(hint, crate::store::language());
    let window = match make_hint(viewer, &title, &message, true) {
        Ok(window) => window,
        Err(error) => {
            dm_win::log!("onboarding: cannot make the hint: {error}");
            return;
        }
    };
    let (pressed, _) = run_modal(window, Some(viewer));
    if pressed == SHORTCUTS {
        show_shortcuts(Some(viewer));
    }
}

/// The server screen's hint (G-80), once the main window shows a connected server that lists windows or apps; shown once
/// (`seen_hints`). `main_window::update` calls it while it holds the window's state, so the hint comes from a timer.
pub fn offer_server_hint() {
    if SERVER_HINT_SEEN.with(Cell::get) || SERVER_HINT_PENDING.with(|cell| cell.replace(true)) {
        return;
    }
    unsafe { SetTimer(None, 0, 700, Some(show_server_hint)) };
}

/// "Show Hints Again" emptied `seen_hints`: the server screen's hint may come again.
pub fn hints_were_reset() {
    SERVER_HINT_SEEN.with(|cell| cell.set(false));
}

unsafe extern "system" fn show_server_hint(_window: HWND, _message: u32, id: usize, _time: u32) {
    unsafe {
        let _ = KillTimer(None, id);
    }
    SERVER_HINT_PENDING.with(|cell| cell.set(false));
    let Some(main) = crate::main_window::hwnd() else { return };
    let Some(settings) = crate::app::current_settings() else { return };
    let Some(hint) = onboarding::hint_for(Event::ServerShown, &settings.seen_hints) else {
        SERVER_HINT_SEEN.with(|cell| cell.set(true));
        return;
    };
    if is_showing() {
        // The tutorial or another sheet is up: try again once it has gone, not only at the main window's next update.
        offer_server_hint();
        return;
    }
    if crate::app::is_automation() || !unsafe { IsWindowVisible(main) }.as_bool() || unsafe { IsIconic(main) }.as_bool()
        || !crate::main_window::lists_server_content()
    {
        return;
    }
    crate::app::change_settings(|settings| settings.seen_hints = onboarding::marking(hint, &settings.seen_hints));
    SERVER_HINT_SEEN.with(|cell| cell.set(true));
    let (title, message) = onboarding::hint_text(hint, crate::store::language());
    match make_hint(main, &title, &message, false) {
        Ok(window) => {
            run_modal(window, Some(main));
        }
        Err(error) => dm_win::log!("onboarding: cannot make the server hint: {error}"),
    }
}

/// At launch, once the message loop runs: the tutorial if it is to open, then "Identify Keyboard" if it is to be asked
/// (`onboarding::first_launch_sheet`: the tutorial comes first).
pub fn offer_at_launch(asks_keyboard: bool) {
    ASKS_KEYBOARD_AFTER.with(|cell| cell.set(asks_keyboard));
    unsafe { SetTimer(None, 0, 300, Some(launch_timer)) };
}

unsafe extern "system" fn launch_timer(_window: HWND, _message: u32, id: usize, _time: u32) {
    unsafe {
        let _ = KillTimer(None, id);
    }
    let shows_welcome = crate::app::current_settings().is_some_and(|settings| {
        let is_suppressed = std::env::args().any(|argument| argument == onboarding::SUPPRESS_ARGUMENT) || crate::app::is_automation();
        onboarding::shows_welcome(settings.shows_welcome_on_launch, is_suppressed)
    });
    let asks_keyboard = ASKS_KEYBOARD_AFTER.with(Cell::get) && crate::app::should_ask_which_keyboard();
    if onboarding::first_launch_sheet(shows_welcome, asks_keyboard) == Some(onboarding::LaunchSheet::Welcome) {
        show_welcome(None);
    }
    if asks_keyboard && crate::app::should_ask_which_keyboard() {
        crate::settings_window::ask_which_keyboard();
    }
}

//! The "Add Server" window (`AddServerView`): the server icon, its title and what to do, then host and port in standard
//! EDIT controls (the input method and screen readers work with them), the six boxes of the code "Pair with Code" shows on
//! the server (`code_boxes`, G-94) or, after a switch, the pairing code in an EDIT, and Cancel and Connect. Connect can be
//! used once there is a host, a port and a code (six digits or the pairing code, or the one saved for that host and port,
//! which the window then says). Pasting a `deskmelt://pair?…` link into the host field fills in all three, as the Mac client's
//! `AddServerView` does with a scanned code.

use std::cell::RefCell;

use dm_client_core::main_view;
use dm_client_core::overlay::Language;
use dm_client_core::peer_discovery::{Peer, ServerState, Snapshot};
use dm_client_core::settings_form::Text;
use dm_core::pairing_link::PairingLink;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, COLOR_WINDOW, CreateFontW, CreatePen, CreateRoundRectRgn, CreateSolidBrush,
    DEFAULT_CHARSET, DEFAULT_PITCH, DeleteObject, EndPaint, FF_DONTCARE, FF_MODERN, FIXED_PITCH, FW_NORMAL, FW_SEMIBOLD, FillRect,
    GRADIENT_FILL_RECT_V, GRADIENT_RECT, GetStockObject, GetSysColor, GetSysColorBrush, GradientFill, HBRUSH, HDC, HFONT,
    NULL_BRUSH, OUT_DEFAULT_PRECIS, PAINTSTRUCT, PS_SOLID, RoundRect, SelectClipRgn, SelectObject, SetBkColor, SetTextColor,
    TRIVERTEX,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::SetWindowTheme;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::{
    BS_DEFPUSHBUTTON, BS_PUSHBUTTON, DI_NORMAL, DrawIconEx, CB_ADDSTRING, CB_GETCURSEL, CB_RESETCONTENT, CB_SETCURSEL, CB_SHOWDROPDOWN, CBN_SELCHANGE,
    CBS_DROPDOWNLIST, CBS_HASSTRINGS, CreateWindowExW, DefWindowProcW, DestroyWindow, ES_AUTOHSCROLL, GetClientRect, GetDlgItem,
    GetWindowTextLengthW, GetWindowTextW, IDC_ARROW, IsDialogMessageW, LoadCursorW, MSG, RegisterClassW, SW_SHOW, SWP_NOMOVE,
    SWP_NOZORDER, SendMessageW, SetForegroundWindow, SetWindowPos, SetWindowTextW, ShowWindow, WM_CLOSE, WM_COMMAND, WM_CTLCOLOREDIT, WM_CTLCOLORLISTBOX,
    WM_CTLCOLORSTATIC, WM_DESTROY, WM_ERASEBKGND, WM_PAINT, WM_SETFONT, WNDCLASSW, WS_BORDER, WS_CAPTION, WS_CHILD, WS_EX_CLIENTEDGE,
    WS_EX_CONTROLPARENT, WS_POPUP, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL, WINDOW_STYLE, SW_HIDE, MoveWindow,
};
use windows::core::{HSTRING, PCWSTR, w};

const DEFAULT_PORT: u16 = 47800;
const ID_HOST: i32 = 101;
const ID_PORT: i32 = 102;
const ID_CODE: i32 = 103;
const ID_PEER: i32 = 104;
const ID_BOXES: i32 = 105;
const ID_CODE_KIND: i32 = 106;
const ID_OK: i32 = 1;
const ID_CANCEL: i32 = 2;
const EN_CHANGE: usize = 0x0300;
const EM_SETCUEBANNER: u32 = 0x1501;

/// The window's size in DIPs (the Mac client's sheet is 460 wide).
const CLIENT_SIZE: (i32, i32) = (460, 420);
/// How much taller the window is while the tailnet choices are shown.
const PEERS_HEIGHT: i32 = 68;
/// Where Cancel and Connect are while the tailnet choices are hidden.
const BUTTONS_TOP: i32 = 372;
const MARGIN: i32 = 24;
const FIELD_WIDTH: i32 = CLIENT_SIZE.0 - 2 * MARGIN;
/// The server icon of the header: where it is and how big (it is drawn by the window itself).
const ICON: (i32, i32, i32) = (MARGIN, 20, 44);

struct Form {
    hwnd: HWND,
    host: HWND,
    port: HWND,
    code: HWND,
    /// The six boxes; `code` is the pairing code's field, shown instead while `uses_pairing_code`.
    boxes: HWND,
    code_label: HWND,
    code_kind: HWND,
    saved_note: HWND,
    uses_pairing_code: bool,
    connect: HWND,
    cancel: HWND,
    peer_label: HWND,
    peer_choice: HWND,
    peer_choices: Vec<Peer>,
    updating_peers: bool,
    peers_shown: bool,
    font: HFONT,
    heading_font: HFONT,
    mono_font: HFONT,
    digits_font: HFONT,
    scale: f32,
    dark: bool,
    background: HBRUSH,
    field: HBRUSH,
    /// The grey texts (what to do, the hint about a pairing link).
    notes: Vec<HWND>,
}

const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF(r as u32 | (g as u32) << 8 | (b as u32) << 16)
}

/// The main window's dark palette (`main_window::palette`): the window, the fields, the text.
pub(crate) const DARK_BACKGROUND: COLORREF = rgb(28, 28, 31);
pub(crate) const DARK_FIELD: COLORREF = rgb(46, 46, 51);
pub(crate) const DARK_TEXT: COLORREF = rgb(255, 255, 255);
pub(crate) const DARK_SECONDARY: COLORREF = rgb(170, 170, 176);
pub(crate) const LIGHT_SECONDARY: COLORREF = rgb(96, 96, 100);

thread_local! {
    static FORM: RefCell<Option<Form>> = const { RefCell::new(None) };
    static LANGUAGE: RefCell<Language> = const { RefCell::new(Language::English) };
}

pub fn set_language(language: Language) {
    LANGUAGE.with(|slot| *slot.borrow_mut() = language);
}

pub(crate) fn language() -> Language {
    LANGUAGE.with(|slot| *slot.borrow())
}

fn say(text: Text) -> &'static str {
    main_view::pick(language(), text)
}

/// For the message loop: lets the form handle Tab, Enter and Escape. Returns whether the message was taken.
pub fn handle_message(message: &MSG) -> bool {
    let window = FORM.with(|slot| slot.borrow().as_ref().map(|form| form.hwnd));
    window.is_some_and(|window| unsafe { IsDialogMessageW(window, message) }.as_bool())
}

pub fn show() {
    if let Some(window) = FORM.with(|slot| slot.borrow().as_ref().map(|form| form.hwnd)) {
        unsafe {
            let _ = SetForegroundWindow(window);
        }
    } else if let Err(error) = create(true, None) {
        dm_win::log!("cannot make the add-server window: {error}");
    }
    update_peers(&crate::peer_discovery::snapshot());
    crate::peer_discovery::refresh_if_needed();
}

/// A discovered device pre-fills the host, leaving pairing and connection to the user.
pub fn show_for_host(host: &str) {
    show();
    let fields = FORM.with(|slot| slot.borrow().as_ref().map(|form| (form.host, if form.uses_pairing_code { form.code } else { form.boxes })));
    if let Some((field, code)) = fields {
        set_text(field, host);
        let _ = unsafe { SetFocus(Some(code)) };
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn child(parent: HWND, class: PCWSTR, text: &str, style: WINDOW_STYLE, id: i32, rect: (i32, i32, i32, i32), scale: f32, font: HFONT, extended: bool) -> HWND {
    let text = HSTRING::from(text);
    let s = |value: i32| (value as f32 * scale).round() as i32;
    let window = unsafe {
        CreateWindowExW(
            if extended { WS_EX_CLIENTEDGE } else { Default::default() },
            class,
            PCWSTR(text.as_ptr()),
            WS_CHILD | WS_VISIBLE | style,
            s(rect.0),
            s(rect.1),
            s(rect.2),
            s(rect.3),
            Some(parent),
            Some(windows::Win32::UI::WindowsAndMessaging::HMENU(id as usize as *mut _)),
            GetModuleHandleW(None).ok().map(Into::into),
            None,
        )
    }
    .unwrap_or_default();
    unsafe { SendMessageW(window, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1))) };
    window
}

fn make_font(scale: f32, weight: i32, face: PCWSTR, is_fixed: bool) -> HFONT {
    make_font_of_size(15.0, scale, weight, face, is_fixed)
}

fn make_font_of_size(size: f32, scale: f32, weight: i32, face: PCWSTR, is_fixed: bool) -> HFONT {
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
            face,
        )
    }
}

fn set_cue(edit: HWND, text: &str) {
    let text = HSTRING::from(text);
    unsafe { SendMessageW(edit, EM_SETCUEBANNER, Some(WPARAM(1)), Some(LPARAM(text.as_ptr() as isize))) };
}

fn create(is_visible: bool, at: Option<(i32, i32)>) -> windows::core::Result<()> {
    let instance = unsafe { GetModuleHandleW(None)? };
    let class = WNDCLASSW {
        lpfnWndProc: Some(window_proc),
        hInstance: instance.into(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW)? },
        hbrBackground: unsafe { GetSysColorBrush(COLOR_WINDOW) },
        lpszClassName: w!("DeskMeltAddServer"),
        ..Default::default()
    };
    unsafe { RegisterClassW(&class) };
    let title = HSTRING::from(say(main_view::ADD_SERVER));
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_CONTROLPARENT,
            w!("DeskMeltAddServer"),
            PCWSTR(title.as_ptr()),
            WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_BORDER,
            at.map_or(200, |at| at.0),
            at.map_or(200, |at| at.1),
            400,
            300,
            None,
            None,
            Some(instance.into()),
            None,
        )?
    };
    crate::app_icon::set_window_icons(hwnd);
    let scale = unsafe { GetDpiForWindow(hwnd) } as f32 / 96.0;
    let font = make_font(scale, FW_NORMAL.0 as i32, w!("Segoe UI"), false);
    let heading_font = make_font(scale, FW_SEMIBOLD.0 as i32, w!("Segoe UI"), false);
    let mono_font = make_font(scale, FW_NORMAL.0 as i32, w!("Consolas"), true);
    let digits_font = make_font_of_size(22.0, scale, FW_SEMIBOLD.0 as i32, w!("Segoe UI"), false);
    let dark = crate::store::is_dark_theme();
    let label = WINDOW_STYLE(0);
    let edit = WS_TABSTOP | WINDOW_STYLE(ES_AUTOHSCROLL as u32);
    let static_class = w!("STATIC");
    let text_left = ICON.0 + ICON.2 + 14;
    let mut notes = Vec::new();

    // The header: the icon is painted by the window; the title and what to do are beside it.
    child(hwnd, static_class, say(main_view::ADD_SERVER), label, 0, (text_left, 20, CLIENT_SIZE.0 - text_left - MARGIN, 22), scale, heading_font, false);
    notes.push(child(hwnd, static_class, say(main_view::ADD_SERVER_HINT), label, 0, (text_left, 44, CLIENT_SIZE.0 - text_left - MARGIN, 40), scale, font, false));

    child(hwnd, static_class, say(main_view::HOST), label, 0, (MARGIN, 100, FIELD_WIDTH, 20), scale, font, false);
    let host = child(hwnd, w!("EDIT"), "", edit, ID_HOST, (MARGIN, 122, FIELD_WIDTH, 26), scale, font, true);
    child(hwnd, static_class, say(main_view::PORT), label, 0, (MARGIN, 158, 120, 20), scale, font, false);
    let port = child(hwnd, w!("EDIT"), &DEFAULT_PORT.to_string(), edit, ID_PORT, (MARGIN, 180, 120, 26), scale, font, true);
    let code_label = child(hwnd, static_class, say(main_view::CODE), label, 0, (MARGIN, 216, 120, 20), scale, font, false);
    // SS_RIGHT: said beside the label while a saved code would be used.
    let saved_note = child(hwnd, static_class, say(main_view::SAVED_CODE_NOTE), WINDOW_STYLE(0x2), 0, (MARGIN + 120, 216, FIELD_WIDTH - 120, 20), scale, font, false);
    notes.push(saved_note);
    let boxes = crate::code_boxes::create(hwnd, ID_BOXES, (MARGIN, 238, crate::code_boxes::WIDTH, 44), scale, digits_font, dark);
    let code = child(hwnd, w!("EDIT"), "", edit, ID_CODE, (MARGIN, 238, FIELD_WIDTH, 26), scale, mono_font, true);
    let code_kind = child(hwnd, w!("BUTTON"), say(main_view::USE_PAIRING_CODE), WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32), ID_CODE_KIND, (MARGIN, 290, 300, 28), scale, font, false);
    notes.push(child(hwnd, static_class, say(main_view::PAIRING_LINK_HINT), label, 0, (MARGIN, 326, FIELD_WIDTH, 40), scale, font, false));
    let peer_label = child(hwnd, static_class, say(main_view::ON_TAILNET), label, 0, (MARGIN, 374, FIELD_WIDTH, 20), scale, font, false);
    let peer_choice = child(hwnd, w!("COMBOBOX"), "", WS_TABSTOP | WS_VSCROLL | WINDOW_STYLE((CBS_DROPDOWNLIST | CBS_HASSTRINGS) as u32),
        ID_PEER, (MARGIN, 396, FIELD_WIDTH, 220), scale, font, false);
    unsafe { let _ = ShowWindow(peer_label, SW_HIDE); let _ = ShowWindow(peer_choice, SW_HIDE); let _ = ShowWindow(code, SW_HIDE); let _ = ShowWindow(saved_note, SW_HIDE); }
    let cancel = child(hwnd, w!("BUTTON"), say(main_view::CANCEL), WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32), ID_CANCEL, (CLIENT_SIZE.0 - MARGIN - 92 - 8 - 92, BUTTONS_TOP, 92, 32), scale, font, false);
    let connect = child(hwnd, w!("BUTTON"), say(main_view::CONNECT), WS_TABSTOP | WINDOW_STYLE(BS_DEFPUSHBUTTON as u32), ID_OK, (CLIENT_SIZE.0 - MARGIN - 92, BUTTONS_TOP, 92, 32), scale, font, false);
    set_cue(host, say(main_view::HOST_PROMPT));
    set_cue(code, say(main_view::CODE_PROMPT));

    // The client area is `CLIENT_SIZE` DIPs; the frame is added to it.
    let mut frame = RECT { left: 0, top: 0, right: (CLIENT_SIZE.0 as f32 * scale) as i32, bottom: (CLIENT_SIZE.1 as f32 * scale) as i32 };
    unsafe {
        let _ = windows::Win32::UI::HiDpi::AdjustWindowRectExForDpi(&mut frame, WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_BORDER, false, WS_EX_CONTROLPARENT, (96.0 * scale) as u32);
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
        // The title bar, and the dark variants of the common controls (as the server's settings window does).
        unsafe {
            dm_win::theme::set_dark_title_bar(hwnd, true);
            for control in [host, port, code, peer_choice] {
                let _ = SetWindowTheme(control, w!("DarkMode_CFD"), PCWSTR::null());
            }
            crate::dark_combo::apply(peer_choice);
            for id in [ID_OK, ID_CANCEL, ID_CODE_KIND] {
                if let Ok(button) = GetDlgItem(Some(hwnd), id) {
                    let _ = SetWindowTheme(button, w!("DarkMode_Explorer"), PCWSTR::null());
                }
            }
        }
    }
    FORM.with(|slot| {
        *slot.borrow_mut() = Some(Form { hwnd, host, port, code, boxes, code_label, code_kind, saved_note, uses_pairing_code: false,
            connect, cancel, peer_label, peer_choice, peer_choices: Vec::new(), updating_peers: false, peers_shown: false,
            font, heading_font, mono_font, digits_font, scale, dark, background, field, notes })
    });
    update_state();
    if is_visible { unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(host));
    } }
    Ok(())
}

/// Rebuild only changed candidate lists, outside FORM/APP/provider borrows. Closing the native drop-down first also
/// prevents a tracked old index from selecting a different device when discovery results reorder.
pub fn update_peers(snapshot: &Snapshot) {
    let choices: Vec<_> = snapshot.peers.iter().filter(|peer| peer.state == ServerState::Available).cloned().collect();
    let data = FORM.with(|slot| {
        let mut slot = slot.borrow_mut();
        let form = slot.as_mut()?;
        if form.updating_peers || form.peer_choices == choices { return None; }
        form.updating_peers = true;
        form.peer_choices = choices.clone();
        let was_shown = form.peers_shown;
        form.peers_shown = !choices.is_empty();
        Some((form.hwnd, form.peer_choice, form.peer_label, form.cancel, form.connect, form.scale, form.host, was_shown))
    });
    let Some((window, combo, label, cancel, connect, scale, host, was_shown)) = data else { return };
    let typed_host = text_of(host);
    let selection = choices.iter().position(|peer| peer.matches_host(&typed_host)).map_or(0, |index| index + 1);
    unsafe {
        SendMessageW(combo, CB_SHOWDROPDOWN, Some(WPARAM(0)), None);
        SendMessageW(combo, CB_RESETCONTENT, None, None);
        let prompt = HSTRING::from(say(main_view::CHOOSE_PEER));
        SendMessageW(combo, CB_ADDSTRING, None, Some(LPARAM(prompt.as_ptr() as isize)));
        for peer in &choices {
            let title = HSTRING::from(format!("{} — {}", peer.name, peer.host));
            SendMessageW(combo, CB_ADDSTRING, None, Some(LPARAM(title.as_ptr() as isize)));
        }
        SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(selection)), None);
        let shown = !choices.is_empty();
        let _ = ShowWindow(label, if shown { SW_SHOW } else { SW_HIDE });
        let _ = ShowWindow(combo, if shown { SW_SHOW } else { SW_HIDE });
        if shown != was_shown {
            let y = if shown { BUTTONS_TOP + PEERS_HEIGHT } else { BUTTONS_TOP };
            let s = |value: i32| (value as f32 * scale).round() as i32;
            let _ = MoveWindow(cancel, s(CLIENT_SIZE.0 - MARGIN - 192), s(y), s(92), s(32), true);
            let _ = MoveWindow(connect, s(CLIENT_SIZE.0 - MARGIN - 92), s(y), s(92), s(32), true);
            let mut frame = RECT { left: 0, top: 0, right: s(CLIENT_SIZE.0), bottom: s(CLIENT_SIZE.1 + if shown { PEERS_HEIGHT } else { 0 }) };
            let _ = windows::Win32::UI::HiDpi::AdjustWindowRectExForDpi(&mut frame, WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_BORDER,
                false, WS_EX_CONTROLPARENT, (96.0 * scale) as u32);
            let _ = SetWindowPos(window, None, 0, 0, frame.right - frame.left, frame.bottom - frame.top, SWP_NOMOVE | SWP_NOZORDER);
        }
        let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(window), None, true);
    }
    FORM.with(|slot| { if let Some(form) = slot.borrow_mut().as_mut() { form.updating_peers = false; } });
}

pub(crate) fn can_update_peers() -> bool {
    FORM.with(|slot| slot.try_borrow().is_ok_and(|slot| slot.as_ref().is_none_or(|form| !form.updating_peers)))
}

fn peer_chosen() {
    let combo = FORM.with(|slot| slot.borrow().as_ref().filter(|form| !form.updating_peers).map(|form| form.peer_choice));
    let Some(combo) = combo else { return };
    let selected = unsafe { SendMessageW(combo, CB_GETCURSEL, None, None) }.0;
    let Some(index) = usize::try_from(selected).ok().and_then(|index| index.checked_sub(1)) else { return };
    let data = FORM.with(|slot| {
        let slot = slot.borrow();
        let form = slot.as_ref()?;
        Some((form.host, form.peer_choices.get(index)?.host.clone()))
    });
    if let Some((field, host)) = data
        && crate::peer_discovery::snapshot().peers.iter().any(|peer| peer.host == host && peer.state == ServerState::Available)
    {
        set_text(field, &host);
    }
}

pub(crate) fn center_over_main(hwnd: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowRect};
    unsafe {
        let Ok(main) = FindWindowW(w!("DeskMeltMain"), PCWSTR::null()) else { return };
        let (mut a, mut b) = (RECT::default(), RECT::default());
        if GetWindowRect(main, &mut a).is_err() || GetWindowRect(hwnd, &mut b).is_err() {
            return;
        }
        let x = a.left + ((a.right - a.left) - (b.right - b.left)) / 2;
        let y = a.top + ((a.bottom - a.top) - (b.bottom - b.top)) / 2;
        let _ = SetWindowPos(hwnd, None, x.max(0), y.max(0), 0, 0, SWP_NOZORDER | windows::Win32::UI::WindowsAndMessaging::SWP_NOSIZE);
    }
}

pub(crate) fn text_of(window: HWND) -> String {
    unsafe {
        let length = GetWindowTextLengthW(window).max(0) as usize;
        let mut buffer = vec![0u16; length + 1];
        let copied = GetWindowTextW(window, &mut buffer).max(0) as usize;
        String::from_utf16_lossy(&buffer[..copied]).trim().to_string()
    }
}

fn set_text(window: HWND, text: &str) {
    let text = HSTRING::from(text);
    unsafe {
        let _ = SetWindowTextW(window, PCWSTR(text.as_ptr()));
    }
}

fn close() {
    if let Some(window) = FORM.with(|slot| slot.borrow().as_ref().map(|form| form.hwnd)) {
        unsafe {
            let _ = DestroyWindow(window);
        }
    }
}

/// The fields as typed: the host, the port if it is one, and the code (the six digits, or the pairing code after the
/// switch).
fn entered() -> Option<(String, Option<u16>, String)> {
    let (host, port, code) = FORM.with(|slot| {
        slot.borrow().as_ref().map(|form| (form.host, form.port, if form.uses_pairing_code { form.code } else { form.boxes }))
    })?;
    let port = text_of(port).parse::<u16>().ok().filter(|port| *port != 0);
    Some((text_of(host), port, text_of(code)))
}

fn uses_pairing_code() -> bool {
    FORM.with(|slot| slot.borrow().as_ref().is_some_and(|form| form.uses_pairing_code))
}

/// Whether a server can be added with these fields: a host, a port, and six digits or a pairing code, or none while
/// one is saved for them.
fn can_connect(host: &str, port: Option<u16>, code: &str, has_saved_code: bool, uses_pairing_code: bool) -> bool {
    let has_code = if uses_pairing_code {
        !code.is_empty() || has_saved_code
    } else {
        code.len() == main_view::SIX_DIGITS || (code.is_empty() && has_saved_code)
    };
    !host.is_empty() && port.is_some() && has_code
}

/// Connect is usable only with what it needs, and the window says when the code is already saved.
fn update_state() {
    let Some((host, port, code)) = entered() else { return };
    let has_saved_code = port.is_some_and(|port| !host.is_empty() && crate::app::has_saved_code(&host, port));
    let Some((connect, code_field, saved_note, uses_pairing_code)) =
        FORM.with(|slot| slot.borrow().as_ref().map(|form| (form.connect, form.code, form.saved_note, form.uses_pairing_code)))
    else {
        return;
    };
    set_cue(code_field, say(if has_saved_code { main_view::CODE_SAVED } else { main_view::CODE_PROMPT }));
    unsafe {
        let _ = ShowWindow(saved_note, if has_saved_code && !uses_pairing_code { SW_SHOW } else { SW_HIDE });
        let _ = EnableWindow(connect, can_connect(&host, port, &code, has_saved_code, uses_pairing_code));
    }
}

/// Shows the pairing code's field instead of the six boxes, or the other way round, and puts the focus in it.
fn set_code_kind(uses_pairing_code: bool) {
    let Some((code, boxes, code_label, code_kind)) = FORM.with(|slot| {
        let mut slot = slot.borrow_mut();
        let form = slot.as_mut()?;
        form.uses_pairing_code = uses_pairing_code;
        Some((form.code, form.boxes, form.code_label, form.code_kind))
    }) else {
        return;
    };
    set_text(code_label, say(if uses_pairing_code { main_view::PAIRING_CODE } else { main_view::CODE }));
    set_text(code_kind, say(if uses_pairing_code { main_view::USE_SIX_DIGIT_CODE } else { main_view::USE_PAIRING_CODE }));
    unsafe {
        let _ = ShowWindow(code, if uses_pairing_code { SW_SHOW } else { SW_HIDE });
        let _ = ShowWindow(boxes, if uses_pairing_code { SW_HIDE } else { SW_SHOW });
        let _ = SetFocus(Some(if uses_pairing_code { code } else { boxes }));
    }
    update_state();
}

fn submit() {
    let Some((host, port, code)) = entered() else { return };
    // Enter reaches here even while Connect is disabled: the same check as the button's.
    let has_saved_code = port.is_some_and(|port| !host.is_empty() && crate::app::has_saved_code(&host, port));
    if !can_connect(&host, port, &code, has_saved_code, uses_pairing_code()) {
        return;
    }
    let Some(port) = port else { return };
    close();
    crate::app::add_server(&host, port, &code);
}

fn host_changed() {
    let Some(host_window) = FORM.with(|slot| slot.borrow().as_ref().map(|form| form.host)) else { return };
    let text = text_of(host_window);
    if let Some(link) = PairingLink::parse(&text)
        && let Some((port_window, code_window)) = FORM.with(|slot| slot.borrow().as_ref().map(|form| (form.port, form.code)))
    {
        set_text(host_window, &link.host);
        set_text(port_window, &link.port.to_string());
        set_text(code_window, &link.code);
        // A pairing link carries the pairing code.
        set_code_kind(true);
    }
    update_state();
    let text = text_of(host_window);
    let choice = FORM.with(|slot| slot.borrow().as_ref().filter(|form| !form.updating_peers).map(|form| {
        (form.peer_choice, form.peer_choices.iter().position(|peer| peer.matches_host(&text)).map_or(0, |index| index + 1))
    }));
    if let Some((combo, index)) = choice { unsafe { SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(index)), None) }; }
}

/// Posted to a window that must be made again because the DPI or the theme changed under it (a window is laid out in
/// pixels of one scale, with the brushes of one theme: it is simpler and surer to make it again than to move every
/// control). `wparam` is 1 when `lparam` carries the position (x in the low half, y in the high) to make it at.
pub(crate) const WM_RECREATE: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 40;

/// The scale of the monitor `window` is on now (1.0 at 96 DPI).
pub(crate) fn current_scale(window: HWND) -> f32 {
    unsafe { GetDpiForWindow(window) as f32 / 96.0 }
}

/// Ask `window` to be made again, at `at` if the system suggested a place (`WM_DPICHANGED`).
pub(crate) fn request_recreate(window: HWND, at: Option<(i32, i32)>) {
    use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
    let (wparam, lparam) = match at {
        Some((x, y)) => (1, ((i64::from(y) << 32) | i64::from(x as u32)) as isize),
        None => (0, 0),
    };
    unsafe {
        let _ = PostMessageW(Some(window), WM_RECREATE, WPARAM(wparam), LPARAM(lparam));
    }
}

/// The place `WM_RECREATE` carries, if it does.
pub(crate) fn recreate_position(wparam: WPARAM, lparam: LPARAM) -> Option<(i32, i32)> {
    (wparam.0 == 1).then_some((lparam.0 as u32 as i32, (lparam.0 >> 32) as i32))
}

/// The top left of the rectangle `WM_DPICHANGED` suggests.
pub(crate) fn suggested_position(lparam: LPARAM) -> Option<(i32, i32)> {
    unsafe { (lparam.0 as *const RECT).as_ref() }.map(|rect| (rect.left, rect.top))
}

/// What the white symbol on a server icon is.
#[allow(dead_code)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum IconSymbol {
    /// Two rectangles, one behind the other: a server whose system is not known yet.
    Stack,
    /// The Windows logo: four squares.
    Windows,
    /// A display on a stand (the Mac client draws the Apple logo, which GDI cannot draw as simply).
    Mac,
    /// A padlock (the unlock window).
    Lock,
    /// The application icon itself (`app_icon`), not a symbol on the gradient: the first page of the tutorial.
    AppIcon,
    /// Three servers in a rack: the tutorial's page about the server (`server.rack`).
    Rack,
    /// A window with a plus badge: the tutorial's page about opening windows (`macwindow.badge.plus`).
    WindowPlus,
    /// A keyboard: the tutorial's page about adding the server (the code is typed), and the shortcut list.
    Keyboard,
    /// A light bulb: a hint (`lightbulb`).
    Lightbulb,
}

#[allow(dead_code)]
impl IconSymbol {
    /// The symbol of a server's system.
    pub(crate) fn of_platform(platform: Option<dm_protocol::ServerPlatform>) -> Self {
        match platform {
            Some(dm_protocol::ServerPlatform::Windows) => Self::Windows,
            Some(dm_protocol::ServerPlatform::MacOs) => Self::Mac,
            None => Self::Stack,
        }
    }
}

/// The icon of the header, as `ServerIcon` draws it: the brand gradient in a rounded square, with two rectangles on it
/// (the symbol of a server whose system is not known yet).
fn paint_icon(hdc: HDC, scale: f32) {
    let s = |value: f32| (value * scale).round() as i32;
    paint_symbol_icon(hdc, (s(ICON.0 as f32), s(ICON.1 as f32), s(ICON.2 as f32)), scale, IconSymbol::Stack);
}

/// `ServerIcon` in pixels: the brand gradient in a rounded square at (x, y) of `size`, with `symbol` in white on it.
pub(crate) fn paint_symbol_icon(hdc: HDC, (x, y, size): (i32, i32, i32), scale: f32, symbol: IconSymbol) {
    let s = |value: f32| (value * scale).round() as i32;
    let side = |fraction: f32| (size as f32 * fraction).round() as i32;
    if symbol == IconSymbol::AppIcon {
        if let Some(icon) = crate::app_icon::icon_of_size(size) {
            unsafe {
                let _ = DrawIconEx(hdc, x, y, icon, size, size, 0, None, DI_NORMAL);
            }
        }
        return;
    }
    unsafe {
        let round = (size as f32 * 0.2237 * 2.0).round() as i32;
        let region = CreateRoundRectRgn(x, y, x + size + 1, y + size + 1, round, round);
        SelectClipRgn(hdc, Some(region));
        let vertices = [
            TRIVERTEX { x, y, Red: 0x7700, Green: 0x9900, Blue: 0xDD00, Alpha: 0 },
            TRIVERTEX { x: x + size, y: y + size, Red: 0x5600, Green: 0x7400, Blue: 0xB900, Alpha: 0 },
        ];
        let mesh = GRADIENT_RECT { UpperLeft: 0, LowerRight: 1 };
        let _ = GradientFill(hdc, &vertices, (&mesh as *const GRADIENT_RECT).cast(), 1, GRADIENT_FILL_RECT_V);
        SelectClipRgn(hdc, None);
        let _ = DeleteObject(region.into());
        let white = COLORREF(0x00FF_FFFF);
        let stroke = ((size as f32 * 0.05).round() as i32).max(s(1.5)).max(1);
        let pen = CreatePen(PS_SOLID, stroke, white);
        let fill = CreateSolidBrush(white);
        let (previous_pen, previous_brush) = (SelectObject(hdc, pen.into()), SelectObject(hdc, GetStockObject(NULL_BRUSH)));
        let corner = (size as f32 * 0.09).round() as i32;
        match symbol {
            IconSymbol::Stack => {
                let _ = RoundRect(hdc, x + side(0.24), y + side(0.24), x + side(0.24) + side(0.34), y + side(0.24) + side(0.24), corner, corner);
                let _ = RoundRect(hdc, x + side(0.40), y + side(0.44), x + side(0.40) + side(0.34), y + side(0.44) + side(0.24), corner, corner);
            }
            IconSymbol::Windows => {
                SelectObject(hdc, fill.into());
                let (gap, cell) = (side(0.06), side(0.22));
                let origin = (x + side(0.5) - cell - gap / 2, y + side(0.5) - cell - gap / 2);
                for (column, row) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let (left, top) = (origin.0 + column * (cell + gap), origin.1 + row * (cell + gap));
                    let _ = RoundRect(hdc, left, top, left + cell, top + cell, 2, 2);
                }
            }
            IconSymbol::Mac => {
                let _ = RoundRect(hdc, x + side(0.22), y + side(0.24), x + side(0.78), y + side(0.60), corner, corner);
                SelectObject(hdc, fill.into());
                let _ = RoundRect(hdc, x + side(0.46), y + side(0.60), x + side(0.54), y + side(0.70), 1, 1);
                let _ = RoundRect(hdc, x + side(0.34), y + side(0.69), x + side(0.66), y + side(0.73), 2, 2);
            }
            IconSymbol::Lock => {
                // The shackle (an outline whose lower half the body covers), then the body.
                let _ = RoundRect(hdc, x + side(0.34), y + side(0.2), x + side(0.66), y + side(0.58), side(0.3), side(0.3));
                SelectObject(hdc, fill.into());
                let _ = RoundRect(hdc, x + side(0.26), y + side(0.44), x + side(0.74), y + side(0.78), corner, corner);
            }
            // Drawn above, before the gradient.
            IconSymbol::AppIcon => {}
            IconSymbol::Rack => {
                for top in [0.22, 0.42, 0.62] {
                    SelectObject(hdc, GetStockObject(NULL_BRUSH));
                    let _ = RoundRect(hdc, x + side(0.22), y + side(top), x + side(0.78), y + side(top + 0.16), corner, corner);
                    SelectObject(hdc, fill.into());
                    let dot = side(0.05);
                    let (left, middle) = (x + side(0.64), y + side(top + 0.08));
                    let _ = windows::Win32::Graphics::Gdi::Ellipse(hdc, left, middle - dot / 2, left + dot, middle - dot / 2 + dot);
                }
            }
            IconSymbol::WindowPlus => {
                let _ = RoundRect(hdc, x + side(0.18), y + side(0.24), x + side(0.70), y + side(0.64), corner, corner);
                let _ = RoundRect(hdc, x + side(0.18), y + side(0.24), x + side(0.70), y + side(0.34), corner, corner);
                // The badge: a white disc with a plus in the brand colour.
                SelectObject(hdc, fill.into());
                let _ = windows::Win32::Graphics::Gdi::Ellipse(hdc, x + side(0.54), y + side(0.52), x + side(0.84), y + side(0.82));
                let (centre_x, centre_y, arm) = (x + side(0.69), y + side(0.67), side(0.08));
                paint_brand_bar(hdc, (centre_x - arm, centre_y - stroke / 2, centre_x + arm, centre_y - stroke / 2 + stroke));
                paint_brand_bar(hdc, (centre_x - stroke / 2, centre_y - arm, centre_x - stroke / 2 + stroke, centre_y + arm));
            }
            IconSymbol::Keyboard => {
                let _ = RoundRect(hdc, x + side(0.16), y + side(0.30), x + side(0.84), y + side(0.70), corner, corner);
                SelectObject(hdc, fill.into());
                let key = side(0.07);
                for (row, top) in [(0, 0.38), (1, 0.48)] {
                    for column in 0..5 {
                        let left = x + side(0.25 + 0.105 * column as f32 + if row == 1 { 0.03 } else { 0.0 });
                        if row == 1 && column == 4 {
                            continue;
                        }
                        let _ = RoundRect(hdc, left, y + side(top), left + key, y + side(top) + key, 2, 2);
                    }
                }
                let _ = RoundRect(hdc, x + side(0.32), y + side(0.58), x + side(0.68), y + side(0.58) + key, 2, 2);
            }
            IconSymbol::Lightbulb => {
                let _ = windows::Win32::Graphics::Gdi::Ellipse(hdc, x + side(0.30), y + side(0.16), x + side(0.70), y + side(0.56));
                SelectObject(hdc, fill.into());
                let _ = RoundRect(hdc, x + side(0.40), y + side(0.60), x + side(0.60), y + side(0.68), 2, 2);
                let _ = RoundRect(hdc, x + side(0.43), y + side(0.72), x + side(0.57), y + side(0.78), 2, 2);
            }
        }
        SelectObject(hdc, previous_pen);
        SelectObject(hdc, previous_brush);
        let _ = DeleteObject(pen.into());
        let _ = DeleteObject(fill.into());
    }
}

/// A bar in the brand colour (`#5674B9`) on a white part of a symbol: a title bar, a stroke of a plus.
fn paint_brand_bar(hdc: HDC, (left, top, right, bottom): (i32, i32, i32, i32)) {
    unsafe {
        let brush = CreateSolidBrush(rgb(86, 116, 185));
        FillRect(hdc, &RECT { left, top, right, bottom }, brush);
        let _ = DeleteObject(brush.into());
    }
}

/// The DPI or the theme of the system changed: make the window again (when it is not as the system says now), keeping
/// what was typed. Run from `WM_RECREATE`, never from the notification itself.
fn recreate(at: Option<(i32, i32)>) {
    use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;
    let Some((hwnd, host, port, code, boxes, uses_pairing_code, is_shown)) = FORM.with(|slot| {
        slot.borrow().as_ref().map(|form| (form.hwnd, form.host, form.port, form.code, form.boxes, form.uses_pairing_code, form.peers_shown))
    }) else { return };
    let typed = (text_of_raw(host), text_of_raw(port), text_of_raw(code), text_of_raw(boxes));
    let mut rect = RECT::default();
    let position = at.or_else(|| unsafe { GetWindowRect(hwnd, &mut rect) }.ok().map(|()| (rect.left, rect.top)));
    let _ = is_shown;
    close();
    if let Err(error) = create(true, position) {
        dm_win::log!("cannot make the add-server window again: {error}");
        return;
    }
    if let Some((host, port, code, boxes)) = FORM.with(|slot| slot.borrow().as_ref().map(|form| (form.host, form.port, form.code, form.boxes))) {
        set_text(host, &typed.0);
        set_text(port, &typed.1);
        set_text(code, &typed.2);
        set_text(boxes, &typed.3);
    }
    if uses_pairing_code {
        set_code_kind(true);
    }
    update_state();
    update_peers(&crate::peer_discovery::snapshot());
}

/// Whether the system's DPI or theme is no longer the one this window was made for.
fn environment_changed() -> bool {
    FORM.with(|slot| slot.borrow().as_ref().is_some_and(|form| {
        (current_scale(form.hwnd) - form.scale).abs() > 0.01 || crate::store::is_dark_theme() != form.dark
    }))
}

fn text_of_raw(window: HWND) -> String {
    unsafe {
        let length = GetWindowTextLengthW(window).max(0) as usize;
        let mut buffer = vec![0u16; length + 1];
        let copied = GetWindowTextW(window, &mut buffer).max(0) as usize;
        String::from_utf16_lossy(&buffer[..copied])
    }
}

unsafe extern "system" fn window_proc(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    use windows::Win32::UI::WindowsAndMessaging::{WM_DPICHANGED, WM_SETTINGCHANGE, WM_THEMECHANGED};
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
        WM_COMMAND => {
            let (id, code) = ((wparam.0 & 0xFFFF) as i32, wparam.0 >> 16);
            match id {
                ID_OK => submit(),
                ID_CANCEL => close(),
                ID_HOST if code == EN_CHANGE => host_changed(),
                ID_PORT | ID_CODE | ID_BOXES if code == EN_CHANGE => update_state(),
                ID_CODE_KIND => set_code_kind(!uses_pairing_code()),
                ID_PEER if code == CBN_SELCHANGE as usize => peer_chosen(),
                _ => {}
            }
            LRESULT(0)
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            // Labels take the window's colour (STATIC's own is the dialog grey); in the dark theme the text is white and
            // the fields a little lighter than the window. The grey texts are a little less bright.
            let dc = HDC(wparam.0 as *mut _);
            let control = HWND(lparam.0 as *mut _);
            let colours = FORM.with(|slot| slot.borrow().as_ref().map(|form| (form.dark, form.background, form.field, form.notes.contains(&control), control == form.peer_choice)));
            match colours {
                Some((true, background, field, is_note, is_choice)) => unsafe {
                    let is_field = message == WM_CTLCOLOREDIT || message == WM_CTLCOLORLISTBOX || is_choice;
                    SetTextColor(dc, if is_note { DARK_SECONDARY } else { DARK_TEXT });
                    SetBkColor(dc, if is_field { DARK_FIELD } else { DARK_BACKGROUND });
                    LRESULT(if is_field { field.0 } else { background.0 } as isize)
                },
                Some((false, _, _, is_note, _)) => unsafe {
                    if is_note {
                        SetTextColor(dc, LIGHT_SECONDARY);
                    }
                    SetBkColor(dc, COLORREF(GetSysColor(COLOR_WINDOW)));
                    LRESULT(GetSysColorBrush(COLOR_WINDOW).0 as isize)
                },
                None => unsafe { DefWindowProcW(window, message, wparam, lparam) },
            }
        }
        WM_PAINT => {
            let scale = FORM.with(|slot| slot.borrow().as_ref().map(|form| form.scale));
            let mut ps = PAINTSTRUCT::default();
            let hdc = unsafe { BeginPaint(window, &mut ps) };
            if let Some(scale) = scale {
                paint_icon(hdc, scale);
            }
            let _ = unsafe { EndPaint(window, &ps) };
            LRESULT(0)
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
                        let _ = DeleteObject(form.mono_font.into());
                        let _ = DeleteObject(form.digits_font.into());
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

#[cfg(test)]
pub(crate) fn is_open() -> bool { FORM.with(|slot| slot.borrow().is_some()) }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connect_needs_a_host_a_port_and_a_code_typed_or_saved() {
        assert!(can_connect("windows-pc", Some(47800), "ABCD-EFGH", false, true));
        assert!(can_connect("windows-pc", Some(47800), "", true, true), "the saved code is used");
        assert!(!can_connect("windows-pc", Some(47800), "", false, true));
        assert!(!can_connect("", Some(47800), "ABCD", true, true));
        assert!(!can_connect("windows-pc", None, "ABCD", true, true));
        // The six boxes (G-94): all six digits, or none while a code is saved.
        assert!(can_connect("windows-pc", Some(47800), "123456", false, false));
        assert!(!can_connect("windows-pc", Some(47800), "12345", true, false), "five digits are not a code");
        assert!(can_connect("windows-pc", Some(47800), "", true, false));
        assert!(!can_connect("windows-pc", Some(47800), "", false, false));
    }

    #[test]
    fn native_tailnet_choices_keep_fields_selection_and_size_without_auto_connecting() {
        use windows::Win32::UI::WindowsAndMessaging::CB_GETCOUNT;
        struct Window(HWND);
        impl Drop for Window { fn drop(&mut self) { let _ = unsafe { DestroyWindow(self.0) }; } }
        let peer = |host: &str| Peer { host: host.into(), name: host.split('.').next().unwrap().into(), addresses: Vec::new(),
            platform: dm_protocol::ServerPlatform::Windows, state: ServerState::Available };
        let mut snapshot = Snapshot { peers: vec![peer("alpha.test"), peer("beta.test")], ..Default::default() };
        crate::peer_discovery::set_snapshot(snapshot.clone());
        create(false, None).unwrap();
        let (window, host, port, code, combo, scale) = FORM.with(|slot| {
            let slot = slot.borrow();
            let form = slot.as_ref().unwrap();
            (Window(form.hwnd), form.host, form.port, form.code, form.peer_choice, form.scale)
        });
        set_text(host, "manual.test");
        set_text(port, "48700");
        set_code_kind(true);
        set_text(code, "ABCD-EFGH-IJKL-MNOP");
        crate::app::with_menu_creation_borrow(|| update_peers(&snapshot));
        assert_eq!(entered(), Some(("manual.test".into(), Some(48700), "ABCD-EFGH-IJKL-MNOP".into())));
        assert_eq!(unsafe { SendMessageW(combo, CB_GETCOUNT, None, None) }.0, 3);
        let mut area = RECT::default();
        unsafe { GetClientRect(window.0, &mut area) }.unwrap();
        assert!((area.bottom as f32 / scale - (CLIENT_SIZE.1 + PEERS_HEIGHT) as f32).abs() <= 1.0);
        unsafe {
            SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(2)), None);
            SendMessageW(window.0, WM_COMMAND, Some(WPARAM(((CBN_SELCHANGE as usize) << 16) | ID_PEER as usize)), Some(LPARAM(combo.0 as isize)));
        }
        assert_eq!(text_of(host), "beta.test");
        assert_eq!(text_of(port), "48700");
        assert_eq!(text_of(code), "ABCD-EFGH-IJKL-MNOP");
        snapshot.peers.reverse();
        crate::peer_discovery::set_snapshot(snapshot.clone());
        update_peers(&snapshot);
        assert_eq!(unsafe { SendMessageW(combo, CB_GETCURSEL, None, None) }.0, 1);
        for peer in &mut snapshot.peers { peer.state = ServerState::Unavailable; }
        crate::peer_discovery::set_snapshot(snapshot.clone());
        update_peers(&snapshot);
        assert!(!FORM.with(|slot| slot.borrow().as_ref().unwrap().peers_shown));
        assert_eq!(text_of(host), "beta.test");
        unsafe { GetClientRect(window.0, &mut area) }.unwrap();
        assert!((area.bottom as f32 / scale - CLIENT_SIZE.1 as f32).abs() <= 1.0);
        assert!(!unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(window.0) }.as_bool());
        drop(window);
        crate::peer_discovery::set_snapshot(Snapshot::default());
    }
}

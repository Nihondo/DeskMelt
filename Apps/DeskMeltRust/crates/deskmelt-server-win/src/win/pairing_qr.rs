//! The pairing QR code (`PairingQRView` on the Mac): a small modeless window that shows this PC's address, port and
//! pairing code as a `PairingLink` for the iPad and iPhone client to scan. It exists only while the user asks for it,
//! because the code in it is the pairing code. It is not kept out of screen capture (decided 2026-11-01: a connected
//! client already knows the code and only the own tailnet can connect, so an entire-screen stream may show it, as on
//! the Mac; `docs/done/windows-wise-token.md` §18.3). All HWNDs belong to the tray's UI
//! thread; the Tailscale lookup runs on a worker thread that posts its result back.

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use dm_core::pairing_link::PairingLink;
use dm_core::qr::{QUIET_ZONE, QrModules};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, GetMonitorInfoW, GetStockObject, HBRUSH, HDC,
    InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, PAINTSTRUCT, SetBkColor, SetTextColor,
    WHITE_BRUSH,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForMonitor, GetDpiForSystem, GetDpiForWindow, MDT_EFFECTIVE_DPI,
};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, Result, w};

use super::settings_window::{Fonts, Theme, scale};
use crate::localization::text;
use crate::log;
use crate::panel_layout::{Area, place_popover};
use crate::server::Server;
use crate::win::tailscale;

const WIDTH: i32 = 320;
const MARGIN: i32 = 20;
const QR_SIDE: i32 = 248;
const CAPTION_TOP: i32 = MARGIN + QR_SIDE + 16;
const CAPTION_HEIGHT: i32 = 64;
const HEIGHT: i32 = CAPTION_TOP + CAPTION_HEIGHT + MARGIN;
/// `SS_CENTER`, which the `windows` crate does not define: centered static text.
const SS_CENTER: u32 = 0x1;
/// Posted by the worker thread: `wparam` is the generation of the request, `lparam` a leaked `Box<Phase>`.
const LOADED: u32 = WM_APP + 1;

/// Space between the button and the window, in 96-dpi units.
const ANCHOR_GAP: i32 = 8;

thread_local! {
    static WINDOW: Cell<Option<HWND>> = const { Cell::new(None) };
    /// The button the next `open` belongs to (set by whoever has the button, since the tray panel is gone by then).
    static ANCHOR: Cell<Option<Area>> = const { Cell::new(None) };
}

enum Phase {
    Loading,
    Ready(QrModules),
    Failed(String),
}

struct State {
    server: Arc<Server>,
    window: Cell<HWND>,
    caption: Cell<HWND>,
    dpi: Cell<u32>,
    /// Counts requests, so that the answer to an older one (the code was renewed meanwhile) is dropped.
    generation: Cell<usize>,
    phase: RefCell<Phase>,
    theme: RefCell<Theme>,
    fonts: RefCell<Fonts>,
}

/// Remembers `button` (a window of this process) so that the next `open` puts the QR code under it, or above it when
/// there is no room below, like the Mac's popover.
pub fn set_anchor(button: HWND) {
    let mut frame = RECT::default();
    if !button.0.is_null() && unsafe { GetWindowRect(button, &mut frame) }.is_ok() {
        set_anchor_rect(frame);
    }
}

/// Remembers a screen-coordinate rectangle so the next `open` puts the QR popover next to it.
pub fn set_anchor_rect(frame: RECT) {
    ANCHOR.set(Some(Area { left: frame.left, top: frame.top, right: frame.right, bottom: frame.bottom }));
}

/// The top-left corner and the DPI for the window next to `anchor`: the monitor that
/// holds the button decides the work area and the scale.
fn anchored(anchor: Area) -> (i32, i32, u32) {
    let center = POINT { x: anchor.center_x(), y: anchor.center_y() };
    let monitor = unsafe { MonitorFromPoint(center, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = unsafe { GetMonitorInfoW(monitor, &mut info) };
    let work = Area {
        left: info.rcWork.left,
        top: info.rcWork.top,
        right: info.rcWork.right,
        bottom: info.rcWork.bottom,
    };
    let (mut dpi_x, mut dpi_y) = (96, 96);
    let _ = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
    let dpi = dpi_x.max(96);
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN;
    let mut frame = RECT { left: 0, top: 0, right: scale(WIDTH, dpi), bottom: scale(HEIGHT, dpi) };
    unsafe {
        let _ = AdjustWindowRectExForDpi(&mut frame, style, false, WINDOW_EX_STYLE(0), dpi);
    }
    let (x, y) =
        place_popover(anchor, frame.right - frame.left, frame.bottom - frame.top, work, scale(ANCHOR_GAP, dpi));
    (x, y, dpi)
}

/// Shows the window, or brings the open one to the front.
pub fn open(server: Arc<Server>) -> Result<()> {
    let anchor = ANCHOR.take();
    if let Some(window) = WINDOW.get() {
        unsafe {
            let _ = ShowWindow(window, SW_RESTORE);
            if let Some(anchor) = anchor {
                let (x, y, _) = anchored(anchor);
                let _ = SetWindowPos(window, None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER);
            }
            let _ = SetForegroundWindow(window);
        }
        return Ok(());
    }
    let instance = unsafe { GetModuleHandleW(None)? };
    let class = WNDCLASSW {
        lpfnWndProc: Some(procedure),
        hInstance: instance.into(),
        lpszClassName: w!("DeskMeltPairingQR"),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW)? },
        ..Default::default()
    };
    unsafe { RegisterClassW(&class) };
    let (left, top, dpi) = match anchor {
        Some(anchor) => anchored(anchor),
        None => (CW_USEDEFAULT, CW_USEDEFAULT, unsafe { GetDpiForSystem() }.max(96)),
    };
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN;
    let mut frame = RECT { left: 0, top: 0, right: scale(WIDTH, dpi), bottom: scale(HEIGHT, dpi) };
    unsafe {
        let _ = AdjustWindowRectExForDpi(&mut frame, style, false, WINDOW_EX_STYLE(0), dpi);
    }
    let window = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("DeskMeltPairingQR"),
            &HSTRING::from(text("pairing_qr.title", &[])),
            style,
            left,
            top,
            frame.right - frame.left,
            frame.bottom - frame.top,
            None,
            None,
            Some(instance.into()),
            None,
        )?
    };
    super::tray::set_window_icons(window);
    let state = Box::new(State {
        server,
        window: Cell::new(window),
        caption: Cell::new(HWND::default()),
        dpi: Cell::new(unsafe { GetDpiForWindow(window) }.max(96)),
        generation: Cell::new(0),
        phase: RefCell::new(Phase::Loading),
        theme: RefCell::new(Theme::new()),
        fonts: RefCell::new(Fonts::new(dpi)),
    });
    let pointer = Box::into_raw(state);
    unsafe {
        SetWindowLongPtrW(window, GWLP_USERDATA, pointer as isize);
    }
    if let Err(error) = unsafe { &*pointer }.build() {
        unsafe {
            let _ = DestroyWindow(window);
        }
        return Err(error);
    }
    WINDOW.set(Some(window));
    unsafe {
        let _ = ShowWindow(window, SW_SHOW);
        let _ = SetForegroundWindow(window);
    }
    unsafe { &*pointer }.load();
    Ok(())
}

/// The pairing code changed: draws the open window again with the new code. Does nothing when it is closed.
pub fn reload() {
    if let Some(window) = WINDOW.get()
        && let Some(state) = state(window)
    {
        state.load();
    }
}

fn state<'a>(window: HWND) -> Option<&'a State> {
    let pointer = unsafe { GetWindowLongPtrW(window, GWLP_USERDATA) } as *const State;
    unsafe { pointer.as_ref() }
}

impl State {
    fn build(&self) -> Result<()> {
        let caption = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                &HSTRING::from(text("pairing_qr.loading", &[])),
                WS_CHILD | WS_VISIBLE | WINDOW_STYLE(SS_CENTER),
                0,
                0,
                0,
                0,
                Some(self.window.get()),
                None,
                Some(GetModuleHandleW(None)?.into()),
                None,
            )?
        };
        self.caption.set(caption);
        self.apply_theme();
        self.layout();
        Ok(())
    }

    /// Asks Tailscale for this PC's address on a worker thread (the CLI takes a moment) and shows the code when it is
    /// back. The link is made there from what is read now, so a late answer never mixes old and new values.
    fn load(&self) {
        let generation = self.generation.get() + 1;
        self.generation.set(generation);
        self.show(Phase::Loading);
        let (port, name) = (self.server.port(), self.server.name());
        let code = self.server.pairing_code.read().unwrap().clone();
        let window = self.window.get().0 as isize;
        std::thread::spawn(move || {
            let raw = Box::into_raw(Box::new(make_phase(port, name, code)));
            let posted = unsafe {
                PostMessageW(Some(HWND(window as *mut _)), LOADED, WPARAM(generation), LPARAM(raw as isize))
            };
            if posted.is_err() {
                // The window is gone; nobody will take the answer.
                drop(unsafe { Box::from_raw(raw) });
            }
        });
    }

    fn show(&self, phase: Phase) {
        let caption = match &phase {
            Phase::Loading => text("pairing_qr.loading", &[]),
            Phase::Ready(_) => text("pairing_qr.instruction", &[]),
            Phase::Failed(message) => message.clone(),
        };
        *self.phase.borrow_mut() = phase;
        unsafe {
            let _ = SetWindowTextW(self.caption.get(), &HSTRING::from(caption));
            let _ = InvalidateRect(Some(self.window.get()), None, true);
        }
    }

    fn layout(&self) {
        let dpi = self.dpi.get();
        unsafe {
            let _ = MoveWindow(
                self.caption.get(),
                scale(MARGIN, dpi),
                scale(CAPTION_TOP, dpi),
                scale(WIDTH - 2 * MARGIN, dpi),
                scale(CAPTION_HEIGHT, dpi),
                true,
            );
            SendMessageW(
                self.caption.get(),
                WM_SETFONT,
                Some(WPARAM(self.fonts.borrow().body.0 as usize)),
                Some(LPARAM(1)),
            );
        }
    }

    fn apply_theme(&self) {
        dm_win::theme::set_dark_title_bar(self.window.get(), self.theme.borrow().dark);
    }

    fn paint(&self) {
        let window = self.window.get();
        let mut paint = PAINTSTRUCT::default();
        let dc = unsafe { BeginPaint(window, &mut paint) };
        self.draw(dc, &paint.rcPaint);
        unsafe {
            let _ = EndPaint(window, &paint);
        }
    }

    fn draw(&self, dc: HDC, frame: &RECT) {
        unsafe {
            let _ = FillRect(dc, frame, self.theme.borrow().background_brush);
        }
        let Phase::Ready(modules) = &*self.phase.borrow() else { return };
        let dpi = self.dpi.get();
        // Whole device pixels per module keep the edges sharp, which cameras need.
        let count = (modules.size + 2 * QUIET_ZONE) as i32;
        let cell = (scale(QR_SIDE, dpi) / count).max(1);
        let side = cell * count;
        let left = (scale(WIDTH, dpi) - side) / 2;
        let top = scale(MARGIN, dpi) + (scale(QR_SIDE, dpi) - side) / 2;
        unsafe {
            // Black on white with a quiet zone, whatever the theme: scanners expect that.
            let paper = RECT { left, top, right: left + side, bottom: top + side };
            let _ = FillRect(dc, &paper, HBRUSH(GetStockObject(WHITE_BRUSH).0));
            let ink = CreateSolidBrush(windows::Win32::Foundation::COLORREF(0));
            let quiet = QUIET_ZONE as i32;
            for row in 0..modules.size {
                // One rectangle per run of dark modules instead of one per module.
                let mut column = 0;
                while column < modules.size {
                    if !modules.is_dark(column, row) {
                        column += 1;
                        continue;
                    }
                    let start = column;
                    while modules.is_dark(column, row) {
                        column += 1;
                    }
                    let run = RECT {
                        left: left + (start as i32 + quiet) * cell,
                        top: top + (row as i32 + quiet) * cell,
                        right: left + (column as i32 + quiet) * cell,
                        bottom: top + (row as i32 + quiet + 1) * cell,
                    };
                    let _ = FillRect(dc, &run, ink);
                }
            }
            let _ = DeleteObject(ink.into());
        }
    }
}

/// Runs on the worker thread.
fn make_phase(port: u16, name: String, code: String) -> Phase {
    let host = match tailscale::self_address() {
        Ok(Some(host)) => host,
        Ok(None) => return Phase::Failed(text("pairing_qr.no_tailscale", &[])),
        Err(error) => return Phase::Failed(text("pairing_qr.tailscale_error", &[("error", error)])),
    };
    let url = PairingLink { host, port, code, name: Some(name) }.url();
    match QrModules::encode(&url) {
        Ok(modules) => Phase::Ready(modules),
        Err(error) => {
            log!("cannot make the pairing QR code: {error}");
            Phase::Failed(text("pairing_qr.failed", &[]))
        }
    }
}

unsafe extern "system" fn procedure(window: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if message == WM_NCDESTROY {
        let pointer = unsafe { SetWindowLongPtrW(window, GWLP_USERDATA, 0) } as *mut State;
        if !pointer.is_null() {
            drop(unsafe { Box::from_raw(pointer) });
        }
        WINDOW.set(None);
        return unsafe { DefWindowProcW(window, message, wp, lp) };
    }
    if message == LOADED {
        // Take the box back even when the answer is stale, or it leaks.
        let phase = unsafe { Box::from_raw(lp.0 as *mut Phase) };
        if let Some(state) = state(window)
            && state.generation.get() == wp.0
        {
            state.show(*phase);
        }
        return LRESULT(0);
    }
    let Some(state) = state(window) else { return unsafe { DefWindowProcW(window, message, wp, lp) } };
    match message {
        WM_PAINT => {
            state.paint();
            LRESULT(0)
        }
        WM_PRINTCLIENT => {
            let mut frame = RECT::default();
            unsafe {
                let _ = GetClientRect(window, &mut frame);
            }
            state.draw(HDC(wp.0 as *mut _), &frame);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_CTLCOLORSTATIC => {
            let theme = state.theme.borrow();
            let dc = HDC(wp.0 as *mut _);
            unsafe {
                SetBkColor(dc, theme.background);
                SetTextColor(dc, theme.text);
            }
            LRESULT(theme.background_brush.0 as isize)
        }
        WM_KEYDOWN if wp.0 == usize::from(VK_ESCAPE.0) => {
            unsafe {
                let _ = DestroyWindow(window);
            }
            LRESULT(0)
        }
        WM_DPICHANGED => {
            state.dpi.set((wp.0 & 0xffff) as u32);
            super::tray::set_window_icons(window);
            *state.fonts.borrow_mut() = Fonts::new(state.dpi.get());
            let frame = unsafe { &*(lp.0 as *const RECT) };
            unsafe {
                let _ = SetWindowPos(
                    window,
                    None,
                    frame.left,
                    frame.top,
                    frame.right - frame.left,
                    frame.bottom - frame.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            state.layout();
            LRESULT(0)
        }
        WM_THEMECHANGED | WM_SETTINGCHANGE => {
            *state.theme.borrow_mut() = Theme::new();
            state.apply_theme();
            unsafe {
                let _ = InvalidateRect(Some(window), None, true);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(window, message, wp, lp) },
    }
}

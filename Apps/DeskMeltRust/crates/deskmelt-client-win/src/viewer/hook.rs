//! The keyboard of the remote window that is in front: a low-level hook (`WH_KEYBOARD_LL`, spike S23) on the UI thread,
//! while one of the viewer windows is the active window. `KeyRouter` says, for each key, what to send to the server and
//! whether this PC is to be kept from seeing it; the events go to the connection through the driver's handle.
//!
//! The hook is installed once and stays; with no window active it passes everything on. Injected keys (from other
//! programs, or the on-screen keyboard) are not touched.

use std::cell::{Cell, RefCell};

use dm_client_core::connection::{WindowEvent, WindowKey};
use dm_client_core::driver::Handle;
use dm_client_core::key_recording::{Did, WindowsContext, WindowsKeyIn, WindowsRecorderLine};
use dm_client_core::keys::{Captured, KeyCapture, KeyEvent, KeyRouter};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetForegroundWindow, HHOOK, KBDLLHOOKSTRUCT, PostMessageW, SetWindowsHookExW, WH_KEYBOARD_LL, WM_APP, WM_KEYDOWN,
    WM_SYSKEYDOWN,
};

struct Active {
    connection: u32,
    key: WindowKey,
    router: KeyRouter,
    handle: Handle,
    /// The keyboard type this activation told the connection (`tell_keyboard_type`); none until the first key.
    told_keyboard_type: Option<u32>,
    /// What `router` was made with, for the key recorder (`key_recorder`); none for an entire screen's window, whose F11 the
    /// hook handles before the router.
    recording: Option<WindowsContext>,
    /// The context the recorder wrote last for this activation (it writes another when the router's state changes).
    recorded: Option<(u64, WindowsContext)>,
}

thread_local! {
    static ACTIVE: RefCell<Option<Active>> = const { RefCell::new(None) };
    static HOOK: Cell<Option<isize>> = const { Cell::new(None) };
    /// A local menu is open: its keys (arrows, Enter, Escape) are the menu's, not the remote window's.
    static SUSPENDED: Cell<bool> = const { Cell::new(false) };
    /// The key mapping page is waiting for a key: every key goes to it and nowhere else.
    static CAPTURE: RefCell<Option<Capture>> = const { RefCell::new(None) };
    /// A drop-down of the waiting page is open: its keys are the menu's, and the wait goes on after it closes.
    static CAPTURE_PAUSED: Cell<bool> = const { Cell::new(false) };
}

/// The key mapping page asked for a key and the user pressed one (`start_capture`): `wparam` is the key's wire code, or
/// `CAPTURED_UNMAPPABLE`, and `lparam` the `CGEventFlags` modifiers held with it.
pub const WM_KEY_CAPTURED: u32 = WM_APP + 3;
/// The window that asked for a key stopped being in front: nobody is waiting for a key any more (the keys are the system's again).
pub const WM_KEY_CAPTURE_LOST: u32 = WM_APP + 4;
/// `WM_KEY_CAPTURED`'s `wparam` for a key no rule may use (Caps Lock, a key without a Mac code).
pub const CAPTURED_UNMAPPABLE: usize = 0xFFFF;

/// The window that is waiting for a key, and what turns the keys into wire codes.
struct Capture {
    window: HWND,
    keys: KeyCapture,
}

const VK_F11: u16 = 0x7A;
const LLKHF_EXTENDED: u32 = 0x01;
const LLKHF_INJECTED: u32 = 0x10;

/// Whether Ctrl, Alt or Shift is held (a chord with F11 is the remote machine's).
fn is_shortcut_modifier_down() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL, VK_MENU, VK_SHIFT};
    [VK_CONTROL, VK_MENU, VK_SHIFT].into_iter().any(|key| unsafe { GetAsyncKeyState(i32::from(key.0)) } < 0)
}

/// A key only a Japanese keyboard has may have just settled what the keyboard is (`KeyRouter::route`, W-89): the connection is
/// given the keyboard type that applies now, and a Mac server is told before the keys that follow (protocol 26). The
/// connection says nothing when it has that type already, and nothing to a Windows server.
fn tell_keyboard_type(active: &mut Active) {
    let Some(viewer) = super::find(active.connection, active.key) else { return };
    let wanted = viewer.keyboard_type_to_tell();
    if active.told_keyboard_type == Some(wanted) {
        return;
    }
    active.told_keyboard_type = Some(wanted);
    active.handle.call(move |connection| connection.note_keyboard_type(Some(wanted)));
}

fn send(handle: &Handle, key: WindowKey, events: Vec<dm_protocol::InputEvent>) {
    for event in events {
        handle.call(move |connection| connection.window_event(key, WindowEvent::Input(event)));
    }
}

/// `window` is the active one: its keys go to the server through `router`, which was made with `recording` (none for an entire
/// screen's window: its keys are not recorded).
pub fn activate(connection: u32, window: WindowKey, router: KeyRouter, handle: Handle, recording: Option<WindowsContext>) {
    deactivate();
    SUSPENDED.with(|suspended| suspended.set(false));
    ACTIVE.with(|active| {
        *active.borrow_mut() = Some(Active { connection, key: window, router, handle, told_keyboard_type: None, recording, recorded: None })
    });
    install();
}

/// Whether the key recorder is to write this hook event: a test asks for it (`key_recorder::recording`) and the window is not
/// an entire screen's. The router's context is written first at the start of a recording and when it is not the one written
/// last.
fn starts_recording(active: &mut Active, info: &KBDLLHOOKSTRUCT) -> bool {
    let Some(base) = &active.recording else { return false };
    let Some(recording) = super::key_recorder::recording() else { return false };
    let current = (recording, active.router.recording_context(base));
    if active.recorded.as_ref() != Some(&current) {
        super::key_recorder::write(&WindowsRecorderLine::Context { time: info.time, context: current.1.clone() });
        active.recorded = Some(current);
    }
    true
}

fn record(info: &KBDLLHOOKSTRUCT, message: u32, did: Did) {
    if let Some(input) = WindowsKeyIn::from_hook(info.vkCode, info.scanCode, info.flags.0, message) {
        super::key_recorder::write(&WindowsRecorderLine::Event { time: info.time, input, did });
    }
}

/// The window `window` of `connection` is no longer the one in front (or is gone): what it holds is let go of, but only
/// when it is the one the keys go to. A window in the background that closes must not stop the one in front.
pub fn deactivate_for(connection: u32, window: WindowKey) {
    let is_active = ACTIVE.with(|active| active.borrow().as_ref().is_some_and(|active| active.connection == connection && active.key == window));
    if is_active {
        deactivate();
    }
}

/// Typing with this PC's input method, for the window that has the keys (see `KeyRouter::set_local_input`).
pub fn set_local_input(connection: u32, window: WindowKey, is_enabled: bool) {
    with_active(connection, window, |router| router.set_local_input(is_enabled));
}

/// The input method of the window that has the keys has text being composed (or no longer has).
pub fn set_composing(connection: u32, window: WindowKey, is_composing: bool) {
    with_active(connection, window, |router| router.set_composing(is_composing));
}

fn with_active(connection: u32, window: WindowKey, change: impl FnOnce(&mut KeyRouter)) {
    ACTIVE.with(|active| {
        if let Ok(mut active) = active.try_borrow_mut()
            && let Some(active) = active.as_mut()
            && active.connection == connection
            && active.key == window
        {
            change(&mut active.router);
        }
    });
}

/// A local menu opens or closes. While it is open the keys stay on this PC; what is held is let go of on the server
/// when it opens (the Alt that opened it was sent).
pub fn set_menu_open(is_open: bool) {
    crate::gamepad::set_menu_open(is_open);
    SUSPENDED.with(|suspended| suspended.set(is_open));
    if is_open && let Some(mut active) = ACTIVE.with(|active| active.borrow_mut().take()) {
        let events = active.router.release_all();
        send(&active.handle, active.key, events);
        ACTIVE.with(|slot| *slot.borrow_mut() = Some(active));
    }
}

/// No viewer window is active any more: what it holds is let go of on the server.
pub fn deactivate() {
    if let Some(mut active) = ACTIVE.with(|active| active.borrow_mut().take()) {
        let events = active.router.release_all();
        send(&active.handle, active.key, events);
    }
}

/// Whether the key `vk` of a reserved shortcut the window that has the keys claimed is still down (`KeyRouter::holds_reserved`).
pub fn holds_reserved(vk: u16) -> bool {
    ACTIVE.with(|active| active.try_borrow().ok().and_then(|active| active.as_ref().map(|a| a.router.holds_reserved(vk))).unwrap_or(false))
}

/// Whether the window that has the keys was given a key with Alt that Windows never saw (`KeyRouter::alt_chord_sent`, W-118):
/// Windows then takes the Alt for one pressed alone.
pub fn alt_chord_sent() -> bool {
    ACTIVE.with(|active| active.try_borrow().ok().and_then(|active| active.as_ref().map(|a| a.router.alt_chord_sent())).unwrap_or(false))
}

/// The `CGEventFlags` of the modifiers held now, for the mouse events of the active window.
pub fn modifier_flags() -> u64 {
    ACTIVE.with(|active| active.try_borrow().ok().and_then(|active| active.as_ref().map(|a| a.router.mapper().flags())).unwrap_or(0))
}

/// The key mapping page of `window` waits for a key (W-87 B4): until `stop_capture`, or until `window` is not the one in front,
/// each key goes to it as `WM_KEY_CAPTURED` and is kept from everything else (the Windows key and Alt+Tab too, since this PC
/// is not to act on what the user means to be a rule). The keys of a viewer window are not looked at meanwhile.
pub fn start_capture(window: HWND, keys: KeyCapture) {
    CAPTURE_PAUSED.with(|paused| paused.set(false));
    CAPTURE.with(|capture| *capture.borrow_mut() = Some(Capture { window, keys }));
    install();
}

/// Nobody waits for a key any more.
pub fn stop_capture() {
    CAPTURE_PAUSED.with(|paused| paused.set(false));
    CAPTURE.with(|capture| *capture.borrow_mut() = None);
}

/// The waiting page opens (`true`) or closes (`false`) a menu of its own: meanwhile the arrows, Enter and Escape are
/// the menu's and none of them becomes the key of the rule.
pub fn set_capture_paused(is_paused: bool) {
    CAPTURE_PAUSED.with(|paused| paused.set(is_paused));
}

/// The key of a hook event, for the page that waits for one. True when the key is taken (and kept from the system).
fn capture_key(info: &KBDLLHOOKSTRUCT, message: u32) -> bool {
    if CAPTURE_PAUSED.with(Cell::get) {
        return false;
    }
    CAPTURE.with(|slot| {
        let Ok(mut slot) = slot.try_borrow_mut() else { return false };
        let Some(capture) = slot.as_mut() else { return false };
        if info.flags.0 & LLKHF_INJECTED != 0 && !accepts_injected() {
            return false;
        }
        // The page is not in front any more: nobody is waiting, so the keys are the system's again.
        if unsafe { GetForegroundWindow() } != capture.window {
            let window = capture.window;
            *slot = None;
            let _ = unsafe { PostMessageW(Some(window), WM_KEY_CAPTURE_LOST, WPARAM(0), LPARAM(0)) };
            return false;
        }
        let event = KeyEvent {
            vk: info.vkCode as u16,
            scan_code: info.scanCode as u16,
            extended: info.flags.0 & LLKHF_EXTENDED != 0,
            is_down: matches!(message, WM_KEYDOWN | WM_SYSKEYDOWN),
        };
        if let Some(captured) = capture.keys.feed(event) {
            let (key, modifiers) = match captured {
                Captured::Key(key) => (usize::from(key.key_code), key.modifiers as isize),
                Captured::Unmappable => (CAPTURED_UNMAPPABLE, 0),
            };
            let _ = unsafe { PostMessageW(Some(capture.window), WM_KEY_CAPTURED, WPARAM(key), LPARAM(modifiers)) };
        }
        true
    })
}

/// The keys of a Japanese keyboard that are not letters (変換, 無変換, ひらがな, 半角/全角, 英数) and every key that maps to
/// nothing are logged with what was done to them: they differ between keyboards and drivers, and are the ones that
/// "do not work" when a driver reports them differently.
fn log_japanese_key(event: &KeyEvent, flags: u32, routing: &dm_client_core::keys::Routing) {
    let is_japanese = matches!(event.scan_code, 0x70 | 0x73 | 0x79 | 0x7B | 0x7D | 0x29 | 0x3A)
        || matches!(event.vk, 0x15 | 0x16 | 0x19 | 0x1C | 0x1D | 0xF0..=0xF5)
        || (routing.events.is_empty() && !routing.swallow && event.is_down && !matches!(event.vk, 0x10 | 0x11 | 0x12 | 0xA0..=0xA5 | 0x5B | 0x5C));
    if is_japanese {
        dm_win::log!(
            "key vk=0x{:02X} scan=0x{:02X} flags=0x{flags:02X} {} -> {} event(s){}",
            event.vk,
            event.scan_code,
            if event.is_down { "down" } else { "up" },
            routing.events.len(),
            if routing.swallow { ", swallowed" } else { ", left to this PC" }
        );
    }
}

/// `DESKMELT_TEST_INJECTED_KEYS=1`: keys that other programs inject count as typed (to drive the client in tests).
pub(super) fn accepts_injected() -> bool {
    static ACCEPTS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ACCEPTS.get_or_init(|| std::env::var_os("DESKMELT_TEST_INJECTED_KEYS").is_some())
}

fn install() {
    if HOOK.with(Cell::get).is_some() {
        return;
    }
    let module = unsafe { GetModuleHandleW(None) }.ok().map(Into::into);
    match unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(procedure), module, 0) } {
        Ok(hook) => HOOK.with(|slot| slot.set(Some(hook.0 as isize))),
        Err(error) => dm_win::log!("cannot install the keyboard hook: {error}"),
    }
}

unsafe extern "system" fn procedure(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && capture_key(unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) }, wparam.0 as u32) {
        return LRESULT(1);
    }
    if code >= 0 && !SUSPENDED.with(Cell::get) {
        let info = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        if info.flags.0 & LLKHF_INJECTED == 0 || accepts_injected() {
            let event = KeyEvent {
                vk: info.vkCode as u16,
                scan_code: info.scanCode as u16,
                extended: info.flags.0 & LLKHF_EXTENDED != 0,
                is_down: matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN),
            };
            let swallow = ACTIVE.with(|active| {
                let Ok(mut active) = active.try_borrow_mut() else { return false };
                let Some(active) = active.as_mut() else { return false };
                // F11 fills the screen with a display (the whole screen of the remote machine); nothing of it goes to that machine.
                if event.vk == VK_F11 && !is_shortcut_modifier_down() {
                    if let Some(viewer) = super::find(active.connection, active.key)
                        && viewer.is_display
                    {
                        if event.is_down {
                            let _ = unsafe {
                                windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(viewer.hwnd), super::WM_RESERVED_SHORTCUT, WPARAM(super::FULL_SCREEN_SHORTCUT), LPARAM(0))
                            };
                        }
                        return true;
                    }
                }
                let records = starts_recording(active, info);
                let mut target_hwnd = None;
                if let Some(reserved) = active.router.claim_reserved_shortcut(event, |shortcut| {
                    let Some(viewer) = super::find(active.connection, active.key) else { return false };
                    if !viewer.accepts_reserved_shortcut(shortcut) {
                        return false;
                    }
                    target_hwnd = Some(viewer.hwnd);
                    true
                }) {
                    if let Some(shortcut) = reserved
                        && let Some(hwnd) = target_hwnd
                    {
                        let _ = unsafe {
                            windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                                Some(hwnd),
                                super::WM_RESERVED_SHORTCUT,
                                WPARAM(shortcut as usize),
                                LPARAM(0),
                            )
                        };
                    }
                    if records {
                        record(info, wparam.0 as u32, Did { reserved: true, swallow: true, out: Vec::new() });
                    }
                    // The release of Ctrl+Alt+Shift+G kept from Windows: the widget panel it opened would wait for it
                    // forever (review aab214b..ccfcede, Codex R4 / agy R1).
                    if !event.is_down && event.vk == u16::from(b'G') {
                        crate::widget_panel::note_g_up();
                    }
                    return true;
                }
                let routing = active.router.route(event);
                log_japanese_key(&event, info.flags.0, &routing);
                if records {
                    record(info, wparam.0 as u32, Did { reserved: false, swallow: routing.swallow, out: routing.events.clone() });
                }
                if event.is_down {
                    tell_keyboard_type(active);
                }
                send(&active.handle, active.key, routing.events);
                routing.swallow
            });
            if swallow {
                return LRESULT(1);
            }
        }
    }
    unsafe { CallNextHookEx(Some(HHOOK(HOOK.with(Cell::get).unwrap_or(0) as *mut _)), code, wparam, lparam) }
}

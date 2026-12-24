//! The Windows clipboard (`ServerClipboard` and `PasteboardBridge` on the Mac). One thread owns a message-only window:
//! it hears every change (`AddClipboardFormatListener`), reads the first text, RTF and image while clients are
//! connected, and writes what a client sends. The sequence number after its own write keeps that from going back.
//! Reading and writing are `dm_win::clipboard`, shared with the Windows client (so an image a Mac holds only as TIFF is
//! written here too, W-76); the thread initializes COM for the imaging component that converts it.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread;

use dm_protocol::ClipboardContent;
use dm_win::clipboard::{Written, read, write};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::DataExchange::{AddClipboardFormatListener, GetClipboardSequenceNumber};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, HWND_MESSAGE, MSG, PostMessageW, RegisterClassW,
    WINDOW_EX_STYLE, WM_APP, WM_CLIPBOARDUPDATE, WNDCLASSW, WS_OVERLAPPED,
};
use windows::core::w;

use crate::clipboard;
use crate::log;

const WRITE: u32 = WM_APP + 2;

type Changed = Box<dyn Fn(ClipboardContent) + Send + Sync>;
type Wanted = Box<dyn Fn() -> bool + Send + Sync>;

static CHANGED: OnceLock<(Wanted, Changed)> = OnceLock::new();
static WINDOW: OnceLock<usize> = OnceLock::new();
static PENDING: Mutex<Option<ClipboardContent>> = Mutex::new(None);
/// The sequence number after our own last write.
static OWN_WRITE: AtomicU32 = AtomicU32::new(0);
/// The last contents sent to clients or written for one. A client on this very PC writes what it gets into the clipboard
/// we watch; the sequence number cannot tell that from a copy by the user, the contents can.
static ECHO: Mutex<clipboard::EchoFilter> = Mutex::new(clipboard::EchoFilter::new());

/// Starts the clipboard thread. `wanted` says whether anyone would get a change (clients connected); `changed` gets the
/// new contents.
pub fn start(
    wanted: impl Fn() -> bool + Send + Sync + 'static,
    changed: impl Fn(ClipboardContent) + Send + Sync + 'static,
) {
    if CHANGED.set((Box::new(wanted), Box::new(changed))).is_err() {
        return;
    }
    let _ = thread::Builder::new().name("clipboard".into()).spawn(|| {
        // The imaging component (WIC) that converts a TIFF-only image needs COM on this thread.
        let _com = match super::runtime::Mta::new() {
            Ok(com) => Some(com),
            Err(error) => {
                log!("clipboard: COM is not available ({error}); a TIFF-only image cannot be written");
                None
            }
        };
        let Ok(instance) = (unsafe { GetModuleHandleW(None) }) else { return };
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance.into(),
            lpszClassName: w!("DeskMeltServerClipboard"),
            ..Default::default()
        };
        unsafe { RegisterClassW(&class) };
        let window = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("DeskMeltServerClipboard"),
                w!("DeskMelt Server clipboard"),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                Some(instance.into()),
                None,
            )
        };
        let Ok(window) = window else {
            log!("clipboard: cannot create its window");
            return;
        };
        let _ = WINDOW.set(window.0 as usize);
        if let Err(error) = unsafe { AddClipboardFormatListener(window) } {
            log!("clipboard: cannot listen for changes: {error}");
        }
        let mut message = MSG::default();
        while unsafe { GetMessageW(&mut message, None, 0, 0) }.as_bool() {
            unsafe { DispatchMessageW(&message) };
        }
    });
}

/// Puts a client's clipboard here (on the clipboard thread).
pub fn apply(content: ClipboardContent) {
    let Some(&window) = WINDOW.get() else { return };
    *PENDING.lock().unwrap() = Some(content);
    let _ = unsafe { PostMessageW(Some(HWND(window as *mut _)), WRITE, WPARAM(0), LPARAM(0)) };
}

unsafe extern "system" fn procedure(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_CLIPBOARDUPDATE => {
            let sequence = unsafe { GetClipboardSequenceNumber() };
            if let Some((wanted, changed)) = CHANGED.get()
                && sequence != OWN_WRITE.load(Ordering::Relaxed)
                && wanted()
                && let Some(content) = read(window)
                && ECHO.lock().unwrap().is_new(&content)
            {
                changed(content);
            }
            LRESULT(0)
        }
        WRITE => {
            if let Some(content) = PENDING.lock().unwrap().take() {
                match write(window, &content) {
                    Written::Done => {}
                    // Nothing was written: the echo filter and the own sequence number stay as they were (review R8).
                    Written::Busy => {
                        log!("clipboard: busy; a client's clipboard was not taken");
                        return LRESULT(0);
                    }
                    Written::TiffNotConverted => log!("clipboard: a TIFF image could not be converted"),
                    // The clipboard is as it was: the echo filter and the own sequence number stay (review R13).
                    Written::Nothing => {
                        log!("clipboard: nothing in a client's clipboard could be written");
                        return LRESULT(0);
                    }
                }
                ECHO.lock().unwrap().written(&content);
                OWN_WRITE.store(unsafe { GetClipboardSequenceNumber() }, Ordering::Relaxed);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

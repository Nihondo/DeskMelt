//! Catches the files of a drag that a client is pulling out of one of this PC's windows (Phase 14-4; `DragCatcher` on
//! the Mac). While the user drags files at the client, the client's input keeps the left button down here, so a real
//! drag of the dragged app (Explorer, say) is running. When the client's pointer leaves the video it probes: a nearly
//! invisible window registered as a drop target is put under the pointer, a one-pixel move makes the drag enter it,
//! and `DragEnter` reads the files (`CF_HDROP`). The drag then waits there, with the button down, while the client drags
//! the files locally. When they are dropped there, the button is released over the window (`Drop`); when they are not,
//! Escape ends the drag.
//!
//! Only files that exist (`CF_HDROP`) are caught. Virtual files (the inside of a zip, an Outlook attachment:
//! `FileGroupDescriptorW`) are written only at the drop, which ends the drag, so they would have to be taken before
//! the client can say yes.
//!
//! The caller is the input thread, which also moves the pointer and presses the keys.

use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use dm_core::keymap::{KeyStroke, WinKey};
use windows::Win32::Foundation::{LPARAM, POINTL, WPARAM};
use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL};
use windows::Win32::System::Ole::{
    CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE, IDropTarget, IDropTarget_Impl, OleInitialize, OleUninitialize,
    RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, GetMessageW, LWA_ALPHA, MSG, PostThreadMessageW, SW_SHOWNOACTIVATE,
    SetLayeredWindowAttributes, ShowWindow, WINDOW_EX_STYLE, WINDOW_STYLE, WM_QUIT, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{Ref, Result, implement, w};

use super::input;
use crate::log;

const SIDE: i32 = 80;
/// The drag entering the window is waited for this long.
const ENTER_TIMEOUT: Duration = Duration::from_millis(600);
/// The drop is waited for this long after the button went up.
const DROP_TIMEOUT: Duration = Duration::from_secs(2);
/// A drag waiting for the client's drop is cancelled after this long.
pub const HOLD_TIMEOUT: Duration = Duration::from_secs(120);
/// `SS_NOTIFY`: without it a static control is transparent to the mouse.
const SS_NOTIFY: u32 = 0x100;
const VK_ESCAPE: u16 = 0x1B;

enum Event {
    Entered(Vec<PathBuf>),
    Dropped(Vec<PathBuf>),
}

/// The window under the pointer and the thread that serves it.
pub struct Catcher {
    point: (i32, i32),
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
    events: Receiver<Event>,
}

struct Started {
    thread_id: u32,
}

impl Catcher {
    /// Puts the catcher under `point` (physical pixels of the virtual desktop) and asks the running drag what it
    /// carries: the catcher and the files, or None when the drag carries no files (or did not enter in time).
    pub fn begin(point: (i32, i32)) -> Option<(Self, Vec<PathBuf>)> {
        let (events_tx, events) = mpsc::channel();
        let (started_tx, started) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("drag catcher".into())
            .spawn(move || serve(point, events_tx, started_tx))
            .ok()?;
        let Ok(Some(Started { thread_id })) = started.recv_timeout(Duration::from_secs(2)) else {
            let _ = thread.join();
            return None;
        };
        let catcher = Self { point, thread_id, thread: Some(thread), events };

        // A drag only notices a window that appeared under the pointer when the pointer moves.
        std::thread::sleep(Duration::from_millis(50));
        input::send(&[input::move_to(point.0 + 1, point.1)]);
        std::thread::sleep(Duration::from_millis(30));
        input::send(&[input::move_to(point.0, point.1)]);

        let deadline = Instant::now() + ENTER_TIMEOUT;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match catcher.events.recv_timeout(left) {
                Ok(Event::Entered(paths)) if !paths.is_empty() => {
                    log!("drag catcher: the drag entered with {} file(s)", paths.len());
                    return Some((catcher, paths));
                }
                Ok(Event::Entered(_)) => {
                    log!("drag catcher: the drag carries no files");
                    return None;
                }
                Ok(Event::Dropped(_)) => continue,
                Err(_) => {
                    log!("drag catcher: the drag did not enter");
                    return None;
                }
            }
        }
    }

    /// The client dropped the files: moves the pointer back onto the catcher (it slid along the edge of the video
    /// while the client dragged on), lets the drag settle, releases the button and takes the files of the drop.
    pub fn release(self, entered: Vec<PathBuf>) -> Vec<PathBuf> {
        log!("drag catcher: releasing the button over the catcher");
        input::send(&[input::move_to(self.point.0 + 1, self.point.1)]);
        std::thread::sleep(Duration::from_millis(40));
        input::send(&[input::move_to(self.point.0, self.point.1)]);
        std::thread::sleep(Duration::from_millis(120));
        input::send(&[input::left_button(false)]);
        let deadline = Instant::now() + DROP_TIMEOUT;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.events.recv_timeout(left) {
                Ok(Event::Dropped(paths)) => return if paths.is_empty() { entered } else { paths },
                Ok(Event::Entered(_)) => continue,
                Err(_) => {
                    log!("drag catcher: the catcher got no drop");
                    return Vec::new();
                }
            }
        }
    }

    /// Ends the drag without a drop: Escape cancels it, then the button is released.
    pub fn cancel(self) {
        let stroke = |is_down| KeyStroke { key: WinKey::Virtual(VK_ESCAPE), is_down };
        input::send(&input::keys(&[stroke(true), stroke(false)]));
        std::thread::sleep(Duration::from_millis(50));
        input::send(&[input::left_button(false)]);
        // The window stays a moment longer (when dropped) so that the release lands on it and not on what is below.
        std::thread::sleep(Duration::from_millis(100));
    }
}

impl Drop for Catcher {
    fn drop(&mut self) {
        let _ = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The thread: a window registered as a drop target, and its message loop.
fn serve(point: (i32, i32), events: Sender<Event>, started: Sender<Option<Started>>) {
    let is_ole_ready = unsafe { OleInitialize(None) }.is_ok();
    let window = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_LAYERED.0),
            w!("STATIC"),
            None,
            WINDOW_STYLE(WS_POPUP.0 | SS_NOTIFY),
            point.0 - SIDE / 2,
            point.1 - SIDE / 2,
            SIDE,
            SIDE,
            None,
            None,
            None,
            None,
        )
    };
    let Ok(window) = window else {
        let _ = started.send(None);
        return;
    };
    let target: IDropTarget = Target { events, has_files: Arc::new(AtomicBool::new(false)) }.into();
    unsafe {
        // Nearly transparent but still there for the mouse (a fully transparent layered window is passed through).
        let _ = SetLayeredWindowAttributes(window, Default::default(), 2, LWA_ALPHA);
        let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
    }
    if let Err(error) = unsafe { RegisterDragDrop(window, &target) } {
        log!("drag catcher: cannot register the drop target: {error}");
        unsafe {
            let _ = DestroyWindow(window);
        }
        let _ = started.send(None);
        return;
    }
    let _ = started.send(Some(Started { thread_id: unsafe { GetCurrentThreadId() } }));

    let mut message = MSG::default();
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.as_bool() {
        unsafe { DispatchMessageW(&message) };
    }
    unsafe {
        let _ = RevokeDragDrop(window);
        let _ = DestroyWindow(window);
        if is_ole_ready {
            OleUninitialize();
        }
    }
}

#[implement(IDropTarget)]
struct Target {
    events: Sender<Event>,
    has_files: Arc<AtomicBool>,
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(&self, data: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, _: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        let paths = data.as_ref().map(paths_of).unwrap_or_default();
        self.has_files.store(!paths.is_empty(), Ordering::Relaxed);
        unsafe { *effect = if paths.is_empty() { DROPEFFECT_NONE } else { DROPEFFECT_COPY } };
        let _ = self.events.send(Event::Entered(paths));
        Ok(())
    }

    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, _: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        unsafe { *effect = if self.has_files.load(Ordering::Relaxed) { DROPEFFECT_COPY } else { DROPEFFECT_NONE } };
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        log!("drag catcher: the drag left the catcher");
        Ok(())
    }

    fn Drop(&self, data: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, _: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        let paths = data.as_ref().map(paths_of).unwrap_or_default();
        log!("drag catcher: dropped with {} file(s)", paths.len());
        unsafe { *effect = DROPEFFECT_COPY };
        let _ = self.events.send(Event::Dropped(paths));
        Ok(())
    }
}

/// The files of a data object, from `CF_HDROP`.
fn paths_of(data: &IDataObject) -> Vec<PathBuf> {
    let format = FORMATETC {
        cfFormat: CF_HDROP.0,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    };
    let Ok(mut medium) = (unsafe { data.GetData(&format) }) else { return Vec::new() };
    let mut paths = Vec::new();
    unsafe {
        let hdrop = HDROP(medium.u.hGlobal.0);
        let count = DragQueryFileW(hdrop, u32::MAX, None);
        for index in 0..count {
            let length = DragQueryFileW(hdrop, index, None) as usize;
            let mut buffer = vec![0u16; length + 1];
            let copied = DragQueryFileW(hdrop, index, Some(&mut buffer)) as usize;
            paths.push(PathBuf::from(std::ffi::OsString::from_wide(&buffer[..copied.min(length)])));
        }
        ReleaseStgMedium(&mut medium);
    }
    paths
}

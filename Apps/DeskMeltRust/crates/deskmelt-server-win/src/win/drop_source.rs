//! Dropping files on whatever is at a point of the screen, as if the user had dragged them there (Phase 14-3;
//! `DropSource` on the Mac, spike S16 in `docs/development-plan.md` §21).
//!
//! A drag as the system does it: the left button is pressed (injected) on a nearly invisible window of ours, which
//! takes the click so that no app gets it, and that window starts OLE's `DoDragDrop` in answer to the press, with a
//! data object holding the files as `CF_HDROP` and a drop source that asks for copying only. Then the pointer is moved
//! to the drop point with `SendInput` and the button released there: the drop source ends the drag with a drop when it
//! sees the button up. The app takes the files (or not) in `IDropTarget::Drop`: the effect that comes back tells which.
//! An elevated app does not take drops from this process (UIPI); that, too, comes back as no effect.
//!
//! The first version never pressed the button; OLE's loop then did not react to the injected moves at all (the mouse
//! capture it relies on only works for other threads' windows while a button is down), and `DoDragDrop` did not return
//! even after the drag was cancelled.
//!
//! The caller is the input thread, so that nothing else moves the pointer meanwhile. A button that is down is always
//! released.

use std::mem::ManuallyDrop;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    DATA_S_SAMEFORMATETC, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, DV_E_FORMATETC, E_NOTIMPL,
    HGLOBAL, LPARAM, OLE_E_ADVISENOTSUPPORTED, POINT, S_OK, WPARAM,
};
use windows::Win32::System::Com::{
    DATADIR_GET, DVASPECT_CONTENT, FORMATETC, IAdviseSink, IDataObject, IDataObject_Impl, IEnumFORMATETC, IEnumSTATDATA,
    STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::{
    CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE, DoDragDrop, IDropSource, IDropSource_Impl, OleInitialize,
    OleUninitialize,
};
use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW, LWA_ALPHA, MSG, PostThreadMessageW,
    SW_SHOWNOACTIVATE, SetLayeredWindowAttributes, ShowWindow, WINDOW_EX_STYLE, WINDOW_STYLE, WM_LBUTTONDOWN, WM_QUIT,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WindowFromPoint,
};
use windows::Win32::UI::Shell::{DROPFILES, SHCreateStdEnumFmtEtc};
use windows::core::{BOOL, Error, HRESULT, Ref, Result, implement, w};

use super::input;
use crate::log;

/// The pointer starts this far from the drop point (pixels) and moves there, so that the app sees it arrive.
const APPROACH: i32 = 140;
const STEPS: i32 = 20;
const STEP_INTERVAL: Duration = Duration::from_millis(15);
/// The pointer rests on the drop point this long before the button goes up, so that apps show where the files would go
/// (Explorer highlights the folder) long enough to be seen in the video.
const HOVER: Duration = Duration::from_millis(400);
/// Without a drop by then the drag is cancelled.
const TIMEOUT: Duration = Duration::from_secs(8);
/// Side of the window that takes the press (pixels): large enough to hold the pointer even if coordinates are scaled.
const CATCHER_SIDE: i32 = 64;
/// `SS_NOTIFY`: without it a static control is transparent to the mouse.
const SS_NOTIFY: u32 = 0x100;

#[derive(Default)]
struct Progress {
    /// `DoDragDrop` has started asking the drop source.
    has_begun: AtomicBool,
    /// `QueryContinueDrag` asked OLE to call `IDropTarget::Drop`.
    drop_requested: AtomicBool,
    is_cancelled: AtomicBool,
}

/// Final outcome of an OLE `DoDragDrop` call once it returns (or loses contact).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropFinish {
    Accepted,
    Rejected,
    Uncertain,
}

/// An in-flight OLE `DoDragDrop` whose target is still handling the drop (for example, showing an overwrite dialog).
pub struct PendingDrop {
    outcome: mpsc::Receiver<DropFinish>,
    progress: Arc<Progress>,
}

impl PendingDrop {
    /// Waits up to `timeout` for `DoDragDrop` to return. Never reports `Rejected` while `DoDragDrop` may still be
    /// reading the dropped files.
    pub fn wait_timeout(&self, timeout: Duration) -> DropFinish {
        match self.outcome.recv_timeout(timeout) {
            Ok(finish) => finish,
            Err(RecvTimeoutError::Disconnected) => {
                if self.progress.has_begun.load(Ordering::Relaxed) {
                    DropFinish::Uncertain
                } else {
                    DropFinish::Rejected
                }
            }
            Err(RecvTimeoutError::Timeout) => DropFinish::Uncertain,
        }
    }
}

/// Result from the input thread starting and briefly monitoring an OLE file drop.
pub enum DropOutcome {
    Accepted,
    Rejected,
    Pending(PendingDrop),
}

impl DropFinish {
    fn into_outcome(self, outcome: mpsc::Receiver<DropFinish>, progress: Arc<Progress>) -> DropOutcome {
        match self {
            Self::Accepted => DropOutcome::Accepted,
            Self::Rejected => DropOutcome::Rejected,
            Self::Uncertain => DropOutcome::Pending(PendingDrop { outcome, progress }),
        }
    }
}

/// What the drag's thread tells once its window is up.
struct Catcher {
    thread: u32,
    window: isize,
}

/// Drops `paths` at `point` (physical pixels of the virtual desktop). Hands back `Pending` once the target app keeps
/// `IDropTarget::Drop` busy so input stays responsive without abandoning the drag.
pub fn drop_files(paths: &[PathBuf], point: (i32, i32)) -> DropOutcome {
    let (x, y) = point;
    // Start on the side where there is room.
    let side = [-APPROACH, APPROACH].into_iter().find(|side| input::is_on_screen(x + side, y)).unwrap_or(0);
    let start = (x + side, y);
    let list = hdrop(paths, point);
    let progress = Arc::new(Progress::default());
    let (ready, window) = mpsc::channel();
    let (finished, outcome) = mpsc::channel();
    let thread_progress = progress.clone();
    let started = thread::Builder::new().name("drop source".into()).spawn(move || {
        drag_thread(list, start, thread_progress, ready, finished);
    });
    if started.is_err() {
        return DropOutcome::Rejected;
    }
    let Ok(Some(catcher)) = window.recv_timeout(Duration::from_secs(2)) else {
        return DropOutcome::Rejected;
    };

    let quit = || {
        let _ = unsafe { PostThreadMessageW(catcher.thread, WM_QUIT, WPARAM(0), LPARAM(0)) };
    };
    // The press must land on our window; anywhere else it would click an app.
    input::move_and_wait(start.0, start.1, Duration::from_millis(30));
    thread::sleep(Duration::from_millis(50));
    let mut cursor = POINT::default();
    let _ = unsafe { GetCursorPos(&mut cursor) };
    if unsafe { WindowFromPoint(cursor) }.0 as isize != catcher.window {
        log!("drop: the pointer is not over the drop source's window; not dragging");
        quit();
        return DropOutcome::Rejected;
    }

    let deadline = Instant::now() + TIMEOUT;
    let mut is_down = true;
    input::send(&[input::left_button(true)]);
    let release = |is_down: &mut bool| {
        if std::mem::take(is_down) {
            input::send(&[input::left_button(false)]);
        }
    };
    // OLE begins in answer to the press.
    let began = Instant::now();
    while !progress.has_begun.load(Ordering::Relaxed) && began.elapsed() < Duration::from_millis(500) {
        thread::sleep(Duration::from_millis(5));
    }
    if !progress.has_begun.load(Ordering::Relaxed) {
        log!("drop: the drag did not begin");
        release(&mut is_down);
        quit();
        return DropOutcome::Rejected;
    }
    for step in 1..=STEPS {
        if let Ok(result) = outcome.try_recv() {
            release(&mut is_down);
            return result.into_outcome(outcome, progress);
        }
        if Instant::now() >= deadline {
            progress.is_cancelled.store(true, Ordering::Relaxed);
            break;
        }
        let remaining = i64::from(STEPS - step);
        input::send(&[input::move_to(x + (i64::from(side) * remaining / i64::from(STEPS)) as i32, y)]);
        thread::sleep(STEP_INTERVAL);
    }
    thread::sleep(HOVER);
    // The button going up is the drop (or, once cancelled, the end).
    release(&mut is_down);

    // Moves make OLE look again at what has changed until it enters `IDropTarget::Drop`.
    wait_after_release(&progress, outcome, quit, |is_odd| {
        input::send(&[input::move_to(x + i32::from(is_odd), y)]);
    })
}

fn wait_after_release(
    progress: &Arc<Progress>,
    outcome: mpsc::Receiver<DropFinish>,
    quit: impl FnOnce(),
    mut nudge: impl FnMut(bool),
) -> DropOutcome {
    const DROP_HAND_OFF: Duration = Duration::from_secs(2);
    const CANCEL_AFTER: Duration = Duration::from_secs(3);
    const CANCEL_GRACE: Duration = Duration::from_secs(2);

    let mut is_odd = false;
    let hand_off = Instant::now() + DROP_HAND_OFF;
    let give_up = Instant::now() + CANCEL_AFTER;
    loop {
        match outcome.recv_timeout(Duration::from_millis(20)) {
            Ok(finish) => return finish.into_outcome(outcome, progress.clone()),
            Err(RecvTimeoutError::Disconnected) => {
                return if progress.has_begun.load(Ordering::Relaxed) {
                    DropOutcome::Pending(PendingDrop { outcome, progress: progress.clone() })
                } else {
                    DropOutcome::Rejected
                };
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
        if progress.drop_requested.load(Ordering::Relaxed) {
            if Instant::now() >= hand_off {
                return DropOutcome::Pending(PendingDrop { outcome, progress: progress.clone() });
            }
            continue;
        }
        if Instant::now() >= give_up {
            progress.is_cancelled.store(true, Ordering::Relaxed);
        }
        if Instant::now() >= give_up + CANCEL_GRACE {
            log!("drop: the drag did not end after being cancelled");
            quit();
            return DropOutcome::Pending(PendingDrop { outcome, progress: progress.clone() });
        }
        nudge(is_odd);
        is_odd = !is_odd;
    }
}

/// The drag's thread: a window under the pointer's start that begins `DoDragDrop` when the press arrives.
fn drag_thread(
    list: Vec<u8>,
    start: (i32, i32),
    progress: Arc<Progress>,
    ready: mpsc::Sender<Option<Catcher>>,
    finished: mpsc::Sender<DropFinish>,
) {
    let is_ole_ready = unsafe { OleInitialize(None) }.is_ok();
    let window = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_LAYERED.0),
            w!("STATIC"),
            None,
            WINDOW_STYLE(WS_POPUP.0 | SS_NOTIFY),
            start.0 - CATCHER_SIDE / 2,
            start.1 - CATCHER_SIDE / 2,
            CATCHER_SIDE,
            CATCHER_SIDE,
            None,
            None,
            None,
            None,
        )
    };
    let Ok(window) = window else {
        let _ = ready.send(None);
        return;
    };
    unsafe {
        // Nearly transparent but still taking clicks (a fully transparent layered window lets them through).
        let _ = SetLayeredWindowAttributes(window, Default::default(), 2, LWA_ALPHA);
        let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
    }
    let _ = ready.send(Some(Catcher { thread: unsafe { GetCurrentThreadId() }, window: window.0 as isize }));

    let mut finish = DropFinish::Rejected;
    let mut message = MSG::default();
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.as_bool() {
        if message.message == WM_LBUTTONDOWN && message.hwnd == window {
            let data: IDataObject = Files(list.clone()).into();
            let source: IDropSource = Source(progress.clone()).into();
            let mut effect = DROPEFFECT_NONE;
            let result = unsafe { DoDragDrop(&data, &source, DROPEFFECT_COPY, &mut effect) };
            log!("drop: DoDragDrop returned {:#x}, effect {}", result.0, effect.0);
            finish = if result == DRAGDROP_S_DROP && effect == DROPEFFECT_COPY {
                DropFinish::Accepted
            } else {
                DropFinish::Rejected
            };
            break;
        }
        unsafe { DispatchMessageW(&message) };
    }
    unsafe {
        let _ = DestroyWindow(window);
        if is_ole_ready {
            OleUninitialize();
        }
    }
    let _ = finished.send(finish);
}

/// A `DROPFILES` block: the header, then the paths as UTF-16, each ended by a NUL, and one more NUL.
fn hdrop(paths: &[PathBuf], point: (i32, i32)) -> Vec<u8> {
    let header = DROPFILES {
        pFiles: size_of::<DROPFILES>() as u32,
        pt: POINT { x: point.0, y: point.1 },
        fNC: BOOL(0),
        fWide: BOOL(1),
    };
    let mut bytes = Vec::new();
    // SAFETY: `DROPFILES` is plain data.
    bytes.extend_from_slice(unsafe {
        std::slice::from_raw_parts(&header as *const DROPFILES as *const u8, size_of::<DROPFILES>())
    });
    for path in paths {
        use std::os::windows::ffi::OsStrExt;
        for unit in path.as_os_str().encode_wide().chain(std::iter::once(0)) {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
    }
    bytes.extend_from_slice(&0u16.to_le_bytes());
    bytes
}

fn format() -> FORMATETC {
    FORMATETC {
        cfFormat: CF_HDROP.0,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    }
}

/// The files as `CF_HDROP`, the only format.
#[implement(IDataObject)]
struct Files(Vec<u8>);

impl IDataObject_Impl for Files_Impl {
    fn GetData(&self, format_in: *const FORMATETC) -> Result<STGMEDIUM> {
        self.QueryGetData(format_in).ok()?;
        let handle = unsafe {
            let handle = GlobalAlloc(GMEM_MOVEABLE, self.0.len())?;
            let memory = GlobalLock(handle);
            if memory.is_null() {
                return Err(Error::from_thread());
            }
            std::ptr::copy_nonoverlapping(self.0.as_ptr(), memory as *mut u8, self.0.len());
            let _ = GlobalUnlock(handle);
            handle
        };
        Ok(STGMEDIUM { tymed: TYMED_HGLOBAL.0 as u32, u: STGMEDIUM_0 { hGlobal: HGLOBAL(handle.0) }, pUnkForRelease: ManuallyDrop::new(None) })
    }

    fn GetDataHere(&self, _: *const FORMATETC, _: *mut STGMEDIUM) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn QueryGetData(&self, format_in: *const FORMATETC) -> HRESULT {
        let Some(wanted) = (unsafe { format_in.as_ref() }) else { return DV_E_FORMATETC };
        let ours = format();
        if wanted.cfFormat == ours.cfFormat && wanted.dwAspect == ours.dwAspect && wanted.tymed & ours.tymed != 0 {
            S_OK
        } else {
            DV_E_FORMATETC
        }
    }

    fn GetCanonicalFormatEtc(&self, _: *const FORMATETC, format_out: *mut FORMATETC) -> HRESULT {
        if let Some(out) = unsafe { format_out.as_mut() } {
            out.ptd = std::ptr::null_mut();
        }
        DATA_S_SAMEFORMATETC
    }

    fn SetData(&self, _: *const FORMATETC, _: *const STGMEDIUM, _: BOOL) -> Result<()> {
        // Targets may report "performed drop effect" and the like; there is nobody to tell.
        Err(E_NOTIMPL.into())
    }

    fn EnumFormatEtc(&self, direction: u32) -> Result<IEnumFORMATETC> {
        if direction == DATADIR_GET.0 as u32 {
            unsafe { SHCreateStdEnumFmtEtc(&[format()]) }
        } else {
            Err(E_NOTIMPL.into())
        }
    }

    fn DAdvise(&self, _: *const FORMATETC, _: u32, _: Ref<IAdviseSink>) -> Result<u32> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }

    fn DUnadvise(&self, _: u32) -> Result<()> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }

    fn EnumDAdvise(&self) -> Result<IEnumSTATDATA> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }
}

#[implement(IDropSource)]
struct Source(Arc<Progress>);

impl IDropSource_Impl for Source_Impl {
    fn QueryContinueDrag(&self, is_escape_pressed: BOOL, key_state: MODIFIERKEYS_FLAGS) -> HRESULT {
        self.0.has_begun.store(true, Ordering::Relaxed);
        if is_escape_pressed.as_bool() || self.0.is_cancelled.load(Ordering::Relaxed) {
            DRAGDROP_S_CANCEL
        } else if key_state.0 & MK_LBUTTON.0 == 0 {
            self.0.drop_requested.store(true, Ordering::Relaxed);
            DRAGDROP_S_DROP
        } else {
            S_OK
        }
    }

    fn GiveFeedback(&self, _: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropped_drag_hands_off_pending_and_waits_for_delayed_finish() {
        let progress = Arc::new(Progress::default());
        progress.has_begun.store(true, Ordering::Relaxed);
        progress.drop_requested.store(true, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel();
        let mut nudged = false;
        let outcome = wait_after_release(&progress, rx, || panic!("must not quit after drop_requested"), |_| nudged = true);
        assert!(!nudged);
        let pending = match outcome {
            DropOutcome::Pending(pending) => pending,
            DropOutcome::Accepted | DropOutcome::Rejected => panic!("expected pending drop"),
        };
        assert!(!progress.is_cancelled.load(Ordering::Relaxed));
        assert_eq!(pending.wait_timeout(Duration::from_millis(20)), DropFinish::Uncertain);
        tx.send(DropFinish::Accepted).unwrap();
        assert_eq!(pending.wait_timeout(Duration::from_millis(50)), DropFinish::Accepted);
    }

    #[test]
    fn early_disconnect_without_begin_is_rejected_and_with_begin_is_uncertain() {
        let progress = Arc::new(Progress::default());
        let (_tx, rx) = mpsc::channel();
        drop(_tx);
        let pending = PendingDrop { outcome: rx, progress: progress.clone() };
        assert_eq!(pending.wait_timeout(Duration::from_millis(10)), DropFinish::Rejected);

        progress.has_begun.store(true, Ordering::Relaxed);
        let (_tx2, rx2) = mpsc::channel();
        drop(_tx2);
        let pending2 = PendingDrop { outcome: rx2, progress };
        assert_eq!(pending2.wait_timeout(Duration::from_millis(10)), DropFinish::Uncertain);
    }
}

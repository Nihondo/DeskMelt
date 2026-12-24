//! This PC's input method (IMM32) for a viewer window that types with the local input method: what it is composing,
//! what it committed, and where its candidate list goes. The composition is drawn by the overlay at the remote caret
//! (`WM_IME_SETCONTEXT` takes the input method's own composition window away), as the Mac client does with
//! `MarkedTextView`; only committed text goes to the server (`InputEvent.text`).

use dm_client_core::composition::Composition;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::UI::Input::Ime::{
    CANDIDATEFORM, CFS_EXCLUDE, CFS_POINT, COMPOSITIONFORM, CPS_CANCEL, CPS_COMPLETE, GCS_COMPATTR, GCS_COMPSTR, GCS_CURSORPOS,
    GCS_RESULTSTR, HIMC, IME_COMPOSITION_STRING, ISC_SHOWUICOMPOSITIONWINDOW, ImmGetCompositionStringW, ImmGetContext,
    ImmNotifyIME, ImmReleaseContext, ImmSetCandidateWindow, ImmSetCompositionWindow, NI_COMPOSITIONSTR,
};

/// The input context of a window, released when it goes out of scope.
struct Context {
    window: HWND,
    himc: HIMC,
}

impl Context {
    fn of(window: HWND) -> Option<Self> {
        let himc = unsafe { ImmGetContext(window) };
        (!himc.is_invalid()).then_some(Self { window, himc })
    }

    /// One part of the composition: `GCS_*` says which. The length is in bytes.
    fn bytes(&self, part: IME_COMPOSITION_STRING) -> Vec<u8> {
        let length = unsafe { ImmGetCompositionStringW(self.himc, part, None, 0) };
        if length <= 0 {
            return Vec::new();
        }
        let mut buffer = vec![0u8; length as usize];
        let read = unsafe { ImmGetCompositionStringW(self.himc, part, Some(buffer.as_mut_ptr().cast()), length as u32) };
        buffer.truncate(read.max(0) as usize);
        buffer
    }

    fn units(&self, part: IME_COMPOSITION_STRING) -> Vec<u16> {
        let bytes = self.bytes(part);
        let (pairs, _) = bytes.as_chunks::<2>();
        pairs.iter().map(|pair| u16::from_le_bytes(*pair)).collect()
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        unsafe {
            let _ = ImmReleaseContext(self.window, self.himc);
        }
    }
}

/// `WM_IME_SETCONTEXT`'s `lparam` without the input method's own composition window: ours is drawn in the picture.
pub fn without_composition_window(lparam: isize) -> isize {
    (lparam as u32 & !ISC_SHOWUICOMPOSITIONWINDOW) as isize
}

/// The text that was committed (`WM_IME_COMPOSITION` with `GCS_RESULTSTR`).
pub fn result(window: HWND, flags: u32) -> Option<String> {
    if flags & GCS_RESULTSTR.0 == 0 {
        return None;
    }
    let units = Context::of(window)?.units(GCS_RESULTSTR);
    (!units.is_empty()).then(|| String::from_utf16_lossy(&units))
}

/// The text being composed now, or None when there is none.
pub fn composition(window: HWND) -> Option<Composition> {
    let context = Context::of(window)?;
    let units = context.units(GCS_COMPSTR);
    let cursor = unsafe { ImmGetCompositionStringW(context.himc, GCS_CURSORPOS, None, 0) }.max(0) as usize;
    let attributes = context.bytes(GCS_COMPATTR);
    Composition::from_ime(&units, cursor, &attributes)
}

/// Commits what is being composed (the window loses the focus).
pub fn complete(window: HWND) {
    if let Some(context) = Context::of(window) {
        unsafe {
            let _ = ImmNotifyIME(context.himc, NI_COMPOSITIONSTR, CPS_COMPLETE, 0);
        }
    }
}

/// Throws away what is being composed (the mode is turned off).
pub fn cancel(window: HWND) {
    if let Some(context) = Context::of(window) {
        unsafe {
            let _ = ImmNotifyIME(context.himc, NI_COMPOSITIONSTR, CPS_CANCEL, 0);
        }
    }
}

/// Puts the candidate list under the box of the text being composed (client coordinates, physical pixels), without
/// covering it.
pub fn place_candidates(window: HWND, composing_box: RECT) {
    let Some(context) = Context::of(window) else { return };
    let below = POINT { x: composing_box.left, y: composing_box.bottom };
    let candidates = CANDIDATEFORM { dwIndex: 0, dwStyle: CFS_EXCLUDE, ptCurrentPos: below, rcArea: composing_box };
    let composition = COMPOSITIONFORM { dwStyle: CFS_POINT, ptCurrentPos: POINT { x: composing_box.left, y: composing_box.top }, rcArea: composing_box };
    unsafe {
        let _ = ImmSetCandidateWindow(context.himc, &candidates);
        let _ = ImmSetCompositionWindow(context.himc, &composition);
    }
}

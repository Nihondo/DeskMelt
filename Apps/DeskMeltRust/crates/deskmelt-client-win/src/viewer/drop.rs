//! Files dropped on a remote window (Finder's drop on the Mac): accepts both Explorer's `CF_HDROP` and virtual
//! file descriptors (`CFSTR_FILEDESCRIPTORW` + `CFSTR_FILECONTENTS`, e.g. from another DeskMelt remote window or
//! attachments). The files go to the server with the position they were dropped at (`HostConnection::send_files`), which
//! drops them on the remote app under that point or keeps them in its save folder.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::Write;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use windows::Win32::Foundation::{E_FAIL, HWND, HGLOBAL, LPARAM, POINTL, S_FALSE, S_OK, WPARAM};
use windows::Win32::System::Com::Marshal::{CoMarshalInterThreadInterfaceInStream, CoReleaseMarshalData};
use windows::Win32::System::Com::StructuredStorage::CoGetInterfaceAndReleaseStream;
use windows::Win32::System::Com::{
    COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize, DVASPECT_CONTENT, FORMATETC, IDataObject, IStream, TYMED_HGLOBAL,
    TYMED_ISTREAM,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{
    CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE, IDropTarget, IDropTarget_Impl, RegisterDragDrop, ReleaseStgMedium,
    RevokeDragDrop,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{
    CFSTR_FILECONTENTS, CFSTR_FILEDESCRIPTORW, DragQueryFileW, FD_ATTRIBUTES, FILEDESCRIPTORW, HDROP, IDataObjectAsyncCapability,
};
use windows::core::{Interface, PCWSTR, Ref, Result, implement};

const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
const STREAM_CHUNK_BYTES: usize = 64 * 1024;
static NEXT_STAGING_BATCH: AtomicU64 = AtomicU64::new(1);

#[implement(IDropTarget)]
struct Target {
    window: HWND,
    has_files: AtomicBool,
}

/// Makes the window take dropped files.
pub fn register(window: HWND) {
    let target: IDropTarget = Target { window, has_files: AtomicBool::new(false) }.into();
    if let Err(error) = unsafe { RegisterDragDrop(window, &target) } {
        dm_win::log!("cannot register the drop target: {error}");
    }
}

pub fn revoke(window: HWND) {
    unsafe {
        let _ = RevokeDragDrop(window);
    }
}

fn outgoing_staging_folder() -> PathBuf {
    crate::store::local().join("OutgoingStaging")
}

/// Removes staged virtual drops left by previous runs or completed shutdowns.
pub fn clean_stale() {
    let _ = fs::remove_dir_all(outgoing_staging_folder());
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(&self, data: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, _: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        let is_self_drag = super::lookup(self.window).is_some_and(|viewer| viewer.is_dragging_out());
        let has_files = !is_self_drag && data.as_ref().is_some_and(accepts_data);
        self.has_files.store(has_files, Ordering::Relaxed);
        unsafe { *effect = if has_files { DROPEFFECT_COPY } else { DROPEFFECT_NONE } };
        Ok(())
    }

    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, _: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        unsafe { *effect = if self.has_files.load(Ordering::Relaxed) { DROPEFFECT_COPY } else { DROPEFFECT_NONE } };
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        Ok(())
    }

    fn Drop(&self, data: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, point: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        let Some(viewer) = super::lookup(self.window) else {
            unsafe { *effect = DROPEFFECT_NONE };
            return Ok(());
        };
        if viewer.is_dragging_out() {
            unsafe { *effect = DROPEFFECT_NONE };
            return Ok(());
        }
        let Some(data) = data.as_ref() else {
            unsafe { *effect = DROPEFFECT_NONE };
            return Ok(());
        };
        let mut paths = paths_of_hdrop(data);
        // Virtual files are read stream by stream from the source, which may be slow (W-76): when the source can wait,
        // a worker thread does it and this call returns at once; the files reach the window with `WM_FILES_STAGED`.
        if paths.is_empty() && start_async_staging(data, self.window, point.x, point.y) {
            unsafe { *effect = DROPEFFECT_COPY };
            return Ok(());
        }
        if paths.is_empty() {
            paths = stage_virtual_files(data);
        }
        unsafe { *effect = if paths.is_empty() { DROPEFFECT_NONE } else { DROPEFFECT_COPY } };
        if !paths.is_empty() {
            viewer.on_files_dropped(paths, point.x, point.y);
        }
        Ok(())
    }
}

fn format_hdrop() -> FORMATETC {
    FORMATETC { cfFormat: CF_HDROP.0, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 }
}

fn register_format(name: PCWSTR) -> u16 {
    unsafe { RegisterClipboardFormatW(name) as u16 }
}

fn format_descriptor() -> FORMATETC {
    FORMATETC {
        cfFormat: register_format(CFSTR_FILEDESCRIPTORW),
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    }
}

fn format_contents(index: i32) -> FORMATETC {
    FORMATETC {
        cfFormat: register_format(CFSTR_FILECONTENTS),
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: index,
        tymed: (TYMED_ISTREAM.0 | TYMED_HGLOBAL.0) as u32,
    }
}

fn accepts_data(data: &IDataObject) -> bool {
    unsafe { data.QueryGetData(&format_hdrop()).is_ok() || data.QueryGetData(&format_descriptor()).is_ok() }
}

/// Virtual files that a worker thread has staged for a window: where they were dropped and what is to be sent.
struct Staged {
    window: isize,
    paths: Vec<PathBuf>,
    x: i32,
    y: i32,
}

static STAGED: Mutex<Vec<Staged>> = Mutex::new(Vec::new());

/// Takes the files staged for `window` (the handler of `WM_FILES_STAGED`): `(paths, x, y)` of each drop.
pub fn take_staged(window: HWND) -> Vec<(Vec<PathBuf>, i32, i32)> {
    let mut staged = STAGED.lock().expect("staged drops");
    let (mine, others): (Vec<Staged>, Vec<Staged>) = std::mem::take(&mut *staged).into_iter().partition(|batch| batch.window == window.0 as isize);
    *staged = others;
    mine.into_iter().map(|batch| (batch.paths, batch.x, batch.y)).collect()
}

/// An interface pointer that is handed to another thread through `CoMarshalInterThreadInterfaceInStream`, which is what
/// that function is for: the stream is not an apartment-bound pointer but its marshaled form.
struct Marshaled(Option<IStream>);

// SAFETY: see above; the stream is used by exactly one thread after the hand-over.
unsafe impl Send for Marshaled {}

impl Marshaled {
    /// Hands the stream over to `CoGetInterfaceAndReleaseStream`, which releases it itself.
    fn take(&mut self) -> Option<IStream> {
        self.0.take()
    }
}

impl Drop for Marshaled {
    /// A stream nobody unmarshaled (the worker could not be started) still holds the marshaled data object: that is
    /// released first, then the stream itself.
    fn drop(&mut self) {
        if let Some(stream) = self.0.take() {
            let _ = unsafe { CoReleaseMarshalData(&stream) };
        }
    }
}

/// If the source of the drop can be waited for (`IDataObjectAsyncCapability`, as Explorer and mail clients are), moves
/// the reading of its virtual files to a worker thread and returns true. The source is told when the worker is done
/// (`EndOperation`), and until then keeps its data valid. Returns false, with nothing started, when it cannot: the
/// caller then reads the files here, while `Drop` is still running.
fn start_async_staging(data: &IDataObject, window: HWND, x: i32, y: i32) -> bool {
    let Ok(capability) = data.cast::<IDataObjectAsyncCapability>() else { return false };
    if !unsafe { capability.GetAsyncMode() }.is_ok_and(|mode| mode.as_bool()) {
        return false;
    }
    if unsafe { capability.StartOperation(None) }.is_err() {
        return false;
    }
    let stream = match unsafe { CoMarshalInterThreadInterfaceInStream(&IDataObject::IID, data) } {
        Ok(stream) => Marshaled(Some(stream)),
        Err(error) => {
            dm_win::log!("drop: cannot hand the data object to a worker thread: {error}");
            let _ = unsafe { capability.EndOperation(S_OK, None, DROPEFFECT_NONE.0) };
            return false;
        }
    };
    let window = window.0 as isize;
    let started = std::thread::Builder::new().name("drop-staging".into()).spawn(move || stage_on_worker(stream, window, x, y));
    if started.is_err() {
        // The stream is gone with the closure; the source is released and the files are read here.
        let _ = unsafe { capability.EndOperation(S_OK, None, DROPEFFECT_NONE.0) };
        return false;
    }
    true
}

/// The worker of [`start_async_staging`]: reads the virtual files through the marshaled data object, hands them to the
/// window, and releases the source.
fn stage_on_worker(mut stream: Marshaled, window: isize, x: i32, y: i32) {
    let initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let data = stream.take().map(|stream| {
        let data = unsafe { CoGetInterfaceAndReleaseStream::<_, IDataObject>(&stream) };
        // The API released the stream, success or not; the wrapper's own release would be a second one.
        std::mem::forget(stream);
        data
    });
    if let Some(Ok(data)) = data {
        let paths = stage_virtual_files(&data);
        let is_staged = !paths.is_empty();
        if is_staged {
            STAGED.lock().expect("staged drops").push(Staged { window, paths, x, y });
            let posted = unsafe { PostMessageW(Some(HWND(window as *mut std::ffi::c_void)), super::WM_FILES_STAGED, WPARAM(0), LPARAM(0)) };
            if posted.is_err() {
                dm_win::log!("drop: the window is gone, the staged files are dropped");
                drop(take_staged(HWND(window as *mut std::ffi::c_void)));
            }
        }
        if let Ok(capability) = data.cast::<IDataObjectAsyncCapability>() {
            let result = if is_staged { S_OK } else { E_FAIL };
            let effect = if is_staged { DROPEFFECT_COPY } else { DROPEFFECT_NONE };
            let _ = unsafe { capability.EndOperation(result, None, effect.0) };
        }
    } else {
        dm_win::log!("drop: the worker thread cannot reach the data object");
    }
    if initialized {
        unsafe { CoUninitialize() };
    }
}

/// The files of a data object, from `CF_HDROP`.
fn paths_of_hdrop(data: &IDataObject) -> Vec<PathBuf> {
    let Ok(mut medium) = (unsafe { data.GetData(&format_hdrop()) }) else { return Vec::new() };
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

fn sanitize_descriptor_path(raw_utf16: &[u16]) -> Option<Vec<String>> {
    let len = raw_utf16.iter().position(|&unit| unit == 0).unwrap_or(raw_utf16.len());
    let raw = String::from_utf16_lossy(&raw_utf16[..len]);
    let normalized = raw.replace('\\', "/");
    let parts = dm_core::transfer::components(&normalized)?;
    Some(parts.into_iter().map(|part| dm_core::transfer::windows_component(&part)).collect())
}

fn read_descriptors(data: &IDataObject) -> Vec<(Vec<String>, bool)> {
    let Ok(mut medium) = (unsafe { data.GetData(&format_descriptor()) }) else { return Vec::new() };
    let mut items = Vec::new();
    unsafe {
        let global = HGLOBAL(medium.u.hGlobal.0);
        let size = GlobalSize(global);
        let pointer = GlobalLock(global);
        if !pointer.is_null() && size >= 4 {
            let count = std::ptr::read_unaligned(pointer.cast::<u32>()) as usize;
            let entry_size = std::mem::size_of::<FILEDESCRIPTORW>();
            if let Some(needed) = count.checked_mul(entry_size).and_then(|n| n.checked_add(4))
                && size >= needed
            {
                let first = pointer.cast::<u8>().add(4).cast::<FILEDESCRIPTORW>();
                for index in 0..count {
                    let descriptor = std::ptr::read_unaligned(first.add(index));
                    let file_name = descriptor.cFileName;
                    let Some(parts) = sanitize_descriptor_path(&file_name) else {
                        items.clear();
                        break;
                    };
                    let is_dir = (descriptor.dwFlags & FD_ATTRIBUTES.0 as u32) != 0
                        && (descriptor.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) != 0;
                    items.push((parts, is_dir));
                }
            }
        }
        if !pointer.is_null() {
            let _ = GlobalUnlock(global);
        }
        ReleaseStgMedium(&mut medium);
    }
    items
}

fn write_virtual_contents(data: &IDataObject, index: usize, destination: &Path) -> std::io::Result<()> {
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)?;
    }
    let Ok(mut medium) = (unsafe { data.GetData(&format_contents(index as i32)) }) else {
        return Err(std::io::Error::other("missing CFSTR_FILECONTENTS"));
    };
    let result = write_medium_to_file(&medium, destination);
    unsafe { ReleaseStgMedium(&mut medium) };
    result
}

fn write_medium_to_file(medium: &windows::Win32::System::Com::STGMEDIUM, destination: &Path) -> std::io::Result<()> {
    let mut file = File::create(destination)?;
    if medium.tymed == TYMED_ISTREAM.0 as u32 {
        let stream = unsafe { &*medium.u.pstm }.as_ref().ok_or_else(|| std::io::Error::other("null IStream"))?;
        let mut buffer = vec![0u8; STREAM_CHUNK_BYTES];
        loop {
            let mut read = 0u32;
            let status = unsafe { stream.Read(buffer.as_mut_ptr().cast(), buffer.len() as u32, Some(&mut read)) };
            if status != S_OK && status != S_FALSE {
                return Err(std::io::Error::other(format!("IStream::Read failed: {status:?}")));
            }
            if read > 0 {
                file.write_all(&buffer[..read as usize])?;
            }
            if status == S_FALSE || read == 0 {
                break;
            }
        }
        return Ok(());
    }
    if medium.tymed == TYMED_HGLOBAL.0 as u32 {
        let global = unsafe { HGLOBAL(medium.u.hGlobal.0) };
        let size = unsafe { GlobalSize(global) };
        if size > 0 {
            let pointer = unsafe { GlobalLock(global) };
            if pointer.is_null() {
                return Err(std::io::Error::other("GlobalLock failed"));
            }
            let slice = unsafe { std::slice::from_raw_parts(pointer.cast::<u8>(), size) };
            let write_result = file.write_all(slice);
            unsafe {
                let _ = GlobalUnlock(global);
            }
            write_result?;
        }
        return Ok(());
    }
    Err(std::io::Error::other("unsupported TYMED for CFSTR_FILECONTENTS"))
}

fn stage_virtual_files(data: &IDataObject) -> Vec<PathBuf> {
    let items = read_descriptors(data);
    if items.is_empty() {
        return Vec::new();
    }
    let batch = NEXT_STAGING_BATCH.fetch_add(1, Ordering::Relaxed);
    let root = outgoing_staging_folder().join(format!("{}-{batch}", std::process::id()));
    if fs::create_dir_all(&root).is_err() {
        return Vec::new();
    }
    let mut top_levels = Vec::new();
    let mut seen = HashSet::new();
    for (index, (parts, is_dir)) in items.iter().enumerate() {
        if seen.insert(parts[0].clone()) {
            top_levels.push(root.join(&parts[0]));
        }
        let dest = parts.iter().fold(root.clone(), |acc, part| acc.join(part));
        let outcome = if *is_dir { fs::create_dir_all(&dest) } else { write_virtual_contents(data, index, &dest) };
        if let Err(error) = outcome {
            dm_win::log!("cannot stage virtual dropped file {}: {error}", dest.display());
            let _ = fs::remove_dir_all(&root);
            return Vec::new();
        }
    }
    top_levels
}

#[cfg(test)]
mod tests {
    use super::sanitize_descriptor_path;

    #[test]
    fn virtual_descriptor_paths_reject_escape_and_preserve_safe_hierarchy() {
        let to_utf16 = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
        assert_eq!(sanitize_descriptor_path(&to_utf16(r"folder\note.txt")), Some(vec!["folder".into(), "note.txt".into()]));
        assert_eq!(sanitize_descriptor_path(&to_utf16(r"..\secret.txt")), None);
        assert_eq!(sanitize_descriptor_path(&to_utf16(r"\Windows\win.ini")), None);
        assert_eq!(sanitize_descriptor_path(&to_utf16("")), None);
    }
}

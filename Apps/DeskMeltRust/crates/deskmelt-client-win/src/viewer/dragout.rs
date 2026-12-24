//! Pulling files out of a remote window (the Mac client's `DragOutSession`). When the server says the remote drag holds
//! files, the rest of the user's press becomes a local OLE drag of virtual files: `FileGroupDescriptorW` lists the
//! items (folders and files, with their relative paths) and `FileContents` gives each file as a stream. Nothing is
//! copied until the drop target asks for the first file's contents; only then does the client ask the server to send the
//! files (`requestDragOut`), and the stream is opened once they have arrived (`dm_client_core::dragout`). A drag that ends
//! without a drop tells the server to cancel the remote one (`endDragOut`).
//!
//! `DoDragDrop` runs the message loop of the thread, so the drag is started from a message of its own, not from inside
//! the handling of a driver event.
//!
//! The data object offers `IDataObjectAsyncCapability` (W-76): without it Explorer reads the contents inside its `Drop`,
//! so `DoDragDrop` (and its hold on the mouse) lasted until the files had come from the server, and no window of the
//! client could be clicked or moved meanwhile. With it the drop returns at once and Explorer reads on a thread of its
//! own; the wait for the files then runs as an ordinary incoming call that pumps messages.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use dm_client_core::dragout::{ARRIVAL_TIMEOUT, Arrival, DescriptorEntry as Entry};
use dm_client_core::driver::Handle;
use dm_protocol::{ControlMessage, FileItem};
use windows::Win32::Foundation::{
    DATA_S_SAMEFORMATETC, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, DV_E_FORMATETC, DV_E_LINDEX,
    DV_E_TYMED, E_NOTIMPL, E_OUTOFMEMORY, HGLOBAL, OLE_E_ADVISENOTSUPPORTED, S_OK,
};
use windows::Win32::System::Com::{
    DVASPECT_CONTENT, FORMATETC, IAdviseSink, IBindCtx, IDataObject, IDataObject_Impl, IEnumFORMATETC, IEnumSTATDATA, STGM_READ,
    STGM_SHARE_DENY_WRITE, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL, TYMED_ISTREAM,
};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::{DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE, DoDragDrop, IDropSource, IDropSource_Impl};
use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::{
    CFSTR_FILECONTENTS, CFSTR_FILEDESCRIPTORW, FD_ATTRIBUTES, FD_FILESIZE, FD_PROGRESSUI, FILEDESCRIPTORW, IDataObjectAsyncCapability,
    IDataObjectAsyncCapability_Impl, SHCreateStdEnumFmtEtc, SHCreateStreamOnFileEx,
};
use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, PostQuitMessage, TranslateMessage, WM_QUIT};
use windows::core::{BOOL, HRESULT, Ref, Result, implement};

const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;

/// Dispatches the messages waiting for this thread. Returns false once `WM_QUIT` was seen (it is posted again for the
/// loop that owns it), so the wait for the files gives up and the client can shut down.
fn pump_messages() -> bool {
    let mut message = MSG::default();
    while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
        if message.message == WM_QUIT {
            unsafe { PostQuitMessage(message.wParam.0 as i32) };
            return false;
        }
        unsafe {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    true
}

#[implement(IDataObject, IDataObjectAsyncCapability)]
struct Files {
    connection: u32,
    drag_id: u32,
    handle: Handle,
    arrival: Arc<Arrival>,
    /// `requestDragOut` has been sent.
    has_requested: Arc<AtomicBool>,
    /// The item index of the offer for each descriptor, and the descriptors.
    entries: Vec<(usize, Entry)>,
    descriptor_format: u16,
    contents_format: u16,
    /// The drop target may read the contents after the drop (`SetAsyncMode`; on by default, the reason for offering it).
    is_async: AtomicBool,
    /// Between the target's `StartOperation` and `EndOperation`.
    is_in_operation: Arc<AtomicBool>,
}

impl Files {
    fn request(&self) {
        if !self.has_requested.swap(true, Ordering::SeqCst) {
            dm_win::log!("connection {}: drag {} dropped, asking for its files", self.connection, self.drag_id);
            self.handle.send_control(ControlMessage::RequestDragOut { drag_id: self.drag_id });
        }
    }

    /// `FileGroupDescriptorW` for the entries.
    fn descriptor(&self) -> Result<STGMEDIUM> {
        let count = self.entries.len();
        let size = 4 + count * std::mem::size_of::<FILEDESCRIPTORW>();
        unsafe {
            let global = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, size)?;
            let memory = GlobalLock(global);
            if memory.is_null() {
                return Err(E_OUTOFMEMORY.into());
            }
            std::ptr::write_unaligned(memory.cast::<u32>(), count as u32);
            let first = memory.cast::<u8>().add(4).cast::<FILEDESCRIPTORW>();
            for (position, (_, entry)) in self.entries.iter().enumerate() {
                // The structure is packed: the name is built apart and copied in.
                let mut name = [0u16; 260];
                for (slot, unit) in name.iter_mut().zip(entry.name.encode_utf16().take(259)) {
                    *slot = unit;
                }
                let descriptor = FILEDESCRIPTORW {
                    dwFlags: (FD_ATTRIBUTES.0 | FD_FILESIZE.0 | FD_PROGRESSUI.0) as u32,
                    dwFileAttributes: if entry.is_directory { FILE_ATTRIBUTE_DIRECTORY } else { FILE_ATTRIBUTE_NORMAL },
                    nFileSizeHigh: (entry.size >> 32) as u32,
                    nFileSizeLow: entry.size as u32,
                    cFileName: name,
                    ..FILEDESCRIPTORW::default()
                };
                std::ptr::write_unaligned(first.add(position), descriptor);
            }
            let _ = GlobalUnlock(global);
            Ok(STGMEDIUM { tymed: TYMED_HGLOBAL.0 as u32, u: STGMEDIUM_0 { hGlobal: HGLOBAL(global.0) }, pUnkForRelease: std::mem::ManuallyDrop::new(None) })
        }
    }

    /// `FileContents` of descriptor `index`: waits for the files to arrive, then streams the file.
    fn contents(&self, index: i32) -> Result<STGMEDIUM> {
        let Some((item_index, entry)) = usize::try_from(index).ok().and_then(|index| self.entries.get(index)) else {
            return Err(DV_E_LINDEX.into());
        };
        if entry.is_directory {
            return Err(DV_E_FORMATETC.into());
        }
        self.request();
        // W-76: this call arrives on the UI thread (the data object lives in its apartment), so the wait pumps messages
        // instead of freezing every window of the client for up to `ARRIVAL_TIMEOUT`.
        let paths = self.arrival.wait_pumping(ARRIVAL_TIMEOUT, pump_messages).map_err(|reason| {
            dm_win::log!("connection {}: drag {}: {reason}", self.connection, self.drag_id);
            windows::core::Error::from(E_NOTIMPL)
        })?;
        let path = paths.get(*item_index).ok_or_else(|| windows::core::Error::from(DV_E_LINDEX))?;
        let wide = windows::core::HSTRING::from(path.as_os_str());
        let stream = unsafe { SHCreateStreamOnFileEx(&wide, STGM_READ.0 | STGM_SHARE_DENY_WRITE.0, 0, false, None)? };
        Ok(STGMEDIUM { tymed: TYMED_ISTREAM.0 as u32, u: STGMEDIUM_0 { pstm: std::mem::ManuallyDrop::new(Some(stream)) }, pUnkForRelease: std::mem::ManuallyDrop::new(None) })
    }

    fn formats(&self) -> [FORMATETC; 2] {
        let format = |cf_format, tymed: i32, lindex| FORMATETC {
            cfFormat: cf_format,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex,
            tymed: tymed as u32,
        };
        [format(self.descriptor_format, TYMED_HGLOBAL.0, -1), format(self.contents_format, TYMED_ISTREAM.0, 0)]
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        dm_client_core::dragout::forget(self.connection, self.drag_id);
    }
}

impl IDataObject_Impl for Files_Impl {
    fn GetData(&self, format: *const FORMATETC) -> Result<STGMEDIUM> {
        let format = unsafe { &*format };
        dm_win::log!("drag {}: GetData format {} index {} tymed {}", self.drag_id, format.cfFormat, format.lindex, format.tymed);
        if format.dwAspect != DVASPECT_CONTENT.0 {
            return Err(DV_E_FORMATETC.into());
        }
        if format.cfFormat == self.descriptor_format {
            if format.tymed & TYMED_HGLOBAL.0 as u32 == 0 {
                return Err(DV_E_TYMED.into());
            }
            self.descriptor()
        } else if format.cfFormat == self.contents_format {
            if format.tymed & TYMED_ISTREAM.0 as u32 == 0 {
                return Err(DV_E_TYMED.into());
            }
            self.contents(format.lindex)
        } else {
            Err(DV_E_FORMATETC.into())
        }
    }

    fn GetDataHere(&self, _: *const FORMATETC, _: *mut STGMEDIUM) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn QueryGetData(&self, format: *const FORMATETC) -> HRESULT {
        let format = unsafe { &*format };
        dm_win::log!("drag {}: QueryGetData format {} index {} tymed {}", self.drag_id, format.cfFormat, format.lindex, format.tymed);
        if format.dwAspect != DVASPECT_CONTENT.0 {
            return DV_E_FORMATETC;
        }
        let wanted = if format.cfFormat == self.descriptor_format {
            TYMED_HGLOBAL.0
        } else if format.cfFormat == self.contents_format {
            TYMED_ISTREAM.0
        } else {
            return DV_E_FORMATETC;
        };
        if format.tymed & wanted as u32 != 0 { S_OK } else { DV_E_TYMED }
    }

    fn GetCanonicalFormatEtc(&self, _: *const FORMATETC, out: *mut FORMATETC) -> HRESULT {
        unsafe { (*out).ptd = std::ptr::null_mut() };
        DATA_S_SAMEFORMATETC
    }

    fn SetData(&self, _: *const FORMATETC, _: *const STGMEDIUM, _: BOOL) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn EnumFormatEtc(&self, direction: u32) -> Result<IEnumFORMATETC> {
        // DATADIR_GET = 1
        if direction != 1 {
            return Err(E_NOTIMPL.into());
        }
        unsafe { SHCreateStdEnumFmtEtc(&self.formats()) }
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

impl IDataObjectAsyncCapability_Impl for Files_Impl {
    fn SetAsyncMode(&self, is_async: BOOL) -> Result<()> {
        self.is_async.store(is_async.as_bool(), Ordering::SeqCst);
        Ok(())
    }

    fn GetAsyncMode(&self) -> Result<BOOL> {
        Ok(self.is_async.load(Ordering::SeqCst).into())
    }

    fn StartOperation(&self, _: Ref<IBindCtx>) -> Result<()> {
        dm_win::log!("connection {}: drag {}: the drop target reads the files on its own", self.connection, self.drag_id);
        self.is_in_operation.store(true, Ordering::SeqCst);
        Ok(())
    }

    fn InOperation(&self) -> Result<BOOL> {
        Ok(self.is_in_operation.load(Ordering::SeqCst).into())
    }

    fn EndOperation(&self, result: HRESULT, _: Ref<IBindCtx>, effects: u32) -> Result<()> {
        dm_win::log!("connection {}: drag {}: the drop target finished: {result:?}, effect {effects}", self.connection, self.drag_id);
        self.is_in_operation.store(false, Ordering::SeqCst);
        Ok(())
    }
}

#[implement(IDropSource)]
struct Source;

impl IDropSource_Impl for Source_Impl {
    fn QueryContinueDrag(&self, escape_pressed: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
        if escape_pressed.as_bool() {
            DRAGDROP_S_CANCEL
        } else if keys.0 & MK_LBUTTON.0 == 0 {
            DRAGDROP_S_DROP
        } else {
            S_OK
        }
    }

    fn GiveFeedback(&self, _: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

/// Runs the local drag of the files the remote drag holds, until it ends. Returns true when it was dropped on something
/// that takes files (its contents are asked for during or after the drop, from the data object), false when it ended
/// without one (the caller tells the server).
pub fn run(connection: u32, drag_id: u32, items: &[FileItem], handle: Handle) -> bool {
    let entries = match dm_client_core::dragout::descriptor_entries(items) {
        Ok(entries) if !entries.is_empty() => entries,
        Ok(_) => return false,
        Err(reason) => {
            // Not some of the files and silence about the others: the drag does not start.
            dm_win::log!("connection {connection}: drag {drag_id} cannot be pulled out: {reason}");
            return false;
        }
    };
    let register = |name| unsafe { RegisterClipboardFormatW(name) } as u16;
    let has_requested = Arc::new(AtomicBool::new(false));
    let is_in_operation = Arc::new(AtomicBool::new(false));
    let files = Files {
        connection,
        drag_id,
        handle: handle.clone(),
        arrival: dm_client_core::dragout::register(connection, drag_id),
        has_requested: has_requested.clone(),
        entries,
        descriptor_format: register(CFSTR_FILEDESCRIPTORW),
        contents_format: register(CFSTR_FILECONTENTS),
        is_async: AtomicBool::new(true),
        is_in_operation: is_in_operation.clone(),
    };
    dm_win::log!("connection {connection}: drag {drag_id} starts with {} entries", files.entries.len());
    let data: IDataObject = files.into();
    let source: IDropSource = Source.into();
    let mut effect = DROPEFFECT_NONE;
    let result = unsafe { DoDragDrop(&data, &source, DROPEFFECT_COPY, &mut effect) };
    // A target that reads the files on its own (`StartOperation`) may answer the drop with no effect and report the
    // outcome later with `EndOperation`: that is a drop too, and the server must keep the drag for its requests.
    let is_dropped = is_in_operation.load(Ordering::SeqCst) || (result == DRAGDROP_S_DROP && effect != DROPEFFECT_NONE);
    dm_win::log!("connection {connection}: the drag {drag_id} ended: {result:?}, effect {}", effect.0);
    // Dropped, but the target never asked for a file (a folder with nothing in it has none to ask for): the server still
    // holds the remote button over its catcher, and must be told to let go.
    if is_dropped && !has_requested.swap(true, Ordering::SeqCst) {
        dm_win::log!("connection {connection}: drag {drag_id} dropped without a request for a file, asking for its files");
        handle.send_control(ControlMessage::RequestDragOut { drag_id });
    }
    is_dropped
}

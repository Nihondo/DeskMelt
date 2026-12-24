//! Reading and writing the Windows clipboard, shared by the server (`deskmelt-server-win`'s `win::clipboard`, which also
//! watches for changes and filters its own echo) and the client (`deskmelt-client-win`'s `clipboard`, which sends when a
//! remote window comes to the front). The format conversions are `dm_core::clipboard`; this is only the Win32 part.
//!
//! Nothing is logged here: each app has its own log (the server's is searched by `requestLogs`), so the results say
//! what happened. Writing a TIFF-only image uses the imaging component (WIC), so the calling thread must have COM
//! initialized (the client's UI thread, the server's clipboard thread).

use std::thread;
use std::time::Duration;

use dm_core::clipboard;
use dm_protocol::{ClipboardContent, ClipboardRepresentation};
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppRGBA, IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom,
    WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW,
    SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
use windows::core::HSTRING;

const CF_UNICODETEXT: u32 = 13;
const CF_DIB: u32 = 8;
const CF_DIBV5: u32 = 17;

/// What `write` did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Written {
    /// The contents are on the clipboard.
    Done,
    /// Another app held the clipboard through every retry; nothing was written.
    Busy,
    /// Written, but an image the sender held only as TIFF could not be converted (left out).
    TiffNotConverted,
    /// Nothing Windows can take was in the contents (or the only image was a TIFF that could not be converted): the
    /// clipboard was left as it was, so what was copied here since is still to be sent (review R13, 2026-12-03).
    Nothing,
}

/// The clipboard opened for `owner`, closed again when dropped.
struct Open;

impl Open {
    /// Another app may hold the clipboard for a moment: up to 10 tries, 10 ms apart.
    fn new(owner: HWND) -> Option<Self> {
        for _ in 0..10 {
            if unsafe { OpenClipboard(Some(owner)) }.is_ok() {
                return Some(Self);
            }
            thread::sleep(Duration::from_millis(10));
        }
        None
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        let _ = unsafe { CloseClipboard() };
    }
}

fn format(name: &str) -> u32 {
    unsafe { RegisterClipboardFormatW(&HSTRING::from(name)) }
}

fn read_bytes(format: u32) -> Option<Vec<u8>> {
    if unsafe { IsClipboardFormatAvailable(format) }.is_err() {
        return None;
    }
    let handle = unsafe { GetClipboardData(format) }.ok()?;
    let memory = HGLOBAL(handle.0);
    let size = unsafe { GlobalSize(memory) };
    let pointer = unsafe { GlobalLock(memory) } as *const u8;
    if pointer.is_null() {
        return None;
    }
    let bytes = unsafe { std::slice::from_raw_parts(pointer, size) }.to_vec();
    let _ = unsafe { GlobalUnlock(memory) };
    Some(bytes)
}

/// The first text, RTF and image on the clipboard, within the protocol's limit; None when it is empty, busy, or marked
/// as not to leave the computer (password managers).
pub fn read(owner: HWND) -> Option<ClipboardContent> {
    let _open = Open::new(owner)?;
    // Password managers mark what must not leave the computer (`org.nspasteboard.ConcealedType` on the Mac).
    if unsafe { IsClipboardFormatAvailable(format("ExcludeClipboardContentFromMonitorProcessing")) }.is_ok() {
        return None;
    }
    if let Some(value) = read_bytes(format("CanIncludeInClipboardHistory"))
        && value.first() == Some(&0)
    {
        return None;
    }
    let mut representations = Vec::new();
    if let Some(units) = read_bytes(CF_UNICODETEXT) {
        let units: Vec<u16> = units.as_chunks::<2>().0.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
        let length = units.iter().position(|&unit| unit == 0).unwrap_or(units.len());
        let text = clipboard::text_from_windows(&String::from_utf16_lossy(&units[..length]));
        representations.push(ClipboardRepresentation { uti: clipboard::TEXT.into(), data: text.into_bytes() });
    }
    if let Some(mut rtf) = read_bytes(format("Rich Text Format")) {
        while rtf.last() == Some(&0) {
            rtf.pop();
        }
        representations.push(ClipboardRepresentation { uti: clipboard::RTF.into(), data: rtf });
    }
    let image = read_bytes(format("PNG"))
        .or_else(|| read_bytes(CF_DIBV5).or_else(|| read_bytes(CF_DIB)).and_then(|dib| clipboard::png_from_dib(&dib)));
    if let Some(png) = image {
        representations.push(ClipboardRepresentation { uti: clipboard::PNG.into(), data: png });
    }
    // Within the protocol's limit; images go first.
    while representations.iter().map(|representation| representation.data.len()).sum::<usize>() > ClipboardContent::MAX_BYTES {
        representations.pop();
    }
    (!representations.is_empty()).then_some(ClipboardContent { representations })
}

/// Puts `bytes` on the opened clipboard. The memory belongs to Windows once `SetClipboardData` took it; otherwise it is
/// freed here.
fn put(format: u32, bytes: &[u8]) -> bool {
    // Zeroed: an empty item still takes one byte, which must not be left as whatever the memory held.
    let Ok(memory) = (unsafe { GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, bytes.len().max(1)) }) else { return false };
    let pointer = unsafe { GlobalLock(memory) } as *mut u8;
    if pointer.is_null() {
        let _ = unsafe { GlobalFree(Some(memory)) };
        return false;
    }
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), pointer, bytes.len()) };
    let _ = unsafe { GlobalUnlock(memory) };
    if unsafe { SetClipboardData(format, Some(HANDLE(memory.0))) }.is_err() {
        let _ = unsafe { GlobalFree(Some(memory)) };
        return false;
    }
    true
}

fn put_text(text: &str) -> bool {
    put(CF_UNICODETEXT, &utf16_text(text))
}

fn utf16_text(text: &str) -> Vec<u8> {
    text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

/// The image as `PNG` and, for the apps that read nothing else, as a DIB.
fn png_items(png: Vec<u8>) -> Vec<(u32, Vec<u8>)> {
    let dib = clipboard::dib_from_png(&png);
    let mut items = vec![(format("PNG"), png)];
    if let Some(dib) = dib {
        items.push((CF_DIB, dib));
    }
    items
}

/// Replaces the clipboard with another computer's contents: text, RTF, PNG (also as a DIB), and an image the Mac holds
/// only as TIFF (W-76: Windows has no TIFF format, so it is converted to PNG and DIB).
///
/// Everything is made before the clipboard is opened (review R8, 2026-11-30): the conversions take time while the clipboard
/// is held for every app, and a TIFF that cannot be converted must not leave the clipboard emptied. When nothing can be
/// written at all, the clipboard is not touched.
pub fn write(owner: HWND, content: &ClipboardContent) -> Written {
    let mut items: Vec<(u32, Vec<u8>)> = Vec::new();
    for representation in &content.representations {
        match representation.uti.as_str() {
            clipboard::TEXT => {
                items.push((CF_UNICODETEXT, utf16_text(&clipboard::text_for_windows(&String::from_utf8_lossy(&representation.data)))));
            }
            clipboard::RTF => items.push((format("Rich Text Format"), representation.data.clone())),
            clipboard::PNG => items.extend(png_items(representation.data.clone())),
            _ => {}
        }
    }
    let mut tiff_failed = false;
    if let Some(tiff) = clipboard::tiff_to_convert(content) {
        match png_from_tiff(tiff) {
            Some(png) => items.extend(png_items(png)),
            None => tiff_failed = true,
        }
    }
    if items.is_empty() {
        return Written::Nothing;
    }
    let Some(_open) = Open::new(owner) else { return Written::Busy };
    let _ = unsafe { EmptyClipboard() };
    for (format, bytes) in &items {
        put(*format, bytes);
    }
    if tiff_failed { Written::TiffNotConverted } else { Written::Done }
}

/// Puts plain text on the clipboard (copy buttons). False when the clipboard stayed busy or the text was not taken.
pub fn set_text(owner: HWND, text: &str) -> bool {
    let Some(_open) = Open::new(owner) else { return false };
    let _ = unsafe { EmptyClipboard() };
    put_text(text)
}

/// Decodes a TIFF (the first frame) with the imaging component of Windows and encodes it as PNG.
fn png_from_tiff(tiff: &[u8]) -> Option<Vec<u8>> {
    unsafe {
        let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let stream = factory.CreateStream().ok()?;
        stream.InitializeFromMemory(tiff).ok()?;
        let decoder = factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand).ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let converter = factory.CreateFormatConverter().ok()?;
        converter
            .Initialize(&frame, &GUID_WICPixelFormat32bppRGBA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)
            .ok()?;
        let (mut width, mut height) = (0u32, 0u32);
        converter.GetSize(&mut width, &mut height).ok()?;
        // A small compressed file can declare a picture of many gigabytes.
        if !clipboard::is_image_size_allowed(width, height) {
            return None;
        }
        let stride = width.checked_mul(4)?;
        let mut pixels = vec![0u8; usize::try_from(stride).ok()?.checked_mul(usize::try_from(height).ok()?)?];
        converter.CopyPixels(std::ptr::null(), stride, &mut pixels).ok()?;
        clipboard::encode_png(width, height, &pixels)
    }
}

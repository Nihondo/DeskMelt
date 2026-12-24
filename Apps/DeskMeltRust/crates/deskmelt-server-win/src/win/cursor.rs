//! The shape of the cursor for clients (`CursorMonitor` on the Mac): read 10 times a second while clients are
//! connected and sent when it changes, so that the local cursor over a window becomes an I-beam over text, a hand
//! over links, and so on. The video never includes the cursor.

use std::thread;
use std::time::Duration;

use dm_protocol::{CursorImage, Point, Size};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GdiFlush, GetObjectW, HBITMAP, SelectObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CURSOR_SHOWING, CURSORINFO, DI_NORMAL, DrawIconEx, GetCursorInfo, GetIconInfo, GetSystemMetrics, HICON, ICONINFO,
    SM_CXCURSOR,
};

use crate::{clipboard, cursor};

/// Windows' standard cursor is 32 x 32 pixels at 100 % and grows with the scale and the size setting
/// (`SM_CXCURSOR`); in points it stays 32.
const STANDARD_POINTS: f64 = 32.0;

/// Starts watching the cursor. `wanted` says whether anyone is connected; `send` gets each new shape.
pub fn start(wanted: impl Fn() -> bool + Send + 'static, send: impl Fn(CursorImage) + Send + 'static) {
    let _ = thread::Builder::new().name("cursor".into()).spawn(move || {
        let mut last = 0;
        loop {
            thread::sleep(Duration::from_millis(100));
            if !wanted() {
                last = 0;
                continue;
            }
            // Hidden while typing in some apps: keep the last shape.
            let Some(handle) = current_handle() else { continue };
            if handle == last {
                continue;
            }
            last = handle;
            if let Some(image) = image(handle) {
                send(image);
            }
        }
    });
}

/// The cursor now, for a client that has just connected.
pub fn current() -> Option<CursorImage> {
    current_handle().and_then(image)
}

/// System cursors are shared handles, so the handle tells when the shape changes.
fn current_handle() -> Option<usize> {
    let mut info = CURSORINFO { cbSize: size_of::<CURSORINFO>() as u32, ..Default::default() };
    unsafe { GetCursorInfo(&mut info) }.ok()?;
    (info.flags.0 & CURSOR_SHOWING.0 != 0 && !info.hCursor.is_invalid()).then_some(info.hCursor.0 as usize)
}

fn image(handle: usize) -> Option<CursorImage> {
    let icon = HICON(handle as *mut _);
    let mut info = ICONINFO::default();
    unsafe { GetIconInfo(icon, &mut info) }.ok()?;
    let is_monochrome = info.hbmColor.is_invalid();
    let mut bitmap = BITMAP::default();
    let source = if is_monochrome { info.hbmMask } else { info.hbmColor };
    unsafe { GetObjectW(source.into(), size_of::<BITMAP>() as i32, Some(&mut bitmap as *mut BITMAP as *mut _)) };
    for owned in [info.hbmMask, info.hbmColor] {
        if !owned.is_invalid() {
            let _ = unsafe { DeleteObject(owned.into()) };
        }
    }
    let width = bitmap.bmWidth;
    // A monochrome cursor keeps its AND and XOR masks one above the other.
    let height = if is_monochrome { bitmap.bmHeight / 2 } else { bitmap.bmHeight };
    if !(1..=256).contains(&width) || !(1..=256).contains(&height) {
        return None;
    }
    let on_black = draw(icon, width, height, 0)?;
    let on_white = draw(icon, width, height, 255)?;
    let rgba = cursor::compose(&on_black, &on_white, width as usize, height as usize);
    let png = clipboard::encode_png(width as u32, height as u32, &rgba)?;
    let scale = unsafe { GetSystemMetrics(SM_CXCURSOR) }.max(1) as f64 / STANDARD_POINTS;
    Some(CursorImage {
        png,
        size: Size { width: width as f64 / scale, height: height as f64 / scale },
        hot_spot: Point { x: info.xHotspot as f64 / scale, y: info.yHotspot as f64 / scale },
    })
}

/// The cursor drawn on a gray `background`, as top-down BGRA.
fn draw(icon: HICON, width: i32, height: i32, background: u8) -> Option<Vec<u8>> {
    let context = unsafe { CreateCompatibleDC(None) };
    if context.is_invalid() {
        return None;
    }
    let header = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    let pixels = unsafe { CreateDIBSection(Some(context), &header, DIB_RGB_COLORS, &mut bits, None, 0) }.ok().and_then(
        |surface: HBITMAP| {
            let previous = unsafe { SelectObject(context, surface.into()) };
            let length = width as usize * height as usize * 4;
            unsafe { std::ptr::write_bytes(bits as *mut u8, background, length) };
            let drawn = unsafe { DrawIconEx(context, 0, 0, icon, width, height, 0, None, DI_NORMAL) };
            let _ = unsafe { GdiFlush() };
            let pixels =
                drawn.is_ok().then(|| unsafe { std::slice::from_raw_parts(bits as *const u8, length) }.to_vec());
            unsafe { SelectObject(context, previous) };
            let _ = unsafe { DeleteObject(surface.into()) };
            pixels
        },
    );
    let _ = unsafe { DeleteDC(context) };
    pixels
}

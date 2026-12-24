//! The displays, offered as windows for the entire screen (Phase 11 on the Mac): the primary display first, then from
//! left to right, so that their window IDs (`WindowInfo::display_window_id`) stay the same while the displays do.

use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::core::BOOL;

const MONITORINFOF_PRIMARY: u32 = 1;

#[derive(Clone, Copy, Debug)]
pub struct Display {
    /// The `HMONITOR` as a number, so that it can move between threads.
    pub monitor: usize,
    /// Physical pixels of the desktop.
    pub frame: RECT,
    /// Physical pixels per point.
    pub scale: f64,
    pub is_primary: bool,
    /// The number in its device name (`\\.\DISPLAY2`), stable while the display stays connected.
    pub number: u32,
}

impl Display {
    pub fn handle(&self) -> HMONITOR {
        HMONITOR(self.monitor as *mut _)
    }
}

pub fn list() -> Vec<Display> {
    unsafe extern "system" fn collect(monitor: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
        let list = unsafe { &mut *(list.0 as *mut Vec<HMONITOR>) };
        list.push(monitor);
        true.into()
    }
    let mut monitors: Vec<HMONITOR> = Vec::new();
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(collect), LPARAM(&mut monitors as *mut _ as isize)) };
    let mut displays: Vec<Display> = monitors.into_iter().filter_map(describe).collect();
    displays.sort_by_key(|display| (!display.is_primary, display.frame.left, display.frame.top));
    displays
}

fn describe(monitor: HMONITOR) -> Option<Display> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if !unsafe { GetMonitorInfoW(monitor, &mut info as *mut MONITORINFOEXW as *mut MONITORINFO) }.as_bool() {
        return None;
    }
    let (mut dpi, mut unused) = (96, 96);
    let _ = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut unused) };
    let length = info.szDevice.iter().position(|&unit| unit == 0).unwrap_or(info.szDevice.len());
    let device = String::from_utf16_lossy(&info.szDevice[..length]);
    let number = device.trim_start_matches(|character: char| !character.is_ascii_digit()).parse().unwrap_or(0);
    Some(Display {
        monitor: monitor.0 as usize,
        frame: info.monitorInfo.rcMonitor,
        scale: f64::from(dpi.max(1)) / 96.0,
        is_primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
        number,
    })
}

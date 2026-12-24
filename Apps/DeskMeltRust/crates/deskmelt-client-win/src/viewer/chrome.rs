//! Local controls for individual Windows streams. No remote pixels are cropped or repainted.
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, ODS_SELECTED};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Result, w};

pub fn create_button(parent: HWND, id: usize) -> Result<HWND> {
    use windows::Win32::UI::Controls::{ICC_WIN95_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx};
    let controls = INITCOMMONCONTROLSEX { dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32, dwICC: ICC_WIN95_CLASSES };
    let _ = unsafe { InitCommonControlsEx(&controls) };
    let button = unsafe {
        CreateWindowExW(
            Default::default(),
            w!("BUTTON"),
            w!("DeskMelt"),
            WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0 | BS_OWNERDRAW as u32),
            0,
            0,
            32,
            32,
            Some(parent),
            Some(HMENU(id as *mut _)),
            None,
            None,
        )?
    };
    use windows::Win32::UI::Controls::{TOOLTIPS_CLASSW, TTF_IDISHWND, TTF_SUBCLASS, TTM_ADDTOOLW, TTTOOLINFOW};
    if let Ok(tooltip) = unsafe {
        CreateWindowExW(Default::default(), TOOLTIPS_CLASSW, None, WS_POPUP, 0, 0, 0, 0, Some(parent), None, None, None)
    } {
        let tool = TTTOOLINFOW {
            cbSize: size_of::<TTTOOLINFOW>() as u32,
            uFlags: TTF_IDISHWND | TTF_SUBCLASS,
            hwnd: parent,
            uId: button.0 as usize,
            lpszText: windows::core::PWSTR(w!("DeskMelt").as_ptr() as *mut _),
            ..Default::default()
        };
        unsafe {
            SendMessageW(
                tooltip,
                TTM_ADDTOOLW,
                Some(windows::Win32::Foundation::WPARAM(0)),
                Some(LPARAM(&tool as *const _ as isize)),
            );
        }
    }
    Ok(button)
}

pub fn draw_button(info: &DRAWITEMSTRUCT) {
    let dark = crate::store::is_dark_theme() && !dm_win::theme::high_contrast();
    let selected = info.itemState.0 & ODS_SELECTED.0 != 0;
    let brush = unsafe {
        CreateSolidBrush(if dark {
            COLORREF(if selected { 0x604838 } else { 0x383838 })
        } else {
            COLORREF(GetSysColor(COLOR_BTNFACE))
        })
    };
    let mut rect = info.rcItem;
    unsafe {
        FillRect(info.hDC, &rect, brush);
        let _ = DeleteObject(brush.into());
        SetTextColor(info.hDC, if dark { COLORREF(0xF0F0F0) } else { COLORREF(GetSysColor(COLOR_BTNTEXT)) });
        SetBkMode(info.hDC, TRANSPARENT);
        let mut text: Vec<u16> = "•••".encode_utf16().collect();
        DrawTextW(info.hDC, &mut text, &mut rect, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
    }
}

pub fn hit_test(window: HWND, point: LPARAM) -> LRESULT {
    if unsafe { IsZoomed(window) }.as_bool() {
        return LRESULT(HTCLIENT as isize);
    }
    let mut rect = RECT::default();
    let _ = unsafe { GetWindowRect(window, &mut rect) };
    let dpi = unsafe { GetDpiForWindow(window) };
    let edge =
        unsafe { GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi) }.max(1);
    let (x, y) = (i32::from(point.0 as i16), i32::from((point.0 >> 16) as i16));
    let (left, right, top, bottom) =
        (x < rect.left + edge, x >= rect.right - edge, y < rect.top + edge, y >= rect.bottom - edge);
    let hit = match (left, right, top, bottom) {
        (true, _, true, _) => HTTOPLEFT,
        (_, true, true, _) => HTTOPRIGHT,
        (true, _, _, true) => HTBOTTOMLEFT,
        (_, true, _, true) => HTBOTTOMRIGHT,
        (true, _, _, _) => HTLEFT,
        (_, true, _, _) => HTRIGHT,
        (_, _, true, _) => HTTOP,
        (_, _, _, true) => HTBOTTOM,
        _ => HTCLIENT,
    };
    LRESULT(hit as isize)
}

pub unsafe fn min_max(window: HWND, lparam: LPARAM) {
    let monitor = unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    if unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        let target = unsafe { &mut *(lparam.0 as *mut MINMAXINFO) };
        target.ptMaxPosition.x = info.rcWork.left - info.rcMonitor.left;
        target.ptMaxPosition.y = info.rcWork.top - info.rcMonitor.top;
        target.ptMaxSize.x = info.rcWork.right - info.rcWork.left;
        target.ptMaxSize.y = info.rcWork.bottom - info.rcWork.top;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::WPARAM;

    unsafe extern "system" fn frame_proc(window: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        if message == WM_NCCALCSIZE && wp.0 != 0 {
            return LRESULT(0);
        }
        if message == WM_NCHITTEST {
            return hit_test(window, lp);
        }
        unsafe { DefWindowProcW(window, message, wp, lp) }
    }

    #[test]
    fn captionless_frame_keeps_client_size_resizing_and_accessible_button() {
        let instance = unsafe { windows::Win32::System::LibraryLoader::GetModuleHandleW(None).unwrap() };
        let class = WNDCLASSW {
            lpfnWndProc: Some(frame_proc),
            hInstance: instance.into(),
            lpszClassName: w!("DeskMeltChromeTest"),
            ..Default::default()
        };
        unsafe {
            RegisterClassW(&class);
        }
        let hwnd = unsafe {
            CreateWindowExW(
                Default::default(),
                class.lpszClassName,
                w!("Chrome test"),
                WS_OVERLAPPEDWINDOW,
                50,
                50,
                480,
                320,
                None,
                None,
                Some(instance.into()),
                None,
            )
            .unwrap()
        };
        // Creation initially calculates the standard frame (wParam = FALSE). Production requests
        // a second calculation after registering its viewer, when the custom frame is available.
        unsafe {
            SetWindowPos(hwnd, None, 0, 0, 480, 320, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED)
                .unwrap();
        }
        let mut rect = RECT::default();
        unsafe {
            GetClientRect(hwnd, &mut rect).unwrap();
        }
        assert_eq!((rect.right, rect.bottom), (480, 320));
        let button = create_button(hwnd, 1).unwrap();
        let mut name = [0u16; 32];
        let length = unsafe { GetWindowTextW(button, &mut name) };
        assert_eq!(String::from_utf16_lossy(&name[..length as usize]), "DeskMelt");
        unsafe {
            GetWindowRect(hwnd, &mut rect).unwrap();
        }
        let point = |x: i32, y: i32| LPARAM(((x as u32 & 0xffff) | ((y as u32 & 0xffff) << 16)) as isize);
        assert_eq!(hit_test(hwnd, point(rect.left + 1, rect.top + 1)).0, HTTOPLEFT as isize);
        assert_eq!(hit_test(hwnd, point(rect.right - 1, rect.bottom - 1)).0, HTBOTTOMRIGHT as isize);
        assert_eq!(hit_test(hwnd, point(rect.left + 100, rect.top + 100)).0, HTCLIENT as isize);
        assert!(unsafe { GetMenu(hwnd) }.is_invalid());
        let _ = unsafe { DestroyWindow(hwnd) };
    }
}

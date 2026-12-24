//! Public-API dark popup rendering. Native menus retain keyboard, submenu and MSAA behaviour.
//! Shared by the Windows client and server (G-83 J, 2026-12-07; the server had a copy without submenus and shortcuts).
use windows::Win32::Foundation::{COLORREF, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Accessibility::{MSAA_MENU_SIG, MSAAMENUINFO};
use windows::Win32::UI::Controls::{
    DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODS_CHECKED, ODS_DISABLED, ODS_GRAYED, ODS_SELECTED, ODT_MENU,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PWSTR, w};

#[repr(C)]
struct Item {
    // MSAA requires this header at the start of dwItemData, with stable storage until menu destruction.
    accessible: MSAAMENUINFO,
    text: Vec<u16>,
    separator: bool,
    submenu: bool,
    dpi: u32,
}

#[derive(Default)]
pub struct MenuTheme {
    // The menu stores pointers to these allocations, never to the moving Vec elements.
    #[allow(clippy::vec_box)]
    items: Vec<Box<Item>>,
    background: Option<HBRUSH>,
}

impl MenuTheme {
    pub fn clear(&mut self) {
        self.items.clear();
        if let Some(brush) = self.background.take() {
            let _ = unsafe { DeleteObject(brush.into()) };
        }
    }
    pub fn apply(&mut self, menu: HMENU, dpi: u32) {
        if !crate::theme::apps_use_dark_theme() || crate::theme::high_contrast() {
            return;
        }
        self.background = Some(unsafe { CreateSolidBrush(COLORREF(0x282828)) });
        self.apply_menu(menu, dpi.max(96));
    }
    fn apply_menu(&mut self, menu: HMENU, dpi: u32) {
        let background = MENUINFO {
            cbSize: size_of::<MENUINFO>() as u32,
            fMask: MIM_BACKGROUND,
            hbrBack: self.background.unwrap_or_default(),
            ..Default::default()
        };
        let _ = unsafe { SetMenuInfo(menu, &background) };
        for index in 0..unsafe { GetMenuItemCount(Some(menu)) }.max(0) as u32 {
            let mut text = vec![0u16; 1024];
            let mut info = MENUITEMINFOW {
                cbSize: size_of::<MENUITEMINFOW>() as u32,
                fMask: MIIM_FTYPE | MIIM_SUBMENU | MIIM_STRING,
                dwTypeData: PWSTR(text.as_mut_ptr()),
                cch: text.len() as u32,
                ..Default::default()
            };
            if unsafe { GetMenuItemInfoW(menu, index, true, &mut info) }.is_err() {
                continue;
            }
            text.truncate(info.cch as usize);
            text = String::from_utf16_lossy(&text).replace("&&", "&").encode_utf16().collect();
            let count = text.len();
            text.push(0);
            let mut item = Box::new(Item {
                accessible: MSAAMENUINFO {
                    dwMSAASignature: MSAA_MENU_SIG as u32,
                    cchWText: count as u32,
                    pszWText: PWSTR(text.as_mut_ptr()),
                },
                text,
                separator: info.fType & MFT_SEPARATOR != Default::default(),
                submenu: !info.hSubMenu.is_invalid(),
                dpi,
            });
            let update = MENUITEMINFOW {
                cbSize: size_of::<MENUITEMINFOW>() as u32,
                fMask: MIIM_FTYPE | MIIM_DATA,
                fType: info.fType | MFT_OWNERDRAW,
                dwItemData: &mut *item as *mut Item as usize,
                ..Default::default()
            };
            if unsafe { SetMenuItemInfoW(menu, index, true, &update) }.is_ok() {
                self.items.push(item);
            }
            if !info.hSubMenu.is_invalid() {
                self.apply_menu(info.hSubMenu, dpi);
            }
        }
    }
}
impl Drop for MenuTheme {
    fn drop(&mut self) {
        self.clear();
    }
}

fn font(dpi: u32) -> HFONT {
    unsafe {
        CreateFontW(
            -((14 * dpi / 96) as i32),
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            0,
            w!("Segoe UI"),
        )
    }
}

fn split_shortcut(text: &[u16]) -> (&[u16], Option<&[u16]>) {
    match text.iter().position(|&ch| ch == u16::from(b'\t')) {
        Some(pos) => (&text[..pos], Some(&text[pos + 1..])),
        None => (text, None),
    }
}

/// These callbacks run without borrowing APP or Viewer menu state, including during nested menu loops.
///
/// # Safety
/// `info.itemData`, when non-zero and `info.CtlType` is `ODT_MENU`, must point to an item of a live `MenuTheme`.
pub unsafe fn measure(info: &mut MEASUREITEMSTRUCT) -> bool {
    if info.CtlType != ODT_MENU || info.itemData == 0 {
        return false;
    }
    let item = unsafe { &*(info.itemData as *const Item) };
    let dpi = item.dpi;
    let dc = unsafe { GetDC(None) };
    let face = font(dpi);
    let old = unsafe { SelectObject(dc, face.into()) };
    let (label, shortcut) = split_shortcut(&item.text[..item.text.len().saturating_sub(1)]);
    let mut size = windows::Win32::Foundation::SIZE::default();
    let _ = unsafe { GetTextExtentPoint32W(dc, label, &mut size) };
    let mut total_width = size.cx.max(0) as u32;
    if let Some(shortcut) = shortcut {
        let mut shortcut_size = windows::Win32::Foundation::SIZE::default();
        let _ = unsafe { GetTextExtentPoint32W(dc, shortcut, &mut shortcut_size) };
        total_width += 24 * dpi / 96 + shortcut_size.cx.max(0) as u32;
    }
    unsafe {
        SelectObject(dc, old);
        let _ = DeleteObject(face.into());
        ReleaseDC(None, dc);
    }
    info.itemHeight = if item.separator { 9 } else { 30 } * dpi / 96;
    info.itemWidth = total_width + 64 * dpi / 96;
    true
}

/// # Safety
/// The same as `measure`.
pub unsafe fn draw(info: &DRAWITEMSTRUCT) -> bool {
    if info.CtlType != ODT_MENU || info.itemData == 0 {
        return false;
    }
    let item = unsafe { &*(info.itemData as *const Item) };
    let selected = info.itemState.0 & ODS_SELECTED.0 != 0;
    let disabled = info.itemState.0 & (ODS_DISABLED.0 | ODS_GRAYED.0) != 0;
    let background = unsafe { CreateSolidBrush(COLORREF(if selected { 0x604838 } else { 0x282828 })) };
    unsafe {
        FillRect(info.hDC, &info.rcItem, background);
        let _ = DeleteObject(background.into());
    }
    let unit = |v: i32| v * item.dpi as i32 / 96;
    if item.separator {
        let brush = unsafe { CreateSolidBrush(COLORREF(0x505050)) };
        let line = RECT {
            left: info.rcItem.left + unit(8),
            right: info.rcItem.right - unit(8),
            top: (info.rcItem.top + info.rcItem.bottom) / 2,
            bottom: (info.rcItem.top + info.rcItem.bottom) / 2 + 1,
        };
        unsafe {
            FillRect(info.hDC, &line, brush);
            let _ = DeleteObject(brush.into());
        }
        return true;
    }
    let face = font(item.dpi);
    let old = unsafe { SelectObject(info.hDC, face.into()) };
    let text_color = COLORREF(if disabled { 0x909090 } else { 0xF0F0F0 });
    unsafe {
        SetBkMode(info.hDC, TRANSPARENT);
        SetTextColor(info.hDC, text_color);
    }
    let (label_slice, shortcut_slice) = split_shortcut(&item.text[..item.text.len().saturating_sub(1)]);
    let mut text_rect = RECT { left: info.rcItem.left + unit(30), right: info.rcItem.right - unit(24), ..info.rcItem };
    let mut label = label_slice.to_vec();
    unsafe {
        DrawTextW(info.hDC, &mut label, &mut text_rect, DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX);
    }
    if let Some(shortcut_slice) = shortcut_slice {
        let mut shortcut = shortcut_slice.to_vec();
        let shortcut_color = COLORREF(if disabled { 0x909090 } else if selected { 0xE0E0E0 } else { 0xA8A8A8 });
        unsafe {
            SetTextColor(info.hDC, shortcut_color);
            DrawTextW(info.hDC, &mut shortcut, &mut text_rect, DT_SINGLELINE | DT_VCENTER | DT_RIGHT | DT_NOPREFIX);
            SetTextColor(info.hDC, text_color);
        }
    }
    if info.itemState.0 & ODS_CHECKED.0 != 0 {
        let mut mark: Vec<u16> = "✓".encode_utf16().collect();
        let mut rect = RECT { left: info.rcItem.left + unit(8), right: text_rect.left, ..info.rcItem };
        unsafe {
            DrawTextW(info.hDC, &mut mark, &mut rect, DT_SINGLELINE | DT_VCENTER);
        }
    }
    if item.submenu {
        let mut mark: Vec<u16> = "›".encode_utf16().collect();
        let mut rect = RECT { left: info.rcItem.right - unit(20), ..info.rcItem };
        unsafe {
            DrawTextW(info.hDC, &mut mark, &mut rect, DT_SINGLELINE | DT_VCENTER);
        }
    }
    unsafe {
        SelectObject(info.hDC, old);
        let _ = DeleteObject(face.into());
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_shortcut_separates_tab_delimited_key_equivalent() {
        let both: Vec<u16> = "Stop Viewing Window\tCtrl+Alt+Shift+W".encode_utf16().collect();
        let (label, shortcut) = split_shortcut(&both);
        assert_eq!(String::from_utf16_lossy(label), "Stop Viewing Window");
        assert_eq!(shortcut.map(String::from_utf16_lossy).as_deref(), Some("Ctrl+Alt+Shift+W"));

        let plain: Vec<u16> = "Settings…".encode_utf16().collect();
        let (label, shortcut) = split_shortcut(&plain);
        assert_eq!(String::from_utf16_lossy(label), "Settings…");
        assert!(shortcut.is_none());
    }
}

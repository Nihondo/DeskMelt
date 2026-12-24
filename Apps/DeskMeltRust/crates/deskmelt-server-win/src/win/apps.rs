//! The apps a client can start, and their icons (`DockApps`, `AppLauncher` and `AppIconProvider` on the Mac): File
//! Explorer, the apps pinned to the taskbar (packaged ones too: those Windows pins itself have no shortcut), then the
//! running apps with windows the server offers.

use std::ffi::c_void;
use std::path::Path;

use dm_core::taskband;
use dm_protocol::{LaunchableApp, WindowInfo};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, IBindCtx, IPersistFile, STGM_READ,
};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_BINARY, RegGetValueW};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    IShellItem, IShellItemImageFactory, IShellLinkW, SHCreateItemFromIDList, SHCreateItemFromParsingName, SIGDN,
    SIGDN_FILESYSPATH, SIGDN_PARENTRELATIVEPARSING, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY, ShellExecuteW, ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, Interface, w};

use super::app::{self, Identity};
use crate::clipboard;

const ICON_PIXELS: i32 = 256;

pub struct App {
    pub identity: Identity,
    pub is_running: bool,
    pub is_pinned: bool,
}

impl App {
    pub fn launchable(&self) -> LaunchableApp {
        LaunchableApp {
            bundle_id: self.identity.id.clone(),
            name: self.identity.name.clone(),
            is_running: self.is_running,
            is_in_dock: self.is_pinned,
            modified_at: self.modified_at(),
        }
    }

    /// When the executable was last changed: a client keeps the icon with it and asks again only when it differs. None
    /// for a packaged app (its files are in a package folder; the client then compares the icon itself).
    fn modified_at(&self) -> Option<i64> {
        if self.identity.launch.starts_with("shell:") {
            return None;
        }
        dm_core::file_date::modified_at(Path::new(&self.identity.launch))
    }
}

/// The app of a listed window: its packaged identity when the list already resolved one (a UWP frame whose process is
/// only ApplicationFrameHost), else the app of its process.
fn window_identity(window: &WindowInfo) -> Option<Identity> {
    match window.bundle_id.as_deref() {
        Some(id) if id.contains('!') => Some(app::packaged(id)),
        _ => app::identity(window.process_id as u32),
    }
}

/// File Explorer, the taskbar's pinned apps, then the apps of `windows` (the server's list) not listed yet.
pub fn list(windows: &[WindowInfo]) -> Vec<App> {
    let running: Vec<Identity> = windows
        .iter()
        .filter(|window| window.display_id.is_none())
        .filter_map(window_identity)
        .collect();
    let mut apps: Vec<App> = Vec::new();
    let mut add = |identity: Identity, is_pinned: bool| {
        if apps.iter().any(|app| app.identity.id == identity.id) {
            return;
        }
        let is_running = running.iter().any(|app| app.id == identity.id);
        apps.push(App { identity, is_running, is_pinned });
    };
    let windows_folder = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
    add(app::executable(&format!(r"{windows_folder}\explorer.exe")), true);
    for pinned in pinned() {
        add(pinned, true);
    }
    for identity in running.iter().cloned() {
        add(identity, false);
    }
    apps
}

/// The taskbar's pins in its order (`Taskband\Favorites`), else the shortcuts in its `User Pinned` folder (which
/// leave out pinned packaged apps).
fn pinned() -> Vec<Identity> {
    let pins: Vec<Identity> = favorites()
        .map(|blob| taskband::favorite_items(&blob).into_iter().filter_map(pin).collect())
        .unwrap_or_default();
    if pins.is_empty() { pinned_shortcuts() } else { pins }
}

fn favorites() -> Option<Vec<u8>> {
    let key = w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Taskband");
    let value = w!("Favorites");
    let mut size = 0u32;
    unsafe { RegGetValueW(HKEY_CURRENT_USER, key, value, RRF_RT_REG_BINARY, None, None, Some(&mut size)) }.ok().ok()?;
    let mut blob = vec![0u8; size as usize];
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            value,
            RRF_RT_REG_BINARY,
            None,
            Some(blob.as_mut_ptr() as *mut c_void),
            Some(&mut size),
        )
    }
    .ok()
    .ok()?;
    blob.truncate(size as usize);
    Some(blob)
}

/// A pin's app: a shortcut's target, or a packaged app (an item of the Apps folder, named by its user model ID).
fn pin(item_ids: &[u8]) -> Option<Identity> {
    let item: IShellItem = unsafe { SHCreateItemFromIDList(item_ids.as_ptr() as *const ITEMIDLIST) }.ok()?;
    if let Some(path) = display_name(&item, SIGDN_FILESYSPATH) {
        return path.to_lowercase().ends_with(".lnk").then(|| shortcut(Path::new(&path))).flatten();
    }
    display_name(&item, SIGDN_PARENTRELATIVEPARSING)
        .filter(|aumid| aumid.contains('!'))
        .and_then(|aumid| app::installed_package(&aumid))
}

fn display_name(item: &IShellItem, kind: SIGDN) -> Option<String> {
    let name = unsafe { item.GetDisplayName(kind) }.ok()?;
    let text = unsafe { name.to_string() }.ok();
    unsafe { CoTaskMemFree(Some(name.0 as *const c_void)) };
    text.filter(|text| !text.is_empty())
}

/// The shortcuts in the taskbar's `User Pinned` folder, by name.
fn pinned_shortcuts() -> Vec<Identity> {
    let Some(folder) = std::env::var_os("APPDATA")
        .map(|folder| Path::new(&folder).join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar"))
    else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut shortcuts: Vec<_> = entries
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("lnk")))
        .collect();
    shortcuts.sort();
    shortcuts.iter().filter_map(|path| shortcut(path)).collect()
}

/// The app of a shortcut that points at an executable.
fn shortcut(shortcut: &Path) -> Option<Identity> {
    let target = shortcut_target(shortcut)?;
    let mut identity = app::executable(&target);
    // The shortcut's name is what the taskbar shows; it also keeps its arguments when started.
    if let Some(name) = shortcut.file_stem() {
        identity.name = name.to_string_lossy().into_owned();
    }
    identity.launch = shortcut.to_string_lossy().into_owned();
    Some(identity)
}

fn shortcut_target(shortcut: &Path) -> Option<String> {
    let link: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }.ok()?;
    let file: IPersistFile = link.cast().ok()?;
    unsafe { file.Load(&HSTRING::from(shortcut.as_os_str()), STGM_READ) }.ok()?;
    let mut buffer = [0u16; 1024];
    unsafe { link.GetPath(&mut buffer, std::ptr::null_mut(), 0) }.ok()?;
    let length = buffer.iter().position(|&unit| unit == 0).unwrap_or(buffer.len());
    let target = String::from_utf16_lossy(&buffer[..length]);
    target.to_lowercase().ends_with(".exe").then_some(target)
}

/// Starts the app as the Start menu would.
pub fn launch(identity: &Identity) -> bool {
    let result =
        unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(identity.launch.as_str()), None, None, SW_SHOWNORMAL) };
    result.0 as usize > 32
}

/// The app's icon as a square PNG of up to 256 pixels.
pub fn icon_png(identity: &Identity) -> Option<Vec<u8>> {
    let factory: IShellItemImageFactory =
        unsafe { SHCreateItemFromParsingName(&HSTRING::from(identity.launch.as_str()), None::<&IBindCtx>) }.ok()?;
    let size = SIZE { cx: ICON_PIXELS, cy: ICON_PIXELS };
    let bitmap = unsafe { factory.GetImage(size, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK) }.ok()?;
    let mut description = BITMAP::default();
    unsafe {
        GetObjectW(bitmap.into(), size_of::<BITMAP>() as i32, Some(&mut description as *mut BITMAP as *mut c_void))
    };
    let (width, height) = (description.bmWidth, description.bmHeight);
    let mut header = BITMAPINFO {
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
    let mut pixels = vec![0u8; width.max(0) as usize * height.max(0) as usize * 4];
    let screen = unsafe { GetDC(None) };
    let lines = unsafe {
        GetDIBits(
            screen,
            bitmap,
            0,
            height.max(0) as u32,
            Some(pixels.as_mut_ptr() as *mut c_void),
            &mut header,
            DIB_RGB_COLORS,
        )
    };
    unsafe { ReleaseDC(None, screen) };
    let _ = unsafe { DeleteObject(bitmap.into()) };
    if lines == 0 || pixels.is_empty() {
        return None;
    }
    let rgba = straight_rgba(&pixels);
    clipboard::encode_png(width as u32, height as u32, &rgba)
}

/// Premultiplied BGRA to straight RGBA; an image without any alpha is opaque.
fn straight_rgba(bgra: &[u8]) -> Vec<u8> {
    let pixels = bgra.as_chunks::<4>().0;
    let has_alpha = pixels.iter().any(|pixel| pixel[3] != 0);
    pixels
        .iter()
        .flat_map(|pixel| {
            let alpha = if has_alpha { pixel[3] } else { 255 };
            let unpremultiply = |value: u8| {
                if has_alpha && alpha > 0 { (u32::from(value) * 255 / u32::from(alpha)).min(255) as u8 } else { value }
            };
            [unpremultiply(pixel[2]), unpremultiply(pixel[1]), unpremultiply(pixel[0]), alpha]
        })
        .collect()
}

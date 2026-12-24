//! The taskbar, one group per remote app (the Mac client's Dock proxies; spike S25): each window gets the
//! AppUserModelID of its remote app, so the system groups the app's windows and names the group after the app, and the
//! app's icon.

use std::mem::ManuallyDrop;

use windows::Win32::Foundation::{HWND, LPARAM, PROPERTYKEY, WPARAM};
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0};
use windows::Win32::System::Variant::VT_LPWSTR;
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::SHStrDupW;
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON, ICON_BIG, ICON_SMALL, SendMessageW, WM_SETICON};
use windows::core::{GUID, HSTRING, PCWSTR};

use super::cursor;

/// `System.AppUserModel.*`: the format id is shared, the property id picks the property.
const fn app_user_model(pid: u32) -> PROPERTYKEY {
    PROPERTYKEY { fmtid: GUID::from_u128(0x9F4C2855_9F79_4B39_A8D0_E1D42DE1D5F3), pid }
}
const RELAUNCH_COMMAND: PROPERTYKEY = app_user_model(2);
const RELAUNCH_ICON: PROPERTYKEY = app_user_model(3);
const RELAUNCH_DISPLAY_NAME: PROPERTYKEY = app_user_model(4);
const APP_USER_MODEL_ID: PROPERTYKEY = app_user_model(5);

/// A `VT_LPWSTR`, the type the shell reads these as (`PROPVARIANT::from(&str)` makes a `VT_BSTR`).
fn lpwstr(value: &str) -> windows::core::Result<PROPVARIANT> {
    let text = HSTRING::from(value);
    let copy = unsafe { SHStrDupW(PCWSTR(text.as_ptr()))? };
    Ok(PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                vt: VT_LPWSTR,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: PROPVARIANT_0_0_0 { pwszVal: copy },
            }),
        },
    })
}

fn set(store: &IPropertyStore, key: &PROPERTYKEY, value: &str) {
    if let Ok(variant) = lpwstr(value) {
        let _ = unsafe { store.SetValue(key, &variant) };
    }
}

/// An AppUserModelID is at most 128 characters without spaces: `DeskMelt.<host:port>.<app>`.
pub fn app_id(host_key: &str, app: &str) -> String {
    let clean = |text: &str| text.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' }).collect::<String>();
    let mut id = format!("DeskMelt.{}.{}", clean(host_key), clean(app));
    id.truncate(120);
    id
}

/// Puts the window into its remote app's taskbar group, named after the app.
pub fn set_identity(window: HWND, host_key: &str, app_key: &str, display_name: &str, launch_key: Option<uuid::Uuid>) {
    let Ok(store) = (unsafe { SHGetPropertyStoreForWindow::<IPropertyStore>(window) }) else { return };
    let id = launch_key.map_or_else(|| app_id(host_key, app_key), |key| format!("DeskMelt.{key}"));
    set(&store, &APP_USER_MODEL_ID, &id);
    if let (Ok(exe), Some(key)) = (std::env::current_exe(), launch_key) {
        set(&store, &RELAUNCH_COMMAND, &dm_client_core::app_launch::relaunch_command(&exe.to_string_lossy(), key));
        let icon = crate::store::launcher_icon_path(key);
        if icon.is_file() { set(&store, &RELAUNCH_ICON, &icon.to_string_lossy()); }
    }
    set(&store, &RELAUNCH_DISPLAY_NAME, display_name);
    let _ = unsafe { store.Commit() };
}

/// The DeskMelt badge on the window's taskbar button (the badge the Mac client puts on its Dock proxies), so that a remote
/// app's button is told from a local app's. It is the application icon made from the embedded icon file
/// (`crate::app_icon`, on MSVC builds too). The shell tells the window when its button exists (`TaskbarButtonCreated`);
/// before that the call is lost.
pub fn set_badge(window: HWND, scale: f32) {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    use windows::Win32::UI::Shell::{ITaskbarList3, TaskbarList};
    let Ok(list) = (unsafe { CoCreateInstance::<_, ITaskbarList3>(&TaskbarList, None, CLSCTX_INPROC_SERVER) }) else { return };
    if unsafe { list.HrInit() }.is_err() {
        return;
    }
    let size = (16.0 * scale).round().max(16.0) as i32;
    // The icon is kept by `app_icon` for the next call, so it is not destroyed here; the taskbar copies it.
    let Some(icon) = crate::app_icon::icon_of_size(size) else { return };
    let _ = unsafe { list.SetOverlayIcon(window, icon, &HSTRING::from("DeskMelt")) };
}

/// The shell keeps this path after the viewer and its HICONs are gone.
pub fn cache_icon(window: HWND, key: uuid::Uuid, png: &[u8]) {
    // An icon event queued before Forget must not recreate the deleted cache.
    if crate::store::load_launchers().target(key).is_none() { return; }
    let Some(bytes) = cursor::ico(png) else { return };
    let path = crate::store::launcher_icon_path(key);
    let result = (|| -> std::io::Result<()> {
        std::fs::create_dir_all(path.parent().expect("icon folder"))?;
        let temporary = path.with_extension("ico.tmp");
        std::fs::write(&temporary, bytes)?;
        std::fs::rename(temporary, &path)
    })();
    if let Err(error) = result { dm_win::log!("cannot save pinned app icon: {error}"); return; }
    if let Ok(store) = unsafe { SHGetPropertyStoreForWindow::<IPropertyStore>(window) } {
        set(&store, &RELAUNCH_ICON, &path.to_string_lossy());
        let _ = unsafe { store.Commit() };
    }
}

/// The window's icons, big (title bar at high DPI, Alt+Tab) and small (title bar, taskbar): destroyed when dropped.
pub struct Icons {
    window: HWND,
    big: HICON,
    small: HICON,
}

impl Icons {
    pub fn set(window: HWND, png: &[u8], scale: f32) -> Option<Self> {
        let big = cursor::make_icon(png, (32.0 * scale).round() as usize)?;
        let small = cursor::make_icon(png, (16.0 * scale).round().max(16.0) as usize)?;
        unsafe {
            SendMessageW(window, WM_SETICON, Some(WPARAM(ICON_BIG as usize)), Some(LPARAM(big.0 as isize)));
            SendMessageW(window, WM_SETICON, Some(WPARAM(ICON_SMALL as usize)), Some(LPARAM(small.0 as isize)));
        }
        Some(Self { window, big, small })
    }
}

impl Drop for Icons {
    fn drop(&mut self) {
        // The window is going away (or taking other icons) with this: it must not keep pointing at them.
        unsafe {
            SendMessageW(self.window, WM_SETICON, Some(WPARAM(ICON_BIG as usize)), Some(LPARAM(0)));
            SendMessageW(self.window, WM_SETICON, Some(WPARAM(ICON_SMALL as usize)), Some(LPARAM(0)));
            let _ = DestroyIcon(self.big);
            let _ = DestroyIcon(self.small);
        }
    }
}

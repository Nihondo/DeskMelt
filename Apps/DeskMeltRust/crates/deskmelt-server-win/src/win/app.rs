//! Which app a window belongs to (`WindowInfo.app_name` / `bundle_id`), and the apps' names.

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::Mutex;

use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows::Win32::System::Com::{CoTaskMemFree, IBindCtx};
use windows::Win32::UI::Shell::{IShellItem, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY};
use windows::core::HSTRING;

use super::window;

/// An app as clients see it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    /// What the client keys apps by (Dock proxies, icons, the launch list): a packaged app's user model ID, which
    /// survives its updates, else the executable's path in lower case.
    pub id: String,
    pub name: String,
    /// What starts it: `shell:AppsFolder\<AUMID>` for a packaged app, else the executable's path.
    pub launch: String,
}

static NAMES: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

/// The app of a process; None for processes this one may not query.
pub fn identity(process_id: u32) -> Option<Identity> {
    if let Some(aumid) = window::app_user_model_id(process_id) {
        return Some(packaged(&aumid));
    }
    window::process_path(process_id).map(|path| executable(&path))
}

pub fn packaged(aumid: &str) -> Identity {
    let launch = format!("shell:AppsFolder\\{aumid}");
    let name = cached_name(aumid, || shell_name(&launch)).unwrap_or_else(|| aumid.to_string());
    Identity { id: aumid.to_string(), name, launch }
}

/// A packaged app if it is installed (the shell knows its name): a pin can outlive its app.
pub fn installed_package(aumid: &str) -> Option<Identity> {
    let launch = format!("shell:AppsFolder\\{aumid}");
    let name = cached_name(aumid, || shell_name(&launch))?;
    Some(Identity { id: aumid.to_string(), name, launch })
}

pub fn executable(path: &str) -> Identity {
    let id = identifier(path);
    let name = cached_name(&id, || Some(name(path))).unwrap_or_default();
    Identity { id, name, launch: path.to_string() }
}

/// The executable's path in lower case: the same app's windows share it.
pub fn identifier(path: &str) -> String {
    path.to_lowercase()
}

fn cached_name(id: &str, make: impl FnOnce() -> Option<String>) -> Option<String> {
    if let Some(name) = NAMES.lock().unwrap().get_or_insert_default().get(id) {
        return Some(name.clone());
    }
    let name = make()?;
    NAMES.lock().unwrap().get_or_insert_default().insert(id.to_string(), name.clone());
    Some(name)
}

/// The name the Start menu shows ("Terminal", "メモ帳").
fn shell_name(parsing_name: &str) -> Option<String> {
    let item: IShellItem =
        unsafe { SHCreateItemFromParsingName(&HSTRING::from(parsing_name), None::<&IBindCtx>) }.ok()?;
    let name = unsafe { item.GetDisplayName(SIGDN_NORMALDISPLAY) }.ok()?;
    let text = unsafe { name.to_string() }.ok();
    unsafe { CoTaskMemFree(Some(name.0 as *const c_void)) };
    text.filter(|text| !text.is_empty())
}

/// The executable's description ("Notepad", "Microsoft Edge"), else its file name without extension.
pub fn name(path: &str) -> String {
    description(path).filter(|name| !name.trim().is_empty()).unwrap_or_else(|| {
        std::path::Path::new(path).file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default()
    })
}

fn description(path: &str) -> Option<String> {
    let file = HSTRING::from(path);
    let size = unsafe { GetFileVersionInfoSizeW(&file, None) };
    if size == 0 {
        return None;
    }
    let mut data = vec![0u8; size as usize];
    unsafe { GetFileVersionInfoW(&file, None, size, data.as_mut_ptr() as *mut c_void) }.ok()?;
    let query = |key: &str| -> Option<(*const c_void, u32)> {
        let mut pointer: *mut c_void = std::ptr::null_mut();
        let mut length = 0u32;
        let found =
            unsafe { VerQueryValueW(data.as_ptr() as *const c_void, &HSTRING::from(key), &mut pointer, &mut length) };
        (found.as_bool() && !pointer.is_null() && length > 0).then_some((pointer as *const c_void, length))
    };
    let (translation, _) = query(r"\VarFileInfo\Translation")?;
    let [language, code_page] = unsafe { *(translation as *const [u16; 2]) };
    let (text, length) = query(&format!(r"\StringFileInfo\{language:04x}{code_page:04x}\FileDescription"))?;
    let units = unsafe { std::slice::from_raw_parts(text as *const u16, length as usize) };
    Some(String::from_utf16_lossy(units).trim_end_matches('\0').to_string())
}

//! Whether an administrator allowed remote control of administrator windows and User Account Control prompts on this PC
//! (W-136). The value is in HKLM, where the user's programs can read but not write: `deskmelt-input-service --allow` sets it,
//! with administrator rights and after it checked who is at the PC. The helper asks before every request, so taking it back
//! works at once; the server asks to offer it and to choose the way for its input.

use std::io;
use std::path::{Path, PathBuf};

use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Registry::{
    HKEY_LOCAL_MACHINE, REG_DWORD, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW, RegSetKeyValueW,
};
use windows::Win32::UI::Shell::{FOLDERID_ProgramFiles, KNOWN_FOLDER_FLAG, SHGetKnownFolderPath};
use windows::core::{PCWSTR, w};

/// Writable by administrators only, like the service's exe in Program Files.
pub const KEY: PCWSTR = w!(r"SOFTWARE\DeskMelt\InputService");
/// The exe of the server that may use the helper; there while the service is installed.
pub const SERVER_PATH_VALUE: PCWSTR = w!("ServerPath");
const ALLOWED_VALUE: PCWSTR = w!("Allowed");
pub const SERVICE_EXE: &str = "deskmelt-input-service.exe";

/// `…\Program Files\DeskMelt\InputService`, asked from Windows: environment variables are the caller's.
pub fn service_folder() -> io::Result<PathBuf> {
    let path = unsafe { SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KNOWN_FOLDER_FLAG(0), None) }?;
    let text = unsafe { path.to_string() };
    unsafe { CoTaskMemFree(Some(path.0.cast())) };
    Ok(Path::new(&text.map_err(io::Error::other)?).join("DeskMelt").join("InputService"))
}

pub fn is_installed() -> bool {
    unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, KEY, SERVER_PATH_VALUE, RRF_RT_REG_SZ, None, None, None) }.is_ok()
}

/// False unless the value is there and exactly 1.
pub fn is_allowed() -> bool {
    let (mut value, mut size) = (0u32, size_of::<u32>() as u32);
    let read = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            KEY,
            ALLOWED_VALUE,
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
    };
    read.is_ok() && value == 1
}

/// Fails without administrator rights.
pub fn set_allowed(is_allowed: bool) -> io::Result<()> {
    let value = u32::from(is_allowed);
    unsafe {
        RegSetKeyValueW(
            HKEY_LOCAL_MACHINE,
            KEY,
            ALLOWED_VALUE,
            REG_DWORD.0,
            Some((&raw const value).cast()),
            size_of::<u32>() as u32,
        )
    }
    .ok()?;
    Ok(())
}

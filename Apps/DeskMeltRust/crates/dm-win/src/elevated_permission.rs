//! Whether an administrator allowed remote control of administrator windows and User Account Control prompts on this PC
//! (W-136). The value is in HKLM, where the user's programs can read but not write: `deskmelt-input-service --allow` sets it,
//! with administrator rights and after it checked who is at the PC. The helper asks before every request, so taking it back
//! works at once; the server asks to offer it and to choose the way for its input.

use std::io;
use std::path::PathBuf;

use dm_core::elevated_ipc::is_registered_path;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Registry::{
    HKEY_LOCAL_MACHINE, REG_DWORD, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW, RegSetKeyValueW,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Shell::{FOLDERID_ProgramFiles, KNOWN_FOLDER_FLAG, SHGetKnownFolderPath};
use windows::core::{PCWSTR, PWSTR, w};

use crate::pipe::Owned;

/// Writable by administrators only, like the service's exe in Program Files.
pub const KEY: PCWSTR = w!(r"SOFTWARE\DeskMelt\InputService");
/// The exe of the server that may use the helper; there while the service is installed.
pub const SERVER_PATH_VALUE: PCWSTR = w!("ServerPath");
const ALLOWED_VALUE: PCWSTR = w!("Allowed");
pub const SERVICE_EXE: &str = "deskmelt-input-service.exe";

/// `…\Program Files\DeskMelt\InputService`.
pub fn service_folder() -> io::Result<PathBuf> {
    Ok(program_files()?.join("DeskMelt").join("InputService"))
}

/// `…\Program Files\DeskMelt\Server`: where the installer puts the server of a PC with the service, so that the user's
/// other programs cannot change what the helper lets in.
pub fn server_folder() -> io::Result<PathBuf> {
    Ok(program_files()?.join("DeskMelt").join("Server"))
}

/// Asked from Windows: environment variables are the caller's.
pub fn program_files() -> io::Result<PathBuf> {
    let path = unsafe { SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KNOWN_FOLDER_FLAG(0), None) }?;
    let text = unsafe { path.to_string() };
    unsafe { CoTaskMemFree(Some(path.0.cast())) };
    Ok(PathBuf::from(text.map_err(io::Error::other)?))
}

pub fn is_installed() -> bool {
    unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, KEY, SERVER_PATH_VALUE, RRF_RT_REG_SZ, None, None, None) }.is_ok()
}

/// Fails unless the process runs the registered server.
pub fn check_server(process_id: u32, registered: Option<&str>) -> io::Result<()> {
    let path = process_path(process_id)?;
    if registered.is_some_and(|server| is_registered_path(server, &path)) {
        Ok(())
    } else {
        Err(io::Error::other(format!("{path} is not the registered server")))
    }
}

fn process_path(process_id: u32) -> io::Result<String> {
    let process = Owned(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process_id) }?);
    let mut buffer = vec![0u16; 32 * 1024];
    let mut length = buffer.len() as u32;
    unsafe { QueryFullProcessImageNameW(process.0, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &mut length) }?;
    Ok(String::from_utf16_lossy(&buffer[..length as usize]))
}

/// The path of the registered server; there while the service is installed. Read each time, so that a new registration is
/// used at once.
pub fn registered_server() -> Option<String> {
    let mut buffer = vec![0u16; 32 * 1024];
    let mut size = (buffer.len() * 2) as u32;
    unsafe {
        RegGetValueW(HKEY_LOCAL_MACHINE, KEY, SERVER_PATH_VALUE, RRF_RT_REG_SZ, None, Some(buffer.as_mut_ptr().cast()), Some(&mut size))
    }
    .ok()
    .ok()?;
    let length = buffer.iter().position(|&unit| unit == 0)?;
    String::from_utf16(&buffer[..length]).ok()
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

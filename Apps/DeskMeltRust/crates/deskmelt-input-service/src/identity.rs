//! The server that may use the helper, as the administrator registers it. The helper compares the exe of the process at the
//! other end with it (`dm_win::elevated_permission::check_server`).
//!
//! Only a server in Program Files can be registered, where the user's programs can change neither the exe nor a DLL beside it.
//! What this cannot tell is whether the server's own process was tampered with: a program of the same user can inject code.

use std::fs::File;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;

use dm_core::elevated_ipc::is_inside;
use dm_win::elevated_permission::{KEY, SERVER_PATH_VALUE, program_files};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, HANDLE};
use windows::Win32::Storage::FileSystem::{GETFINALPATHNAMEBYHANDLE_FLAGS, GetFinalPathNameByHandleW};
use windows::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, KEY_READ, REG_SZ, RegCloseKey, RegDeleteKeyW, RegDeleteTreeW, RegOpenKeyExW, RegQueryInfoKeyW,
    RegSetKeyValueW,
};
use windows::core::{PCWSTR, w};

const PARENT: PCWSTR = w!(r"SOFTWARE\DeskMelt");

/// The path to register for the server at `path`, as Windows resolves it, with no link left in it.
pub fn server_path(path: &Path) -> io::Result<String> {
    let path = final_path(&File::open(path)?)?;
    let folder = program_files()?;
    if is_inside(&folder.to_string_lossy(), &path) {
        Ok(path)
    } else {
        Err(io::Error::other(format!("{path} is not in {}, where only administrators can change it", folder.display())))
    }
}

fn final_path(file: &File) -> io::Result<String> {
    let mut buffer = vec![0u16; 32 * 1024];
    let length =
        unsafe { GetFinalPathNameByHandleW(HANDLE(file.as_raw_handle()), &mut buffer, GETFINALPATHNAMEBYHANDLE_FLAGS(0)) } as usize;
    if length == 0 || length >= buffer.len() {
        return Err(io::Error::last_os_error());
    }
    Ok(String::from_utf16_lossy(&buffer[..length]))
}

/// The exe at `path` becomes the only server that may use the helper.
pub fn register(path: &str) -> io::Result<()> {
    let text: Vec<u16> = std::ffi::OsStr::new(path).encode_wide().chain([0]).collect();
    let size = (text.len() * 2) as u32;
    unsafe { RegSetKeyValueW(HKEY_LOCAL_MACHINE, KEY, SERVER_PATH_VALUE, REG_SZ.0, Some(text.as_ptr().cast()), size) }.ok()?;
    Ok(())
}

pub fn unregister() -> io::Result<()> {
    let status = unsafe { RegDeleteTreeW(HKEY_LOCAL_MACHINE, KEY) };
    if status != ERROR_FILE_NOT_FOUND {
        status.ok()?;
    }
    // `SOFTWARE\DeskMelt` too when nothing else is in it: Windows refuses to delete a key that has others below it.
    let (mut keys, mut values) = (0, 0);
    let is_empty = unsafe {
        let mut parent = HKEY::default();
        let opened = RegOpenKeyExW(HKEY_LOCAL_MACHINE, PARENT, None, KEY_READ, &mut parent).is_ok();
        let counted = opened
            && RegQueryInfoKeyW(parent, None, None, None, Some(&mut keys), None, None, Some(&mut values), None, None, None, None)
                .is_ok();
        if opened {
            let _ = RegCloseKey(parent);
        }
        counted && keys == 0 && values == 0
    };
    if is_empty {
        unsafe { RegDeleteKeyW(HKEY_LOCAL_MACHINE, PARENT) }.ok()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use dm_win::elevated_permission::check_server;

    #[test]
    fn only_a_server_in_program_files_can_be_registered() {
        let own = std::env::current_exe().unwrap();
        assert!(server_path(&own).unwrap_err().to_string().contains("where only administrators can change it"));
        assert!(server_path(Path::new(r"C:\none\deskmelt-server.exe")).is_err());
        // Any exe that every Windows has there.
        let inside = program_files().unwrap().join(r"Windows Defender\MpCmdRun.exe");
        if inside.exists() {
            assert!(server_path(&inside).unwrap().to_lowercase().ends_with(r"\windows defender\mpcmdrun.exe"));
        }
    }

    #[test]
    fn a_process_is_known_by_its_exe() {
        let own = final_path(&File::open(std::env::current_exe().unwrap()).unwrap()).unwrap();
        let id = std::process::id();
        check_server(id, Some(&own)).unwrap();
        assert!(check_server(id, None).is_err());
        assert!(check_server(0, Some(&own)).is_err());
        let elsewhere = r"\\?\C:\none\deskmelt-server.exe";
        assert!(check_server(id, Some(elsewhere)).unwrap_err().to_string().contains("is not the registered server"));
    }
}

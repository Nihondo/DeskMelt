//! Who connects to the helper: the exe of the process at the other end, compared with the server that the administrator
//! registered (`dm_core::elevated_ipc::is_registered_server`).
//!
//! What this keeps out is another program of the user that opens the pipe. It cannot tell whether the server's own process was
//! tampered with: a program of the same user can inject code into it, or change a DLL beside an exe in the user's folder.

use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;

use dm_core::elevated_ipc::RegisteredServer;
use dm_win::pipe::Owned;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, HANDLE};
use windows::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
use windows::Win32::Storage::FileSystem::{FILE_SHARE_READ, GETFINALPATHNAMEBYHANDLE_FLAGS, GetFinalPathNameByHandleW};
use windows::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, KEY_READ, REG_SZ, RRF_RT_REG_SZ, RegCloseKey, RegDeleteKeyW, RegDeleteTreeW, RegGetValueW,
    RegOpenKeyExW, RegQueryInfoKeyW, RegSetKeyValueW,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::core::{PCWSTR, PWSTR, w};

/// Writable by administrators only, like the exe in Program Files.
const KEY: PCWSTR = w!(r"SOFTWARE\DeskMelt\InputService");
const PARENT: PCWSTR = w!(r"SOFTWARE\DeskMelt");
const PATH_VALUE: PCWSTR = w!("ServerPath");
const HASH_VALUE: PCWSTR = w!("ServerSha256");
/// Far above the server's size; a file that is larger is not read.
const LARGEST_EXE: u64 = 256 * 1024 * 1024;

/// The path and content of an exe. Nobody can write to the file or replace it while it is read: both are of the same file.
pub fn describe(path: &Path) -> io::Result<RegisteredServer> {
    let mut file = OpenOptions::new().read(true).share_mode(FILE_SHARE_READ.0).open(path)?;
    if file.metadata()?.len() > LARGEST_EXE {
        return Err(io::Error::other("the exe is too large"));
    }
    let path = final_path(&file)?;
    let mut content = Vec::new();
    file.read_to_end(&mut content)?;
    let mut hash = [0u8; 32];
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, &content, &mut hash) }.ok()?;
    Ok(RegisteredServer { path, sha256: hash.iter().map(|byte| format!("{byte:02x}")).collect() })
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

/// The exe a process runs.
pub fn process_exe(process_id: u32) -> io::Result<RegisteredServer> {
    let process = Owned(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process_id) }?);
    let mut buffer = vec![0u16; 32 * 1024];
    let mut length = buffer.len() as u32;
    unsafe { QueryFullProcessImageNameW(process.0, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &mut length) }?;
    describe(Path::new(&String::from_utf16_lossy(&buffer[..length as usize])))
}

/// Read at every connection, so that a new registration is used at once.
pub fn registered() -> Option<RegisteredServer> {
    Some(RegisteredServer { path: value(PATH_VALUE)?, sha256: value(HASH_VALUE)? })
}

fn value(name: PCWSTR) -> Option<String> {
    let mut buffer = vec![0u16; 32 * 1024];
    let mut size = (buffer.len() * 2) as u32;
    unsafe {
        RegGetValueW(HKEY_LOCAL_MACHINE, KEY, name, RRF_RT_REG_SZ, None, Some(buffer.as_mut_ptr().cast()), Some(&mut size))
    }
    .ok()
    .ok()?;
    let length = buffer.iter().position(|&unit| unit == 0)?;
    String::from_utf16(&buffer[..length]).ok()
}

/// `server` becomes the only server that may use the helper.
pub fn register(server: &RegisteredServer) -> io::Result<()> {
    for (name, text) in [(PATH_VALUE, &server.path), (HASH_VALUE, &server.sha256)] {
        let text: Vec<u16> = std::ffi::OsStr::new(text).encode_wide().chain([0]).collect();
        unsafe {
            RegSetKeyValueW(HKEY_LOCAL_MACHINE, KEY, name, REG_SZ.0, Some(text.as_ptr().cast()), (text.len() * 2) as u32)
        }
        .ok()?;
    }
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
    use dm_core::elevated_ipc::is_registered_server;

    #[test]
    fn the_hash_is_sha_256() {
        let path = std::env::temp_dir().join(format!("deskmelt-identity-{}", std::process::id()));
        std::fs::write(&path, "abc").unwrap();
        let described = describe(&path).unwrap();
        assert_eq!(described.sha256, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        // The same file by another spelling of its path.
        let other = std::env::temp_dir().join(".").join(path.file_name().unwrap().to_ascii_uppercase());
        assert_eq!(describe(&other).unwrap().path.to_lowercase(), described.path.to_lowercase());
        std::fs::write(&path, "abd").unwrap();
        let changed = describe(&path).unwrap();
        assert!(!is_registered_server(Some(&described), &changed.path, &changed.sha256));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_process_is_known_by_its_exe() {
        let own = describe(&std::env::current_exe().unwrap()).unwrap();
        assert_eq!(process_exe(std::process::id()).unwrap(), own);
        assert!(process_exe(0).is_err());
    }
}

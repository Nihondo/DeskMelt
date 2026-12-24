//! Windows OS version, architecture and elevation queries shared by the server and client.

use std::ffi::c_void;

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::System::SystemInformation::{
    IMAGE_FILE_MACHINE, IMAGE_FILE_MACHINE_AMD64, IMAGE_FILE_MACHINE_ARM64, IMAGE_FILE_MACHINE_I386,
};
use windows::Win32::System::Threading::{GetCurrentProcess, IsWow64Process2, OpenProcessToken};
use windows::core::{PCWSTR, w};

/// Human-readable OS version and native architecture (for example `Windows 11 24H2 (26100) · x64` or
/// `Windows 11 26H2 (26300) · ARM64 (x64)` when an x64 binary runs under emulation on Windows on ARM).
pub fn os_description() -> String {
    let build = read_current_version_string(w!("CurrentBuildNumber")).and_then(|value| value.trim().parse::<u32>().ok());
    let display = read_current_version_string(w!("DisplayVersion"));
    let arch = native_arch_label();
    dm_core::system_info::format_windows_os(build, display.as_deref(), arch)
}

fn native_arch_label() -> &'static str {
    let mut process = IMAGE_FILE_MACHINE(0);
    let mut native = IMAGE_FILE_MACHINE(0);
    if unsafe { IsWow64Process2(GetCurrentProcess(), &mut process, Some(&mut native)) }.is_ok() {
        return match (native, std::env::consts::ARCH) {
            (IMAGE_FILE_MACHINE_ARM64, "x86_64") => "ARM64 (x64)",
            (IMAGE_FILE_MACHINE_ARM64, _) => "ARM64",
            (IMAGE_FILE_MACHINE_AMD64, _) => "x64",
            (IMAGE_FILE_MACHINE_I386, _) => "x86",
            _ => std::env::consts::ARCH,
        };
    }
    std::env::consts::ARCH
}

/// Whether this process runs with an elevated (Administrator) token.
pub fn is_elevated() -> Option<bool> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).ok()?;
        let mut elevation = TOKEN_ELEVATION::default();
        let mut length = 0u32;
        let result = GetTokenInformation(
            token,
            TokenElevation,
            Some((&mut elevation as *mut TOKEN_ELEVATION).cast::<c_void>()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut length,
        );
        let _ = CloseHandle(token);
        result.ok()?;
        Some(elevation.TokenIsElevated != 0)
    }
}

fn read_current_version_string(name: PCWSTR) -> Option<String> {
    let subkey = w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
    let mut size = 0u32;
    let status = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, subkey, name, RRF_RT_REG_SZ, None, None, Some(&mut size)) };
    if status.is_err() || size < 2 {
        return None;
    }
    let mut wide = vec![0u16; (size as usize).div_ceil(2)];
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            subkey,
            name,
            RRF_RT_REG_SZ,
            None,
            Some(wide.as_mut_ptr().cast::<c_void>()),
            Some(&mut size),
        )
    };
    if status.is_err() {
        return None;
    }
    let len = wide.iter().position(|&unit| unit == 0).unwrap_or(wide.len());
    let text = String::from_utf16_lossy(&wide[..len]).trim().to_string();
    (!text.is_empty()).then_some(text)
}

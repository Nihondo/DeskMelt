//! Secrets in Windows Credential Manager (`KeychainStore` on the Mac): generic credentials of the signed-in user, readable
//! by their processes only. The target names the secret.

use windows::Win32::Foundation::FILETIME;
use windows::Win32::Security::Credentials::{
    CRED_FLAGS, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW, CredWriteW,
};
use windows::core::{HSTRING, PWSTR, Result};

/// The credential target of a server's pairing code (`account` is `host:port`), shared by the client and `deskmelt-mcp`.
pub fn pairing_code_target(account: &str) -> String {
    format!("DeskMeltClient/{account}")
}

pub fn read(target: &str) -> Option<String> {
    let target = HSTRING::from(target);
    let mut credential: *mut CREDENTIALW = std::ptr::null_mut();
    unsafe { CredReadW(&target, CRED_TYPE_GENERIC, None, &mut credential) }.ok()?;
    let secret = unsafe {
        let blob = std::slice::from_raw_parts((*credential).CredentialBlob, (*credential).CredentialBlobSize as usize);
        String::from_utf8(blob.to_vec()).ok()
    };
    unsafe { CredFree(credential as *const _) };
    secret.filter(|secret| !secret.is_empty())
}

pub fn write(target: &str, user: &str, secret: &str) -> Result<()> {
    let target = HSTRING::from(target);
    let user = HSTRING::from(user);
    let mut blob = secret.as_bytes().to_vec();
    let credential = CREDENTIALW {
        Flags: CRED_FLAGS(0),
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(target.as_ptr() as *mut u16),
        Comment: PWSTR::null(),
        LastWritten: FILETIME::default(),
        CredentialBlobSize: blob.len() as u32,
        CredentialBlob: blob.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        AttributeCount: 0,
        Attributes: std::ptr::null_mut(),
        TargetAlias: PWSTR::null(),
        UserName: PWSTR(user.as_ptr() as *mut u16),
    };
    unsafe { CredWriteW(&credential, 0) }
}

pub fn delete(target: &str) {
    let target = HSTRING::from(target);
    let _ = unsafe { CredDeleteW(&target, CRED_TYPE_GENERIC, None) };
}

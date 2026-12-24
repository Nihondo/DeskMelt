//! Known folders of the signed-in user and the Mark of the Web.

use std::path::{Path, PathBuf};

use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{FOLDERID_Downloads, KF_FLAG_DEFAULT, SHGetKnownFolderPath};

/// The user's Downloads folder (it may have been moved), or `Downloads` under the profile.
pub fn downloads() -> PathBuf {
    unsafe {
        if let Ok(path) = SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None) {
            let folder = path.to_string().ok().map(PathBuf::from);
            CoTaskMemFree(Some(path.as_ptr() as *const _));
            if let Some(folder) = folder {
                return folder;
            }
        }
    }
    std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default().join("Downloads")
}

/// A desktop app's toast names it by a path that starts with a known folder's ID in braces
/// (`{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\\WindowsPowerShell\\v1.0\\powershell.exe`): the executable's path in lower
/// case, as `app::Identity` keys apps. None for other user model IDs.
pub fn path_of_aumid(aumid: &str) -> Option<String> {
    let rest = aumid.strip_prefix('{')?;
    let (id, tail) = rest.split_once('}')?;
    if !tail.starts_with('\\') {
        return None;
    }
    let guid = windows::core::GUID::try_from(id).ok()?;
    let folder = unsafe {
        let path = SHGetKnownFolderPath(&guid, KF_FLAG_DEFAULT, None).ok()?;
        let folder = path.to_string().ok();
        CoTaskMemFree(Some(path.as_ptr() as *const _));
        folder?
    };
    Some(format!("{folder}{tail}").to_lowercase())
}

/// Marks a file, or every file below a folder, as coming from the internet zone (`Zone.Identifier`), the way browsers
/// do, so that Windows checks what the user opens from it. Not NTFS, or no access: the files stay unmarked.
pub fn mark_downloaded(path: &Path) {
    if path.is_dir() {
        if let Ok(entries) = std::fs::read_dir(path) {
            for entry in entries.flatten() {
                mark_downloaded(&entry.path());
            }
        }
    } else {
        let mut stream = path.as_os_str().to_os_string();
        stream.push(":Zone.Identifier");
        let _ = std::fs::write(stream, "[ZoneTransfer]\r\nZoneId=3\r\n");
    }
}

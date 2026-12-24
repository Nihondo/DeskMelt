//! The free space of a volume, for the receivers of file transfers (the server and the client, G-84 2026-12-07).

use std::path::Path;

/// Free bytes for the user on the volume that holds `path` (which must exist), if Windows tells.
pub fn free_bytes(path: &Path) -> Option<u64> {
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows::core::HSTRING;

    let mut free = 0u64;
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(path.as_os_str()), Some(&mut free), None, None).ok()? };
    Some(free)
}

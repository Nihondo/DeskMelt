//! One server per instance name in a signed-in session. The port used to stop a second copy (its bind failed and it quit);
//! now that a server whose port is taken by another program stays in the tray and says so (like the Mac server), a
//! named mutex does it instead.

use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows::Win32::System::Threading::CreateMutexW;
use windows::core::HSTRING;

/// Held while the server runs; the mutex goes with the process.
pub struct InstanceLock(HANDLE);

impl Drop for InstanceLock {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// The lock of `folder_name` (`InstanceArguments::folder_name`), or `None` when another copy of the same server holds it.
/// A mutex that cannot be made at all is no reason to stop: the server runs without the lock.
pub fn claim(folder_name: &str) -> Option<Option<InstanceLock>> {
    // A mutex name tells case apart and takes no backslash after its namespace; folder names do neither (review P3).
    let name = HSTRING::from(format!("Local\\DeskMelt.Server.{}", folder_name.to_lowercase().replace('\\', "_")));
    match unsafe { CreateMutexW(None, false, &name) } {
        Ok(handle) => {
            if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
                unsafe {
                    let _ = CloseHandle(handle);
                }
                None
            } else {
                Some(Some(InstanceLock(handle)))
            }
        }
        Err(_) => Some(None),
    }
}

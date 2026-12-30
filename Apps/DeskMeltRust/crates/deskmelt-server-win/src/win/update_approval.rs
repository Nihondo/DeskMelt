//! When the server quits for an update on a PC with the input service (W-136). The server is in Program Files there, so its
//! installer asks for an administrator first, and that prompt may never be answered: at the PC nobody is there, or a connected
//! device that could answer it needs this very server. So the server goes on until the installer says that it may replace it
//! (`TellTheServer` of `packaging/windows/deskmelt.nsi`), and simply stays when it was refused.

use std::thread;

use dm_win::elevated_permission::server_folder;
use windows::Win32::Foundation::WAIT_OBJECT_0;
use windows::Win32::System::Threading::{CreateEventW, INFINITE, WaitForSingleObject};
use windows::core::w;

use crate::log;

/// Whether this copy is the one in Program Files.
pub fn is_needed() -> bool {
    let own = std::env::current_exe().and_then(|exe| exe.canonicalize());
    let folder = server_folder().and_then(|folder| folder.canonicalize());
    matches!((own, folder), (Ok(own), Ok(folder)) if own.parent() == Some(&folder))
}

/// Calls `quit` on another thread once an installer that an administrator approved waits for this server to end.
pub fn watch(quit: fn()) {
    let event = match unsafe { CreateEventW(None, false, false, w!("Local\\DeskMelt.Server.UpdateApproved")) } {
        Ok(event) => event.0 as isize,
        Err(error) => {
            log!("updates cannot replace this server while it runs: {error}");
            return;
        }
    };
    thread::spawn(move || {
        let event = windows::Win32::Foundation::HANDLE(event as *mut _);
        if unsafe { WaitForSingleObject(event, INFINITE) } == WAIT_OBJECT_0 {
            log!("the update was approved; quitting");
            quit();
        }
    });
}

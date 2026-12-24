//! Window pictures (Remote › Copy / Save Window Picture on the Mac): the PNG the server offers after
//! `requestScreenshot` is received by the connection (`dm_client_core::connection`, staged under
//! `%LOCALAPPDATA%\DeskMelt\Client\Incoming`), then put on the clipboard or saved in Pictures\DeskMelt (and shown in
//! Explorer). What came is handed over on the connection's driver thread, which does all of this; the clipboard write
//! goes to the UI thread like any clipboard write.

use std::fs;
use std::path::PathBuf;

use dm_client_core::connection::{Output, PictureAction};
use dm_client_core::driver::{DriverEvent, Handle};
use dm_protocol::{ClipboardContent, ClipboardRepresentation};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Shell::{FOLDERID_Pictures, KF_FLAG_DEFAULT, SHGetKnownFolderPath, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowThreadProcessId, MB_ICONWARNING, MB_OK, MessageBoxW, SW_SHOWNORMAL,
};
use windows::Win32::System::Diagnostics::Debug::MessageBeep;
use windows::core::{HSTRING, PCWSTR, w};

fn incoming_folder() -> PathBuf {
    crate::store::local().join("Incoming")
}

/// Where the files `connection`'s server sends are staged (`ClientIdentity::incoming_root`): one folder per transfer
/// under it, made by the connection.
pub fn incoming_root(connection: u32) -> PathBuf {
    incoming_folder().join(connection.to_string())
}

/// At start: what an earlier run left in the staging folder (files of drags out are kept while the drag may still ask
/// for them) goes.
pub fn clean_stale() {
    let _ = fs::remove_dir_all(incoming_folder());
}

/// The files of a drag out are in, or will not come: the drop that waits for them on the UI thread is released.
pub fn drag_out_received(connection: u32, handle: &Handle, drag_id: u32, result: Result<Vec<PathBuf>, String>) {
    match &result {
        Ok(paths) => dm_win::log!("connection {connection}: the files of drag {drag_id} arrived ({} item(s))", paths.len()),
        Err(reason) => dm_win::log!("connection {connection}: the files of drag {drag_id} will not come: {reason}"),
    }
    dm_client_core::dragout::finished(connection, drag_id, result);
    handle.call(move |c| c.drag_out_done(drag_id));
}

/// The picture is in (`None`: the staged file could not be read).
pub fn picture_received(connection: u32, handle: &Handle, action: PictureAction, png: Option<Vec<u8>>) {
    match png {
        Some(png) => deliver(connection, handle, action, png),
        None => failed(connection, handle, "The picture did not arrive.".into()),
    }
}

/// The picture will not come.
pub fn picture_failed(connection: u32, handle: &Handle, reason: String) {
    dm_win::log!("connection {connection}: window picture failed: {reason}");
    failed(connection, handle, reason);
}

/// The connection ended: nothing more arrives for its drags.
pub fn forget(connection: u32) {
    dm_client_core::dragout::connection_ended(connection);
}

/// The picture could not be received or kept: the connection keeps the reason (the main window shows it), and the UI thread
/// says so in an alert, as the Mac client does (`showScreenshotFailure`, W-78).
fn failed(connection: u32, handle: &Handle, reason: String) {
    crate::app::post_to_ui(connection, DriverEvent::Output(Output::ScreenshotFailed { request_id: 0, reason: reason.clone() }));
    handle.call(move |c| c.picture_failed(reason));
}

/// The alert of a picture that could not be taken, over the window the user is in when it is ours. UI thread.
pub fn show_failure(reason: &str) {
    let foreground = unsafe { GetForegroundWindow() };
    let mut process = 0u32;
    unsafe { GetWindowThreadProcessId(foreground, Some(&mut process)) };
    let owner = (!foreground.is_invalid() && process == unsafe { GetCurrentProcessId() }).then_some(foreground);
    let title = HSTRING::from(dm_client_core::localized::tr(crate::add_server::language(), "The window picture could not be taken."));
    let text = HSTRING::from(reason);
    unsafe {
        MessageBoxW(owner, PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), MB_OK | MB_ICONWARNING);
    }
}

fn deliver(connection: u32, handle: &Handle, action: PictureAction, png: Vec<u8>) {
    match action {
        PictureAction::Copy => {
            let content = ClipboardContent { representations: vec![ClipboardRepresentation { uti: dm_core::clipboard::PNG.into(), data: png }] };
            crate::app::post_to_ui(connection, DriverEvent::Output(Output::Clipboard(content)));
            dm_win::log!("connection {connection}: window picture copied");
        }
        PictureAction::Save { name } => match save(&png, &name) {
            Ok(path) => {
                dm_win::log!("connection {connection}: window picture saved as {}", path.display());
                // The Mac client plays a sound when the picture is taken.
                unsafe {
                    let _ = MessageBeep(MB_OK);
                }
                reveal(&path);
            }
            Err(error) => failed(connection, handle, format!("Cannot save the picture: {error}")),
        },
    }
}

fn pictures_folder() -> Option<PathBuf> {
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_Pictures, KF_FLAG_DEFAULT, None).ok()?;
        let text = path.to_string().ok();
        CoTaskMemFree(Some(path.0.cast()));
        text.map(PathBuf::from)
    }
}

/// `Pictures\DeskMelt\DeskMelt Notes 2026-11-05 17.30.12.png` (the window's name, as the Mac client's file has it), numbered
/// when it exists. The folder is Windows' own Pictures folder rather than the Mac's `~/Pictures`.
fn save(png: &[u8], name: &str) -> std::io::Result<PathBuf> {
    let folder = pictures_folder().unwrap_or_else(crate::store::local).join("DeskMelt");
    fs::create_dir_all(&folder)?;
    let now = unsafe { GetLocalTime() };
    let stem = dm_client_core::picture_name::picture_file_stem(name, [now.wYear, now.wMonth, now.wDay, now.wHour, now.wMinute, now.wSecond]);
    let mut path = folder.join(format!("{stem}.png"));
    for number in 2.. {
        if !path.exists() {
            break;
        }
        path = folder.join(format!("{stem} {number}.png"));
    }
    fs::write(&path, png)?;
    Ok(path)
}

/// Shows the file in Explorer.
fn reveal(path: &std::path::Path) {
    let arguments = HSTRING::from(format!("/select,\"{}\"", path.display()));
    unsafe {
        ShellExecuteW(None, w!("open"), w!("explorer.exe"), PCWSTR(arguments.as_ptr()), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

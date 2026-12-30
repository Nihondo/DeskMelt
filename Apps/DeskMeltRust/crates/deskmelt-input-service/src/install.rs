//! Installing and removing the service, by an elevated process (the installer, W-136 Phase 3). The exe that runs as SYSTEM and
//! its log are in Program Files, where only administrators can write.

use std::fs::OpenOptions;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use dm_win::elevated_permission::{SERVICE_EXE as EXE, server_folder, service_folder as folder};
use dm_win::log;
use windows::Win32::Foundation::{ERROR_SERVICE_ALREADY_RUNNING, ERROR_SERVICE_DOES_NOT_EXIST, ERROR_SERVICE_NOT_ACTIVE};
use windows::Win32::Storage::FileSystem::{MOVEFILE_DELAY_UNTIL_REBOOT, MoveFileExW};
use windows::Win32::System::Services::{
    ChangeServiceConfig2W, ChangeServiceConfigW, CloseServiceHandle, ControlService, CreateServiceW, DeleteService,
    OpenSCManagerW, OpenServiceW, QueryServiceStatus, SC_ACTION, SC_ACTION_RESTART, SC_HANDLE, SC_MANAGER_ALL_ACCESS,
    SERVICE_ALL_ACCESS, SERVICE_AUTO_START, SERVICE_CONFIG_DESCRIPTION, SERVICE_CONFIG_FAILURE_ACTIONS, SERVICE_CONTROL_STOP,
    SERVICE_DESCRIPTIONW, SERVICE_ERROR_NORMAL, SERVICE_FAILURE_ACTIONSW, SERVICE_RUNNING, SERVICE_STATUS,
    SERVICE_STATUS_CURRENT_STATE, SERVICE_STOPPED, SERVICE_WIN32_OWN_PROCESS, StartServiceW,
};
use windows::core::{HSTRING, PCWSTR, PWSTR};

use crate::{identity, service};

/// What the installer puts into the server's folder (`packaging/windows/deskmelt.nsi`).
const SERVER_FILES: [&str; 2] = ["deskmelt-server.exe", "WinSparkle.dll"];
const LOG: &str = "input-service.log";
const LARGEST_LOG: u64 = 1024 * 1024;
const DISPLAY_NAME: &str = "DeskMelt Input Service";
const DESCRIPTION: &str = "Lets the DeskMelt Server of the signed-in user control windows of apps that run as administrator, \
    when its settings allow that.";

/// The service and the helper write to one file; it starts again when the service starts with a large one.
pub fn open_log() {
    let Ok(folder) = folder() else { return };
    let path = folder.join(LOG);
    if std::fs::metadata(&path).is_ok_and(|metadata| metadata.len() > LARGEST_LOG) {
        let _ = std::fs::rename(&path, path.with_extension("old.log"));
    }
    dm_win::log::open(&path);
}

struct Handle(SC_HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { CloseServiceHandle(self.0) };
    }
}

fn manager() -> io::Result<Handle> {
    Ok(Handle(unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_ALL_ACCESS) }?))
}

fn installed(manager: &Handle) -> io::Result<Option<Handle>> {
    match unsafe { OpenServiceW(manager.0, &HSTRING::from(service::NAME), SERVICE_ALL_ACCESS) } {
        Ok(handle) => Ok(Some(Handle(handle))),
        Err(error) if error.code() == ERROR_SERVICE_DOES_NOT_EXIST.to_hresult() => Ok(None),
        Err(error) => Err(error.into()),
    }
}

pub fn require_elevation() -> io::Result<()> {
    match dm_win::system_info::is_elevated() {
        Some(true) => Ok(()),
        _ => Err(io::Error::new(io::ErrorKind::PermissionDenied, "run as administrator")),
    }
}

fn wait_for(service: &Handle, state: SERVICE_STATUS_CURRENT_STATE) -> io::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let mut status = SERVICE_STATUS::default();
        unsafe { QueryServiceStatus(service.0, &mut status) }?;
        if status.dwCurrentState == state {
            return Ok(());
        }
        // A start that failed is stopped again, not running later.
        let has_failed = state == SERVICE_RUNNING && status.dwCurrentState == SERVICE_STOPPED;
        if has_failed || Instant::now() >= deadline {
            return Err(io::Error::other(format!("the service is in state {} (wanted {})", status.dwCurrentState.0, state.0)));
        }
        thread::sleep(Duration::from_millis(100));
    }
}

fn stop(service: &Handle) -> io::Result<()> {
    let mut status = SERVICE_STATUS::default();
    match unsafe { ControlService(service.0, SERVICE_CONTROL_STOP, &mut status) } {
        Ok(()) => wait_for(service, SERVICE_STOPPED),
        Err(error) if error.code() == ERROR_SERVICE_NOT_ACTIVE.to_hresult() => Ok(()),
        Err(error) => Err(error.into()),
    }
}

/// Installs the service or brings an installed one up to date, for the server exe at `server`. An update keeps the permission
/// (`dm_win::elevated_permission`).
pub fn install(server: &Path) -> io::Result<()> {
    require_elevation()?;
    // Read first: with a wrong path the service stays as it is.
    let server = identity::server_path(server)?;
    let manager = manager()?;
    let existing = installed(&manager)?;
    if let Some(service) = &existing {
        stop(service)?;
    }
    let folder = folder()?;
    std::fs::create_dir_all(&folder)?;
    let exe = folder.join(EXE);
    copy_self(&exe)?;
    identity::register(&server)?;
    let command = HSTRING::from(format!("\"{}\"", exe.display()));
    let service = match existing {
        Some(service) => {
            unsafe {
                ChangeServiceConfigW(
                    service.0,
                    SERVICE_WIN32_OWN_PROCESS,
                    SERVICE_AUTO_START,
                    SERVICE_ERROR_NORMAL,
                    &command,
                    PCWSTR::null(),
                    None,
                    PCWSTR::null(),
                    &HSTRING::from("LocalSystem"),
                    PCWSTR::null(),
                    &HSTRING::from(DISPLAY_NAME),
                )
            }?;
            service
        }
        None => Handle(unsafe {
            CreateServiceW(
                manager.0,
                &HSTRING::from(service::NAME),
                &HSTRING::from(DISPLAY_NAME),
                SERVICE_ALL_ACCESS,
                SERVICE_WIN32_OWN_PROCESS,
                SERVICE_AUTO_START,
                SERVICE_ERROR_NORMAL,
                &command,
                PCWSTR::null(),
                None,
                PCWSTR::null(),
                // No account: LocalSystem.
                PCWSTR::null(),
                PCWSTR::null(),
            )
        }?),
    };
    describe_service(&service)?;
    match unsafe { StartServiceW(service.0, None) } {
        Err(error) if error.code() != ERROR_SERVICE_ALREADY_RUNNING.to_hresult() => return Err(error.into()),
        _ => {}
    }
    wait_for(&service, SERVICE_RUNNING)?;
    log!("input service: installed for {server}");
    Ok(())
}

fn describe_service(service: &Handle) -> io::Result<()> {
    let mut text: Vec<u16> = DESCRIPTION.encode_utf16().chain([0]).collect();
    let description = SERVICE_DESCRIPTIONW { lpDescription: PWSTR(text.as_mut_ptr()) };
    let mut actions = [SC_ACTION { Type: SC_ACTION_RESTART, Delay: 5000 }; 3];
    let failure = SERVICE_FAILURE_ACTIONSW {
        dwResetPeriod: 24 * 60 * 60,
        cActions: actions.len() as u32,
        lpsaActions: actions.as_mut_ptr(),
        ..Default::default()
    };
    unsafe {
        ChangeServiceConfig2W(service.0, SERVICE_CONFIG_DESCRIPTION, Some((&raw const description).cast()))?;
        ChangeServiceConfig2W(service.0, SERVICE_CONFIG_FAILURE_ACTIONS, Some((&raw const failure).cast()))?;
    }
    Ok(())
}

/// Copies this exe to `target`, unless it runs from there. The old one can stay locked for a moment after the service ended.
fn copy_self(target: &Path) -> io::Result<()> {
    let own = std::env::current_exe()?;
    if target.exists() && own.canonicalize()? == target.canonicalize()? {
        return Ok(());
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match std::fs::copy(&own, target) {
            Ok(_) => return Ok(()),
            Err(error) if Instant::now() >= deadline => return Err(error),
            Err(_) => thread::sleep(Duration::from_millis(200)),
        }
    }
}

/// Removes everything `install` made, and the server that the installer put into Program Files for it; no error when nothing
/// is installed. The server must have ended.
pub fn uninstall() -> io::Result<()> {
    require_elevation()?;
    // Before anything is changed: it may also run in the session of another user.
    wait_until_ended(&server_folder()?.join(SERVER_FILES[0]))?;
    let manager = manager()?;
    if let Some(service) = installed(&manager)? {
        stop(&service)?;
        unsafe { DeleteService(service.0) }?;
    }
    identity::unregister()?;
    let server_folder = server_folder()?;
    remove_files(&server_folder, SERVER_FILES.map(|name| server_folder.join(name)).to_vec());
    let folder = folder()?;
    let mut files = vec![folder.join(LOG), folder.join(LOG).with_extension("old.log"), folder.join(EXE)];
    files.extend(move_self_away(&folder));
    remove_files(&folder, files);
    log!("input service: removed");
    Ok(())
}

/// Fails when the program is still running after a moment: Windows opens its file for reading only.
fn wait_until_ended(exe: &Path) -> io::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        match OpenOptions::new().append(true).open(exe) {
            Ok(_) => return Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) if Instant::now() >= deadline => {
                return Err(io::Error::other(format!("{} is running ({error})", exe.display())));
            }
            Err(_) => thread::sleep(Duration::from_millis(200)),
        }
    }
}

/// The new path of this exe, when it runs as the installed one: Windows cannot delete a running program, but can rename it.
/// Under a name of its own it can wait for the next start of Windows without taking a service installed again before that along.
fn move_self_away(folder: &Path) -> Option<PathBuf> {
    let own = std::env::current_exe().ok()?.canonicalize().ok()?;
    if own != folder.join(EXE).canonicalize().ok()? {
        return None;
    }
    let since_1970 = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
    let away = folder.join(format!("{EXE}.{}.old", since_1970.as_millis()));
    std::fs::rename(own, &away).ok()?;
    Some(away)
}

/// `files` of `folder`, by name, and the folder once it is empty. What cannot go now goes at the next start of Windows.
fn remove_files(folder: &Path, files: Vec<PathBuf>) {
    // An exe can stay locked for a moment after its process ended.
    let deadline = Instant::now() + Duration::from_secs(3);
    for path in files.iter().filter(|path| path.exists()) {
        while std::fs::remove_file(path).is_err() {
            if Instant::now() >= deadline {
                remove_at_restart(path);
                break;
            }
            thread::sleep(Duration::from_millis(200));
        }
    }
    // Only when empty: `…\DeskMelt` may hold other things.
    for folder in [Some(folder), folder.parent()].into_iter().flatten() {
        if folder.exists() && std::fs::remove_dir(folder).is_err() && files.iter().any(|file| file.exists()) {
            remove_at_restart(folder);
        }
    }
}

fn remove_at_restart(path: &Path) {
    let _ = unsafe { MoveFileExW(&HSTRING::from(path), PCWSTR::null(), MOVEFILE_DELAY_UNTIL_REBOOT) };
}

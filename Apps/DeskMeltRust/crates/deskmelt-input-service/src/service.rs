//! The service: keeps one helper running in the session at the PC's screen, for the user signed in there. It takes no requests
//! itself. The helper is in a job that ends it together with the service.

use std::ffi::c_void;
use std::io;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use dm_win::log;
use dm_win::pipe::{Owned, sid_text};
use windows::Win32::Foundation::{ERROR_CALL_NOT_IMPLEMENTED, HANDLE, NO_ERROR, WAIT_OBJECT_0};
use windows::Win32::Security::{
    CreateRestrictedToken, DISABLE_MAX_PRIVILEGE, DuplicateTokenEx, GetTokenInformation, SecurityImpersonation,
    SetTokenInformation, TOKEN_ACCESS_MASK, TOKEN_ALL_ACCESS, TOKEN_USER, TokenPrimary, TokenSessionId, TokenUser,
};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject,
};
use windows::Win32::System::RemoteDesktop::{WTSGetActiveConsoleSessionId, WTSQueryUserToken};
use windows::Win32::System::Services::{
    RegisterServiceCtrlHandlerExW, SERVICE_ACCEPT_SESSIONCHANGE, SERVICE_ACCEPT_SHUTDOWN, SERVICE_ACCEPT_STOP,
    SERVICE_CONTROL_INTERROGATE, SERVICE_CONTROL_SESSIONCHANGE, SERVICE_CONTROL_SHUTDOWN, SERVICE_CONTROL_STOP, SERVICE_RUNNING,
    SERVICE_START_PENDING, SERVICE_STATUS, SERVICE_STATUS_CURRENT_STATE, SERVICE_STATUS_HANDLE, SERVICE_STOP_PENDING,
    SERVICE_STOPPED, SERVICE_TABLE_ENTRYW, SERVICE_WIN32_OWN_PROCESS, SetServiceStatus, StartServiceCtrlDispatcherW,
};
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_SUSPENDED, CreateEventW, CreateProcessAsUserW, GetCurrentProcess, OpenProcessToken,
    PROCESS_INFORMATION, ResumeThread, STARTUPINFOW, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
};
use windows::core::{HSTRING, PCWSTR, PWSTR};

use crate::placement::{Backoff, Placement, Step, step};

pub const NAME: &str = "DeskMeltInputService";
/// Sign-ins and switches of the user are told by Windows; this is only in case one was missed.
const LOOK_AGAIN: Duration = Duration::from_secs(15);

struct Events {
    stop: Owned,
    /// The sessions changed.
    wake: Owned,
}

// Events are set and waited for on any thread.
unsafe impl Sync for Events {}

static EVENTS: OnceLock<Events> = OnceLock::new();

/// Called by Windows (the service control manager) with no arguments; fails at once for anybody else.
pub fn run() -> io::Result<()> {
    let mut name: Vec<u16> = NAME.encode_utf16().chain([0]).collect();
    let table = [
        SERVICE_TABLE_ENTRYW { lpServiceName: PWSTR(name.as_mut_ptr()), lpServiceProc: Some(service_main) },
        SERVICE_TABLE_ENTRYW::default(),
    ];
    unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) }
        .map_err(|error| io::Error::other(format!("{error}\n{}", crate::arguments::USAGE)))
}

unsafe extern "system" fn service_main(_count: u32, _arguments: *mut PWSTR) {
    let event = |manual| unsafe { CreateEventW(None, manual, false, None) }.map(Owned);
    let (Ok(stop), Ok(wake)) = (event(true), event(false)) else { return };
    let events = EVENTS.get_or_init(|| Events { stop, wake });
    let status = match unsafe { RegisterServiceCtrlHandlerExW(&HSTRING::from(NAME), Some(control), None) } {
        Ok(status) => status,
        Err(error) => return log!("service: no control handler: {error}"),
    };
    report(status, SERVICE_START_PENDING);
    log!("service: {} starting", env!("CARGO_PKG_VERSION"));
    report(status, SERVICE_RUNNING);
    supervise(events);
    report(status, SERVICE_STOP_PENDING);
    log!("service: stopped");
    report(status, SERVICE_STOPPED);
}

fn report(handle: SERVICE_STATUS_HANDLE, state: SERVICE_STATUS_CURRENT_STATE) {
    let accepted = if state == SERVICE_RUNNING {
        SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN | SERVICE_ACCEPT_SESSIONCHANGE
    } else {
        0
    };
    let is_pending = state == SERVICE_START_PENDING || state == SERVICE_STOP_PENDING;
    let status = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: accepted,
        dwWaitHint: if is_pending { 5000 } else { 0 },
        ..Default::default()
    };
    if let Err(error) = unsafe { SetServiceStatus(handle, &status) } {
        log!("service: cannot report its state: {error}");
    }
}

unsafe extern "system" fn control(control: u32, _event: u32, _data: *mut c_void, _context: *mut c_void) -> u32 {
    let Some(events) = EVENTS.get() else { return NO_ERROR.0 };
    let event = match control {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => &events.stop,
        SERVICE_CONTROL_SESSIONCHANGE => &events.wake,
        SERVICE_CONTROL_INTERROGATE => return NO_ERROR.0,
        _ => return ERROR_CALL_NOT_IMPLEMENTED.0,
    };
    let _ = unsafe { SetEvent(event.0) };
    NO_ERROR.0
}

fn supervise(events: &Events) {
    let mut helper: Option<Helper> = None;
    let mut backoff = Backoff::default();
    let mut not_before = Instant::now();
    loop {
        if let Some(ended) = helper.take_if(|helper| helper.has_ended()) {
            let wait = backoff.failed(ended.started.elapsed());
            log!("service: the helper ended by itself; again in {} s", wait.as_secs());
            not_before = Instant::now() + wait;
        }
        match step(helper.as_ref().map(|helper| &helper.placement), wanted()) {
            Step::Keep => {}
            Step::Stop => {
                log!("service: nobody is signed in at the screen; the helper ends");
                helper = None;
            }
            Step::Start(placement) => {
                // The old one first: its pipe may have the same name.
                drop(helper.take());
                if Instant::now() >= not_before {
                    match Helper::start(placement) {
                        Ok(started) => helper = Some(started),
                        Err(error) => {
                            let wait = backoff.failed(Duration::ZERO);
                            log!("service: cannot start the helper: {error}; again in {} s", wait.as_secs());
                            not_before = Instant::now() + wait;
                        }
                    }
                }
            }
        }
        let mut handles = vec![events.stop.0, events.wake.0];
        handles.extend(helper.as_ref().map(|helper| helper.process.0));
        let pause = match not_before.checked_duration_since(Instant::now()) {
            Some(rest) if helper.is_none() => rest.clamp(Duration::from_millis(100), LOOK_AGAIN),
            _ => LOOK_AGAIN,
        };
        if unsafe { WaitForMultipleObjects(&handles, false, pause.as_millis() as u32) } == WAIT_OBJECT_0 {
            return;
        }
    }
}

/// The session at the screen with its user; None while nobody is signed in there.
fn wanted() -> Option<Placement> {
    let session = unsafe { WTSGetActiveConsoleSessionId() };
    if session == 0 || session == u32::MAX {
        return None;
    }
    let mut token = HANDLE::default();
    unsafe { WTSQueryUserToken(session, &mut token) }.ok()?;
    let user_sid = user_sid(&Owned(token)).ok()?;
    Some(Placement { session, user_sid })
}

pub fn current_token() -> io::Result<Owned> {
    let mut token = HANDLE::default();
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_ALL_ACCESS, &mut token) }?;
    Ok(Owned(token))
}

pub fn user_sid(token: &Owned) -> io::Result<String> {
    // TOKEN_USER and the SID it points to (at most 68 bytes), aligned for the pointer.
    let mut buffer = [0u64; 32];
    let mut length = 0;
    unsafe {
        GetTokenInformation(token.0, TokenUser, Some(buffer.as_mut_ptr().cast()), size_of_val(&buffer) as u32, &mut length)
    }?;
    sid_text(unsafe { &*buffer.as_ptr().cast::<TOKEN_USER>() }.User.Sid)
}

struct Helper {
    placement: Placement,
    process: Owned,
    job: Owned,
    started: Instant,
}

impl Helper {
    /// This exe as SYSTEM in the user's session, on their desktop. Its token is the service's own with the session changed and
    /// every privilege but the one for passing through folders taken away: it opens a pipe and sends input, nothing more.
    fn start(placement: Placement) -> io::Result<Self> {
        let own = current_token()?;
        let mut copy = HANDLE::default();
        unsafe { DuplicateTokenEx(own.0, TOKEN_ACCESS_MASK(0), None, SecurityImpersonation, TokenPrimary, &mut copy) }?;
        let copy = Owned(copy);
        unsafe {
            SetTokenInformation(copy.0, TokenSessionId, (&raw const placement.session).cast(), size_of::<u32>() as u32)
        }?;
        let mut token = HANDLE::default();
        unsafe { CreateRestrictedToken(copy.0, DISABLE_MAX_PRIVILEGE, None, None, None, &mut token) }?;
        let token = Owned(token);

        let job = Owned(unsafe { CreateJobObjectW(None, PCWSTR::null()) }?);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        unsafe {
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        }?;

        let exe = std::env::current_exe()?;
        let command = format!("\"{}\" --helper {} {}", exe.display(), placement.session, placement.user_sid);
        let mut command: Vec<u16> = command.encode_utf16().chain([0]).collect();
        let mut desktop: Vec<u16> = r"WinSta0\Default".encode_utf16().chain([0]).collect();
        let startup = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            lpDesktop: PWSTR(desktop.as_mut_ptr()),
            ..Default::default()
        };
        let mut information = PROCESS_INFORMATION::default();
        unsafe {
            CreateProcessAsUserW(
                Some(token.0),
                &HSTRING::from(exe.as_path()),
                Some(PWSTR(command.as_mut_ptr())),
                None,
                None,
                false,
                // Not a single instruction before it is in the job.
                CREATE_SUSPENDED | CREATE_NO_WINDOW,
                None,
                PCWSTR::null(),
                &startup,
                &mut information,
            )
        }?;
        let (process, thread) = (Owned(information.hProcess), Owned(information.hThread));
        if let Err(error) = unsafe { AssignProcessToJobObject(job.0, process.0) } {
            let _ = unsafe { windows::Win32::System::Threading::TerminateProcess(process.0, 1) };
            return Err(error.into());
        }
        unsafe { ResumeThread(thread.0) };
        log!("service: helper {} started in session {}", information.dwProcessId, placement.session);
        Ok(Self { placement, process, job, started: Instant::now() })
    }

    fn has_ended(&self) -> bool {
        unsafe { WaitForSingleObject(self.process.0, 0) == WAIT_OBJECT_0 }
    }
}

impl Drop for Helper {
    /// Ends the helper and waits until it is gone, so that the next one can take the name of its pipe.
    fn drop(&mut self) {
        unsafe {
            let _ = TerminateJobObject(self.job.0, 0);
            WaitForSingleObject(self.process.0, 2000);
        }
    }
}

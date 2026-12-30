//! The helper: SYSTEM, in the session at the PC's screen, started by the service. It listens on the session's pipe and puts the
//! registered server's input into the user's desktop. Being SYSTEM, its input also reaches windows of apps that run as
//! administrator; on the secure desktop (a User Account Control prompt, the lock screen) `SendInput` fails here as it does in
//! the server, since this thread stays on the user's desktop.
//!
//! What is typed is never logged: only who connected, who was refused, and how much was asked.

use std::io;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::Duration;

use dm_core::elevated_ipc::{self, Request, Response, SYSTEM_SID, VERSION, is_registered_server};
use dm_win::elevated_input::{current_session, from_wire};
use dm_win::input;
use dm_win::log;
use dm_win::pipe::{Listener, Pipe};
use windows::Win32::Foundation::{GetLastError, HWND, SetLastError, WIN32_ERROR};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;

use crate::identity;
use crate::placement::Placement;
use crate::service::{current_token, user_sid};

/// For the parts of a message once it began, and for the server to take an answer.
const TRANSFER_TIMEOUT: Duration = Duration::from_secs(2);

/// Runs until the service ends it.
pub fn run(placement: &Placement) -> io::Result<()> {
    if user_sid(&current_token()?)? != SYSTEM_SID || current_session() != Some(placement.session) {
        return Err(io::Error::other("the helper is started by the service only"));
    }
    let security = elevated_ipc::pipe_security(&placement.user_sid).ok_or_else(|| io::Error::other("not a SID"))?;
    let mut listener = Listener::new(&elevated_ipc::pipe_name(placement.session), &security)?;
    log!("helper: listening in session {}", placement.session);
    loop {
        match listener.accept() {
            Ok(pipe) => {
                let session = placement.session;
                thread::spawn(move || serve(&pipe, session));
            }
            Err(error) => {
                log!("helper: cannot take a connection: {error}");
                thread::sleep(Duration::from_millis(200));
            }
        }
    }
}

/// The process at the other end, if it is the registered server in this session.
fn check_peer(pipe: &Pipe, session: u32) -> Result<u32, (u32, String)> {
    let process_id = pipe.client_process_id().map_err(|error| (0, error.to_string()))?;
    let refuse = |reason: String| (process_id, reason);
    let mut peer_session = u32::MAX;
    unsafe { ProcessIdToSessionId(process_id, &mut peer_session) }.map_err(|error| refuse(error.to_string()))?;
    if peer_session != session {
        return Err(refuse(format!("it is in session {peer_session}")));
    }
    let exe = identity::process_exe(process_id).map_err(|error| refuse(error.to_string()))?;
    if !is_registered_server(identity::registered().as_ref(), &exe.path, &exe.sha256) {
        return Err(refuse(format!("{} is not the registered server", exe.path)));
    }
    Ok(process_id)
}

fn serve(pipe: &Pipe, session: u32) {
    /// The last process refused: one that tries again and again gets one line.
    static LAST_REFUSED: AtomicU32 = AtomicU32::new(u32::MAX);
    let process_id = match check_peer(pipe, session) {
        Ok(process_id) => process_id,
        Err((process_id, reason)) => {
            if LAST_REFUSED.swap(process_id, Ordering::Relaxed) != process_id {
                log!("helper: refused process {process_id}: {reason}");
            }
            return;
        }
    };
    let is_greeted = matches!(pipe.read(Some(TRANSFER_TIMEOUT), TRANSFER_TIMEOUT), Ok(Request::Hello { version: VERSION }))
        && pipe.write(&Response::Hello { version: VERSION, session }, TRANSFER_TIMEOUT).is_ok();
    if !is_greeted {
        log!("helper: process {process_id} speaks another version");
        return;
    }
    log!("helper: server process {process_id} connected");
    let (mut fronts, mut events) = (0u64, 0u64);
    let end = loop {
        let request: Request = match pipe.read(None, TRANSFER_TIMEOUT) {
            Ok(request) => request,
            Err(error) => break error.to_string(),
        };
        if !request.is_acceptable() {
            break "a request out of bounds".into();
        }
        match &request {
            Request::Foreground { .. } => fronts += 1,
            Request::Inject { inputs } => events += inputs.len() as u64,
            _ => {}
        }
        if let Err(error) = pipe.write(&carry_out(request, session), TRANSFER_TIMEOUT) {
            break error.to_string();
        }
    };
    log!("helper: server process {process_id} gone ({end}); {events} events, {fronts} windows brought to the front");
}

fn carry_out(request: Request, session: u32) -> Response {
    let window = |value: u64| HWND(value as usize as *mut _);
    match request {
        Request::Hello { .. } => Response::Hello { version: VERSION, session },
        Request::Foreground { window: value, method, timeout_ms } => {
            let elapsed = input::bring_to_front(window(value), method.into(), Duration::from_millis(u64::from(timeout_ms)));
            Response::Foreground { elapsed_ms: elapsed.map(|elapsed| elapsed.as_millis() as u32) }
        }
        Request::Inject { inputs } => {
            let inputs: Vec<_> = inputs.into_iter().map(from_wire).collect();
            unsafe { SetLastError(WIN32_ERROR(0)) };
            let count = input::send(&inputs);
            let error = if (count as usize) < inputs.len() { unsafe { GetLastError() }.0 } else { 0 };
            Response::Injected { count, error }
        }
        Request::InputMethod { window: value, open: None } => {
            Response::InputMethod { is_open: input::input_method_open(window(value)) }
        }
        Request::InputMethod { window: value, open: Some(is_open) } => {
            input::set_input_method_open(window(value), is_open);
            Response::InputMethod { is_open: None }
        }
    }
}

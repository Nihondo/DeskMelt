//! The server's side of the elevated input helper (W-136): the same calls as `input`, carried out by the helper of
//! `deskmelt-input-service`, whose input also reaches windows of apps that run as administrator. Windows drops the server's
//! own input there without an error (UIPI, W-45). It also reaches a User Account Control prompt (`send_to_prompt`).

use std::cell::{Cell, RefCell};
use std::io;
use std::time::{Duration, Instant};

use dm_core::elevated_control::HelperPresence;
use dm_core::elevated_ipc::{
    self, Desktop, MAX_FOREGROUND_WAIT, MAX_INPUTS, Request, Response, VERSION, WireFocusMethod, WireInput,
};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT, MOUSE_EVENT_FLAGS, MOUSEINPUT, VIRTUAL_KEY,
};

use crate::elevated_permission;
use crate::input::{FocusMethod, InputSink};
use crate::log;
use crate::pipe::{self, Pipe};

/// How long an answer may take beyond the work itself.
const ANSWER_TIMEOUT: Duration = Duration::from_millis(1500);
/// After a failed connection (no service, or the helper refused this server) the next try waits: input goes on meanwhile.
const RETRY_AFTER: Duration = Duration::from_secs(5);

/// None for kinds of input that do not occur here (hardware messages).
pub fn to_wire(input: &INPUT) -> Option<WireInput> {
    match input.r#type {
        INPUT_KEYBOARD => {
            let key = unsafe { input.Anonymous.ki };
            Some(WireInput::Key { vk: key.wVk.0, scan: key.wScan, flags: key.dwFlags.0 })
        }
        INPUT_MOUSE => {
            let mouse = unsafe { input.Anonymous.mi };
            Some(WireInput::Mouse { dx: mouse.dx, dy: mouse.dy, data: mouse.mouseData, flags: mouse.dwFlags.0 })
        }
        _ => None,
    }
}

pub fn from_wire(input: WireInput) -> INPUT {
    match input {
        WireInput::Key { vk, scan, flags } => INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: scan, dwFlags: KEYBD_EVENT_FLAGS(flags), time: 0, dwExtraInfo: 0 },
            },
        },
        WireInput::Mouse { dx, dy, data, flags } => INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT { dx, dy, mouseData: data, dwFlags: MOUSE_EVENT_FLAGS(flags), time: 0, dwExtraInfo: 0 },
            },
        },
    }
}

impl From<FocusMethod> for WireFocusMethod {
    fn from(method: FocusMethod) -> Self {
        match method {
            FocusMethod::Plain => Self::Plain,
            FocusMethod::AltTap => Self::AltTap,
            FocusMethod::AttachThread => Self::AttachThread,
        }
    }
}

impl From<WireFocusMethod> for FocusMethod {
    fn from(method: WireFocusMethod) -> Self {
        match method {
            WireFocusMethod::Plain => Self::Plain,
            WireFocusMethod::AltTap => Self::AltTap,
            WireFocusMethod::AttachThread => Self::AttachThread,
        }
    }
}

/// The Windows session of this process.
pub fn current_session() -> Option<u32> {
    let mut session = 0;
    unsafe { ProcessIdToSessionId(std::process::id(), &mut session) }.ok()?;
    Some(session)
}

/// Asks the helper to take back the permission (`elevated_permission`): that needs no administrator.
pub fn disallow() -> io::Result<()> {
    let pipe = ElevatedInput::connect()?;
    pipe.write(&Request::Disallow, ANSWER_TIMEOUT)?;
    pipe.read::<Response>(Some(ANSWER_TIMEOUT), ANSWER_TIMEOUT)?;
    if elevated_permission::is_allowed() { Err(io::Error::other("it is still allowed")) } else { Ok(()) }
}

/// Whether the helper would take this server's input: it is allowed, this process runs the registered server (another one of
/// the PC, such as a named instance elsewhere, is not let in) and there is a helper in this session (none in one over Remote
/// Desktop). Without connecting: asked once a second, for what the clients are offered.
pub fn is_offered(presence: &mut HelperPresence) -> bool {
    let is_there = current_session().is_some_and(|session| pipe::exists(&elevated_ipc::pipe_name(session)));
    presence.look(is_there)
        && elevated_permission::is_allowed()
        && elevated_permission::check_server(std::process::id(), elevated_permission::registered_server().as_deref()).is_ok()
}

/// The helper, connected when it is first needed. Used by one input thread.
#[derive(Default)]
pub struct ElevatedInput {
    pipe: RefCell<Option<Pipe>>,
    retry_at: Cell<Option<Instant>>,
}

impl ElevatedInput {
    /// Whether remote control of administrator windows is allowed and the helper is there and takes this server's input,
    /// connecting to it if it is not connected.
    pub fn is_available(&self) -> bool {
        if !elevated_permission::is_allowed() {
            return false;
        }
        if self.pipe.borrow().is_some() {
            return true;
        }
        if self.retry_at.get().is_some_and(|at| Instant::now() < at) {
            return false;
        }
        match Self::connect() {
            Ok(pipe) => {
                log!("elevated: connected to the input helper");
                *self.pipe.borrow_mut() = Some(pipe);
                self.retry_at.set(None);
                true
            }
            Err(error) => {
                // Once, not at every try: the service may simply not be installed.
                if self.retry_at.get().is_none() {
                    log!("elevated: no input helper: {error}");
                }
                self.retry_at.set(Some(Instant::now() + RETRY_AFTER));
                false
            }
        }
    }

    fn connect() -> io::Result<Pipe> {
        let session = current_session().ok_or_else(|| io::Error::other("no session"))?;
        let pipe = pipe::connect(session)?;
        pipe.write(&Request::Hello { version: VERSION }, ANSWER_TIMEOUT)?;
        match pipe.read::<Response>(Some(ANSWER_TIMEOUT), ANSWER_TIMEOUT)? {
            Response::Hello { version: VERSION, session: other } if other == session => Ok(pipe),
            other => Err(io::Error::other(format!("unexpected answer {other:?}"))),
        }
    }

    /// None when the helper is gone or does not answer; the connection is dropped then, since an answer that came later
    /// would be taken for the next one.
    fn ask(&self, request: &Request, work: Duration) -> Option<Response> {
        let mut connection = self.pipe.borrow_mut();
        let pipe = connection.as_ref()?;
        let answer = pipe
            .write(request, ANSWER_TIMEOUT)
            .and_then(|()| pipe.read::<Response>(Some(work + ANSWER_TIMEOUT), ANSWER_TIMEOUT));
        match answer {
            Ok(response) => Some(response),
            Err(error) => {
                log!("elevated: lost the input helper: {error}");
                *connection = None;
                None
            }
        }
    }
}

impl ElevatedInput {
    /// Puts events on the secure desktop, for a User Account Control prompt. False when the helper did not take them all: no
    /// prompt is there (any more), or it is the lock screen.
    pub fn send_to_prompt(&self, inputs: &[INPUT]) -> bool {
        self.inject(Desktop::Secure, inputs) as usize == inputs.len()
    }

    fn inject(&self, desktop: Desktop, inputs: &[INPUT]) -> u32 {
        let mut sent = 0;
        for chunk in inputs.chunks(MAX_INPUTS) {
            let inputs: Vec<_> = chunk.iter().filter_map(to_wire).collect();
            let given = inputs.len() as u32;
            let request = Request::Inject { desktop, inputs };
            let Some(Response::Injected { count, error }) = self.ask(&request, Duration::ZERO) else { break };
            sent += count;
            if count < given {
                if desktop == Desktop::Secure {
                    // The caller says so, once for a prompt.
                    break;
                }
                log!("elevated: the helper's SendInput took {count} of {given} events (error {error})");
                break;
            }
        }
        sent
    }
}

impl InputSink for ElevatedInput {
    fn send(&self, inputs: &[INPUT]) -> u32 {
        self.inject(Desktop::User, inputs)
    }

    fn bring_to_front(&self, window: HWND, method: FocusMethod, timeout: Duration) -> Option<Duration> {
        let timeout = timeout.min(MAX_FOREGROUND_WAIT);
        let request =
            Request::Foreground { window: window.0 as u64, method: method.into(), timeout_ms: timeout.as_millis() as u32 };
        match self.ask(&request, timeout)? {
            Response::Foreground { elapsed_ms } => elapsed_ms.map(|elapsed| Duration::from_millis(u64::from(elapsed))),
            _ => None,
        }
    }

    fn input_method_open(&self, window: HWND) -> Option<bool> {
        match self.ask(&Request::InputMethod { window: window.0 as u64, open: None }, Duration::ZERO)? {
            Response::InputMethod { is_open } => is_open,
            _ => None,
        }
    }

    fn set_input_method_open(&self, window: HWND, is_open: bool) {
        self.ask(&Request::InputMethod { window: window.0 as u64, open: Some(is_open) }, Duration::ZERO);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input;
    use dm_core::keymap::{KeyStroke, WinKey};

    #[test]
    fn events_are_the_same_on_the_other_side() {
        let mut events = vec![input::left_button(true), input::wheel(-120, true), input::move_to(10, 20)];
        events.extend(input::keys(&[KeyStroke { key: WinKey::Virtual(0x41), is_down: false }]));
        events.extend(input::text("é"));
        for event in &events {
            let wire = to_wire(event).unwrap();
            assert_eq!(to_wire(&from_wire(wire)), Some(wire));
            assert_eq!(from_wire(wire).r#type, event.r#type);
        }
        assert_eq!(to_wire(&input::wheel(-120, false)), Some(WireInput::Mouse { dx: 0, dy: 0, data: (-120i32) as u32, flags: 0x800 }));
    }

    #[test]
    fn without_a_helper_nothing_is_sent_and_the_next_try_waits() {
        let elevated = ElevatedInput::default();
        assert_eq!(elevated.send(&[input::wheel(0, false)]), 0);
        assert_eq!(elevated.input_method_open(HWND::default()), None);
        elevated.retry_at.set(Some(Instant::now() + RETRY_AFTER));
        assert!(!elevated.is_available());
        assert!(!is_offered(&mut HelperPresence::default()), "the tests' exe is not a registered server");
    }
}

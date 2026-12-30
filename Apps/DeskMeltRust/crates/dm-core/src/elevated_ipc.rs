//! What the Windows server and its elevated input helper say to each other over their named pipe (W-136,
//! `deskmelt-input-service`): the messages, their framing, the pipe's name and its security descriptor. The Windows calls
//! are in `dm_win::pipe`; everything here can be tested on any machine.
//!
//! The helper runs as SYSTEM and does what it is told, so it reads as little as possible: one request at a time, bounded in
//! size (`MAX_FRAME`, `Request::is_acceptable`), and only from the server that was registered when the service was installed
//! (`is_registered_server`). Both sides are built together; a different `VERSION` ends the connection.

use std::time::Duration;

use serde::{Deserialize, Serialize};

/// 2: the desktop of `Inject`, the secure desktop, `Disallow` and `NotAllowed` (Phase 2).
pub const VERSION: u32 = 2;
/// Largest message, without its length prefix.
pub const MAX_FRAME: usize = 256 * 1024;
/// Events in one `Request::Inject`: more than any key press, paced piece of text or release of everything held.
pub const MAX_INPUTS: usize = 512;
/// The longest a request may wait for a window to come to the front.
pub const MAX_FOREGROUND_WAIT: Duration = Duration::from_millis(1000);

/// One `INPUT` of `SendInput`, without its time and extra information (always 0).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub enum WireInput {
    Key { vk: u16, scan: u16, flags: u32 },
    Mouse { dx: i32, dy: i32, data: u32, flags: u32 },
}

/// Where events go. The helper carries out neither when Windows shows the other one at that moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Desktop {
    /// The user's own, where the apps are.
    User,
    /// The secure desktop, only while a User Account Control prompt is on it.
    Secure,
}

/// `dm_win::input::FocusMethod`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WireFocusMethod {
    Plain,
    AltTap,
    AttachThread,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub enum Request {
    /// The first message of a connection.
    Hello { version: u32 },
    /// Bring a window to the front, waiting until Windows reports it there.
    Foreground { window: u64, method: WireFocusMethod, timeout_ms: u32 },
    /// Put events into a desktop.
    Inject { desktop: Desktop, inputs: Vec<WireInput> },
    /// Read (`open: None`) or set whether the input method of the window's focused control is on.
    InputMethod { window: u64, open: Option<bool> },
    /// Take the permission back (`is_input_allowed`). Giving it takes an administrator at the PC, taking it back does not.
    Disallow,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub enum Response {
    Hello { version: u32, session: u32 },
    /// How long it took, None if the window did not get there.
    Foreground { elapsed_ms: Option<u32> },
    /// Events Windows took, and its error code when it took fewer than given.
    Injected { count: u32, error: u32 },
    /// None: the control did not answer (or was only set).
    InputMethod { is_open: Option<bool> },
    /// Remote control of administrator windows and prompts is off on this PC. Also the answer to `Disallow`.
    NotAllowed,
}

/// The desktop's name in Windows while it is secure. The lock screen and Ctrl+Alt+Del are on it as well.
const SECURE_DESKTOP: &str = "Winlogon";
const USER_DESKTOP: &str = "Default";

/// What Windows shows at the moment the helper is about to put events in.
#[derive(Clone, Copy, Debug, Default)]
pub struct Scene<'a> {
    /// The name of the desktop that takes input now.
    pub desktop: &'a str,
    pub is_session_locked: bool,
    /// A window of a User Account Control prompt is where the events would go: on the secure desktop any visible one, on the
    /// user's own the one in front or under the pointer.
    pub has_consent_prompt: bool,
}

/// Whether events for `desktop` may go in. The secure desktop only for a User Account Control prompt: not to the lock screen,
/// the sign-in screen or Ctrl+Alt+Del. On the user's desktop not to such a prompt either (a PC whose policy shows it there):
/// it would be answered as if it were any administrator's window.
pub fn may_inject(desktop: Desktop, scene: Scene) -> bool {
    match desktop {
        Desktop::User => scene.desktop == USER_DESKTOP && !scene.has_consent_prompt,
        Desktop::Secure => scene.desktop == SECURE_DESKTOP && !scene.is_session_locked && scene.has_consent_prompt,
    }
}

impl Request {
    /// Whether the helper carries the request out: bounded work, whatever the message says.
    pub fn is_acceptable(&self) -> bool {
        match self {
            Self::Hello { version } => *version == VERSION,
            Self::Foreground { timeout_ms, .. } => u128::from(*timeout_ms) <= MAX_FOREGROUND_WAIT.as_millis(),
            Self::Inject { inputs, .. } => inputs.len() <= MAX_INPUTS,
            Self::InputMethod { .. } | Self::Disallow => true,
        }
    }
}

/// A message with its length before it (u32, little-endian). None: too large to send.
pub fn encode<T: Serialize>(message: &T) -> Option<Vec<u8>> {
    let body = serde_json::to_vec(message).ok().filter(|body| body.len() <= MAX_FRAME)?;
    let mut frame = Vec::with_capacity(4 + body.len());
    frame.extend((body.len() as u32).to_le_bytes());
    frame.extend(body);
    Some(frame)
}

/// The length of the message that follows, None when it is empty or larger than allowed: the connection ends then.
pub fn body_length(prefix: [u8; 4]) -> Option<usize> {
    let length = u32::from_le_bytes(prefix) as usize;
    (1..=MAX_FRAME).contains(&length).then_some(length)
}

pub fn decode<T: for<'a> Deserialize<'a>>(body: &[u8]) -> Option<T> {
    serde_json::from_slice(body).ok()
}

/// The pipe of the helper in a Windows session.
pub fn pipe_name(session: u32) -> String {
    format!(r"\\.\pipe\DeskMelt.ElevatedInput.{session}")
}

/// The SID of LocalSystem: the owner of the helper's pipe, by which the server tells it from a pipe that another program
/// made under the same name (only SYSTEM can give an object this owner).
pub const SYSTEM_SID: &str = "S-1-5-18";

/// What the user may do with the pipe: read and write (`FILE_GENERIC_READ | FILE_GENERIC_WRITE`) without
/// `FILE_CREATE_PIPE_INSTANCE` (4), which would let a program of theirs answer in the helper's place.
pub const PIPE_CLIENT_ACCESS: u32 = 0x0012_019F & !0x4;

/// The security descriptor (SDDL) of the helper's pipe: owned by SYSTEM, open to SYSTEM and to the user of the session only,
/// and not to that user's low-integrity (sandboxed) programs. None when `user_sid` is not a SID.
pub fn pipe_security(user_sid: &str) -> Option<String> {
    let is_sid = user_sid.strip_prefix("S-1-").is_some_and(|rest| {
        !rest.is_empty() && rest.split('-').all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
    });
    is_sid.then(|| format!("O:SYG:SYD:P(A;;FA;;;SY)(A;;{PIPE_CLIENT_ACCESS:#x};;;{user_sid})S:(ML;;NW;;;ME)"))
}

/// The server exe that may use the helper, as registered by the administrator who installed the service.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegisteredServer {
    /// Its full path, as Windows resolves it.
    pub path: String,
    /// The SHA-256 of the file, in hexadecimal.
    pub sha256: String,
}

/// A path without the prefix that `GetFinalPathNameByHandle` gives and `QueryFullProcessImageName` does not, if it is on a
/// drive letter. None for a network share, a device or a relative path.
pub fn drive_path(path: &str) -> Option<&str> {
    let path = path.strip_prefix(r"\\?\").unwrap_or(path);
    let bytes = path.as_bytes();
    (bytes.len() > 3 && bytes[0].is_ascii_alphabetic() && &bytes[1..3] == br":\").then_some(path)
}

/// Whether a process that Windows says runs `path` can be the registered server at all. Asked before the helper, which is
/// SYSTEM, opens anything: it must not open a path that the other side chose, such as a network share, to which Windows would
/// sign in with the PC's own account.
pub fn is_registered_path(registered: &RegisteredServer, path: &str) -> bool {
    match (drive_path(&registered.path), drive_path(path)) {
        (Some(registered), Some(path)) => registered.to_lowercase() == path.to_lowercase(),
        _ => false,
    }
}

/// Whether the exe of a connecting process is the registered server: the same file by path (Windows does not tell upper from
/// lower case) and by content, so that a program put in its place is refused. Nothing registered: nobody is let in.
pub fn is_registered_server(registered: Option<&RegisteredServer>, path: &str, sha256: &str) -> bool {
    registered.is_some_and(|server| {
        !server.path.is_empty()
            && server.sha256.len() == 64
            && server.path.to_lowercase() == path.to_lowercase()
            && server.sha256.eq_ignore_ascii_case(sha256)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip<T: Serialize + for<'a> Deserialize<'a> + PartialEq + std::fmt::Debug>(message: T) {
        let frame = encode(&message).unwrap();
        let length = body_length(frame[..4].try_into().unwrap()).unwrap();
        assert_eq!(length, frame.len() - 4);
        assert_eq!(decode::<T>(&frame[4..]), Some(message));
    }

    #[test]
    fn messages_survive_the_pipe() {
        round_trip(Request::Hello { version: VERSION });
        round_trip(Request::Foreground { window: u64::MAX, method: WireFocusMethod::AltTap, timeout_ms: 300 });
        round_trip(Request::Inject {
            desktop: Desktop::Secure,
            inputs: vec![
                WireInput::Key { vk: 0x41, scan: 0x1E, flags: 2 },
                WireInput::Mouse { dx: -1, dy: 65535, data: (-120i32) as u32, flags: 0x800 },
            ],
        });
        round_trip(Request::InputMethod { window: 1, open: None });
        round_trip(Request::InputMethod { window: 1, open: Some(false) });
        round_trip(Request::Disallow);
        round_trip(Response::NotAllowed);
        round_trip(Response::Hello { version: VERSION, session: 5 });
        round_trip(Response::Foreground { elapsed_ms: None });
        round_trip(Response::Injected { count: 2, error: 5 });
        round_trip(Response::InputMethod { is_open: Some(true) });
    }

    #[test]
    fn lengths_and_contents_the_helper_refuses() {
        assert_eq!(body_length(0u32.to_le_bytes()), None);
        assert_eq!(body_length((MAX_FRAME as u32).to_le_bytes()), Some(MAX_FRAME));
        assert_eq!(body_length((MAX_FRAME as u32 + 1).to_le_bytes()), None);
        assert_eq!(body_length(u32::MAX.to_le_bytes()), None);
        assert_eq!(decode::<Request>(b"{}"), None);
        assert_eq!(decode::<Request>(br#"{"run":{"path":"cmd.exe"}}"#), None);
        assert_eq!(decode::<Request>(br#"{"hello":{"version":1,"more":2}}"#), None);
    }

    #[test]
    fn events_go_only_where_they_are_meant_for() {
        let scene = |desktop, is_session_locked, has_consent_prompt| Scene { desktop, is_session_locked, has_consent_prompt };
        assert!(may_inject(Desktop::User, scene("Default", false, false)));
        assert!(!may_inject(Desktop::User, scene("Default", false, true)), "a prompt on the user's desktop");
        assert!(!may_inject(Desktop::User, scene("Winlogon", false, true)));
        assert!(may_inject(Desktop::Secure, scene("Winlogon", false, true)));
        assert!(!may_inject(Desktop::Secure, scene("Winlogon", false, false)), "Ctrl+Alt+Del");
        assert!(!may_inject(Desktop::Secure, scene("Winlogon", true, false)), "the lock screen");
        assert!(!may_inject(Desktop::Secure, scene("Winlogon", true, true)));
        assert!(!may_inject(Desktop::Secure, scene("Default", false, true)), "the prompt was answered meanwhile");
        assert!(!may_inject(Desktop::Secure, Scene::default()) && !may_inject(Desktop::User, Scene::default()));
    }

    #[test]
    fn requests_are_bounded() {
        let key = WireInput::Key { vk: 0x41, scan: 0, flags: 0 };
        assert!(Request::Inject { desktop: Desktop::User, inputs: vec![key; MAX_INPUTS] }.is_acceptable());
        assert!(!Request::Inject { desktop: Desktop::User, inputs: vec![key; MAX_INPUTS + 1] }.is_acceptable());
        // The largest accepted request fits in a frame.
        let widest = WireInput::Mouse { dx: i32::MIN, dy: i32::MIN, data: u32::MAX, flags: u32::MAX };
        assert!(encode(&Request::Inject { desktop: Desktop::User, inputs: vec![widest; MAX_INPUTS] }).is_some());
        let foreground = |timeout_ms| Request::Foreground { window: 1, method: WireFocusMethod::Plain, timeout_ms };
        assert!(foreground(1000).is_acceptable());
        assert!(!foreground(1001).is_acceptable());
        assert!(!Request::Hello { version: VERSION + 1 }.is_acceptable());
    }

    #[test]
    fn the_pipe_is_open_to_system_and_the_user_only() {
        let sddl = pipe_security("S-1-5-21-1-2-3-1001").unwrap();
        assert_eq!(sddl, "O:SYG:SYD:P(A;;FA;;;SY)(A;;0x12019b;;;S-1-5-21-1-2-3-1001)S:(ML;;NW;;;ME)");
        for text in ["", "S-1-", "S-1-5-", "WD", "S-1-5-18)(A;;FA;;;WD", "S-1-5-21-x"] {
            assert_eq!(pipe_security(text), None, "{text}");
        }
        assert_eq!(pipe_name(5), r"\\.\pipe\DeskMelt.ElevatedInput.5");
    }

    #[test]
    fn only_the_registered_path_is_opened() {
        let server = |path: &str| RegisteredServer { path: path.into(), sha256: "ab".repeat(32) };
        let registered = server(r"\\?\C:\Apps\deskmelt-server.exe");
        assert!(is_registered_path(&registered, r"c:\apps\DeskMelt-Server.exe"));
        assert!(is_registered_path(&registered, r"\\?\C:\Apps\deskmelt-server.exe"));
        for other in [
            r"C:\Temp\deskmelt-server.exe",
            r"\\host\share\deskmelt-server.exe",
            r"\\?\UNC\host\share\deskmelt-server.exe",
            r"\\.\C:\Apps\deskmelt-server.exe",
            r"\Device\Mup\host\share\deskmelt-server.exe",
            r"Apps\deskmelt-server.exe",
            "",
        ] {
            assert!(!is_registered_path(&registered, other), "{other}");
        }
        // Not even when such a path was registered.
        for network in [r"\\?\UNC\host\share\deskmelt-server.exe", ""] {
            assert!(!is_registered_path(&server(network), network));
        }
    }

    #[test]
    fn only_the_registered_server_is_let_in() {
        let (path, hash) = (r"\\?\C:\Apps\deskmelt-server.exe", "ab".repeat(32));
        let server = RegisteredServer { path: path.into(), sha256: hash.clone() };
        assert!(is_registered_server(Some(&server), r"\\?\c:\apps\DeskMelt-Server.exe", &hash.to_uppercase()));
        assert!(!is_registered_server(Some(&server), path, &"cd".repeat(32)), "another file at its path");
        assert!(!is_registered_server(Some(&server), r"\\?\C:\Temp\deskmelt-server.exe", &hash), "a copy elsewhere");
        assert!(!is_registered_server(None, path, &hash));
        // A registration that was not written completely lets nobody in.
        let empty = RegisteredServer { path: String::new(), sha256: String::new() };
        assert!(!is_registered_server(Some(&empty), "", ""));
    }
}

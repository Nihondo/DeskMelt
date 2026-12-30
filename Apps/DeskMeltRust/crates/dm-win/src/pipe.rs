//! The named pipe between the Windows server and its elevated input helper (W-136): the helper listens (`Listener`), the
//! server connects (`connect`). Messages and the security descriptor are `dm_core::elevated_ipc`. Every read and write has a
//! time limit, so that neither side waits for good on the other.

use std::ffi::c_void;
use std::io;
use std::time::Duration;

use dm_core::elevated_ipc::{self, MAX_FRAME, PIPE_CLIENT_ACCESS, SYSTEM_SID};
use serde::Serialize;
use serde::de::DeserializeOwned;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, ERROR_SEM_TIMEOUT, HANDLE, HLOCAL, INVALID_HANDLE_VALUE, LocalFree,
};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo, SDDL_REVISION_1,
    SE_KERNEL_OBJECT,
};
use windows::Win32::Security::{OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, FILE_SHARE_NONE, OPEN_EXISTING, PIPE_ACCESS_DUPLEX,
    ReadFile, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT, WriteFile,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientProcessId, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT, WaitNamedPipeW,
};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, WaitForSingleObject};
use windows::Win32::Foundation::WAIT_OBJECT_0;
use windows::core::{HSTRING, PWSTR};

/// A handle that is closed with its value.
pub struct Owned(pub HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

// A kernel handle may be used and closed on any thread.
unsafe impl Send for Owned {}

fn error(error: windows::core::Error) -> io::Error {
    io::Error::other(error)
}

fn invalid(text: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, text)
}

/// One end of a connection.
pub struct Pipe {
    handle: Owned,
    event: Owned,
    is_listening_end: bool,
}

impl Pipe {
    fn new(handle: Owned, is_listening_end: bool) -> io::Result<Self> {
        let event = Owned(unsafe { CreateEventW(None, true, false, None) }.map_err(error)?);
        Ok(Self { handle, event, is_listening_end })
    }

    /// Starts an overlapped call and waits for it. When this returns, Windows is done with the buffer and the `OVERLAPPED`,
    /// also after a timeout (the call is cancelled and its end awaited).
    fn wait(
        &self,
        timeout: Option<Duration>,
        start: impl FnOnce(HANDLE, *mut OVERLAPPED) -> windows::core::Result<()>,
    ) -> io::Result<usize> {
        let mut overlapped = OVERLAPPED { hEvent: self.event.0, ..Default::default() };
        match start(self.handle.0, &mut overlapped) {
            Ok(()) => {}
            Err(failure) if failure.code() == ERROR_IO_PENDING.to_hresult() => {
                let milliseconds = timeout.map_or(INFINITE, |timeout| timeout.as_millis().min(u128::from(INFINITE - 1)) as u32);
                if unsafe { WaitForSingleObject(self.event.0, milliseconds) } != WAIT_OBJECT_0 {
                    let mut count = 0;
                    unsafe {
                        let _ = CancelIoEx(self.handle.0, Some(&overlapped));
                        let _ = GetOverlappedResult(self.handle.0, &overlapped, &mut count, true);
                    }
                    return Err(io::ErrorKind::TimedOut.into());
                }
            }
            Err(failure) if failure.code() == ERROR_PIPE_CONNECTED.to_hresult() => return Ok(0),
            Err(failure) => return Err(error(failure)),
        }
        let mut count = 0;
        unsafe { GetOverlappedResult(self.handle.0, &overlapped, &mut count, true) }.map_err(error)?;
        Ok(count as usize)
    }

    fn read_exact(&self, buffer: &mut [u8], timeout: Option<Duration>) -> io::Result<()> {
        let mut done = 0;
        while done < buffer.len() {
            let rest = &mut buffer[done..];
            let count = self.wait(timeout, |handle, overlapped| unsafe { ReadFile(handle, Some(rest), None, Some(overlapped)) })?;
            if count == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            done += count;
        }
        Ok(())
    }

    /// The next message. `first`: how long to wait for it to begin (None: for good); the rest of it must follow within
    /// `rest`.
    pub fn read<T: DeserializeOwned>(&self, first: Option<Duration>, rest: Duration) -> io::Result<T> {
        let mut prefix = [0; 4];
        self.read_exact(&mut prefix[..1], first)?;
        self.read_exact(&mut prefix[1..], Some(rest))?;
        let length = elevated_ipc::body_length(prefix).ok_or_else(|| invalid("message length"))?;
        let mut body = vec![0; length];
        self.read_exact(&mut body, Some(rest))?;
        elevated_ipc::decode(&body).ok_or_else(|| invalid("unknown message"))
    }

    pub fn write<T: Serialize>(&self, message: &T, timeout: Duration) -> io::Result<()> {
        let frame = elevated_ipc::encode(message).ok_or_else(|| invalid("message too large"))?;
        let mut done = 0;
        while done < frame.len() {
            let rest = &frame[done..];
            done += self
                .wait(Some(timeout), |handle, overlapped| unsafe { WriteFile(handle, Some(rest), None, Some(overlapped)) })?;
        }
        Ok(())
    }

    /// The process at the other end, for the listening side.
    pub fn client_process_id(&self) -> io::Result<u32> {
        let mut process_id = 0;
        unsafe { GetNamedPipeClientProcessId(self.handle.0, &mut process_id) }.map_err(error)?;
        Ok(process_id)
    }

    /// The SID that owns the pipe.
    fn owner(&self) -> io::Result<String> {
        let mut owner = PSID::default();
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        let status = unsafe {
            GetSecurityInfo(
                self.handle.0,
                SE_KERNEL_OBJECT,
                OWNER_SECURITY_INFORMATION,
                Some(&mut owner),
                None,
                None,
                None,
                Some(&mut descriptor),
            )
        };
        status.ok().map_err(error)?;
        let text = sid_text(owner);
        unsafe { LocalFree(Some(HLOCAL(descriptor.0))) };
        text
    }
}

impl Drop for Pipe {
    fn drop(&mut self) {
        if self.is_listening_end {
            let _ = unsafe { DisconnectNamedPipe(self.handle.0) };
        }
    }
}

/// `S-1-…` of a SID.
pub fn sid_text(sid: PSID) -> io::Result<String> {
    let mut text = PWSTR::null();
    unsafe { ConvertSidToStringSidW(sid, &mut text) }.map_err(error)?;
    let result = unsafe { text.to_string() }.map_err(io::Error::other);
    unsafe { LocalFree(Some(HLOCAL(text.0.cast::<c_void>()))) };
    result
}

/// The helper's side: one instance of the pipe always waits, so that nobody else can take its name meanwhile.
pub struct Listener {
    name: HSTRING,
    security: String,
    waiting: Pipe,
}

impl Listener {
    /// Fails when the pipe exists already (another helper, or a program that took its name).
    pub fn new(name: &str, security: &str) -> io::Result<Self> {
        let name = HSTRING::from(name);
        let waiting = Self::instance(&name, security, true)?;
        Ok(Self { name, security: security.into(), waiting })
    }

    fn instance(name: &HSTRING, security: &str, is_first: bool) -> io::Result<Pipe> {
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(&HSTRING::from(security), SDDL_REVISION_1, &mut descriptor, None)
        }
        .map_err(error)?;
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: false.into(),
        };
        let mut mode = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
        if is_first {
            mode |= FILE_FLAG_FIRST_PIPE_INSTANCE;
        }
        let handle = unsafe {
            CreateNamedPipeW(
                name,
                mode,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                MAX_FRAME as u32,
                MAX_FRAME as u32,
                0,
                Some(&attributes),
            )
        };
        // Read before `LocalFree` can change it.
        let failure = windows::core::Error::from_thread();
        unsafe { LocalFree(Some(HLOCAL(descriptor.0))) };
        if handle == INVALID_HANDLE_VALUE {
            return Err(error(failure));
        }
        Pipe::new(Owned(handle), true)
    }

    /// The next connection. The caller decides who it is (`client_process_id`) before reading from it.
    pub fn accept(&mut self) -> io::Result<Pipe> {
        let connected = self.waiting.wait(None, |handle, overlapped| unsafe { ConnectNamedPipe(handle, Some(overlapped)) });
        match connected.and_then(|_| Self::instance(&self.name, &self.security, false)) {
            Ok(next) => Ok(std::mem::replace(&mut self.waiting, next)),
            Err(failure) => {
                // A client that connected and left at once, or one that there is no next instance for: the instance is made
                // ready again, else every later wait would fail too.
                let _ = unsafe { DisconnectNamedPipe(self.waiting.handle.0) };
                Err(failure)
            }
        }
    }
}

/// Whether a pipe of this name is there, without connecting to it. Whose it is shows only at `connect`.
pub fn exists(name: &str) -> bool {
    let answer = unsafe { WaitNamedPipeW(&HSTRING::from(name), 1) };
    // Read before anything else can change it. Timed out: it is there, with no instance free.
    answer.as_bool() || windows::core::Error::from_thread().code() == ERROR_SEM_TIMEOUT.to_hresult()
}

/// Connects to the helper of `session`. An error when there is none, or when the pipe is not SYSTEM's: what the user types
/// into an administrator's window goes through it.
pub fn connect(session: u32) -> io::Result<Pipe> {
    let name = HSTRING::from(elevated_ipc::pipe_name(session));
    let handle = unsafe {
        CreateFileW(
            &name,
            PIPE_CLIENT_ACCESS,
            FILE_SHARE_NONE,
            None,
            OPEN_EXISTING,
            // The other end may learn who connects, but not act as this user.
            FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
            None,
        )
    }
    .map_err(error)?;
    let pipe = Pipe::new(Owned(handle), false)?;
    let owner = pipe.owner()?;
    if owner != SYSTEM_SID {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, format!("the pipe belongs to {owner}, not to SYSTEM")));
    }
    Ok(pipe)
}

#[cfg(test)]
mod tests {
    use super::*;
    use dm_core::elevated_ipc::{Request, Response, VERSION};

    const SHORT: Duration = Duration::from_secs(2);

    /// A pipe with this user's rights (the helper's descriptor needs SYSTEM), under a name of its own.
    fn pair(label: &str) -> (Listener, String) {
        let name = format!(r"\\.\pipe\DeskMelt.Test.{label}.{}", std::process::id());
        (Listener::new(&name, "D:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FA;;;OW)").unwrap(), name)
    }

    fn open(name: &str) -> Pipe {
        let handle = unsafe {
            CreateFileW(&HSTRING::from(name), PIPE_CLIENT_ACCESS, FILE_SHARE_NONE, None, OPEN_EXISTING, FILE_FLAG_OVERLAPPED, None)
        }
        .unwrap();
        Pipe::new(Owned(handle), false).unwrap()
    }

    #[test]
    fn requests_and_answers_cross_the_pipe() {
        let (mut listener, name) = pair("round");
        let server = std::thread::spawn(move || {
            for _ in 0..2 {
                let pipe = listener.accept().unwrap();
                assert_eq!(pipe.client_process_id().unwrap(), std::process::id());
                assert_eq!(pipe.read::<Request>(Some(SHORT), SHORT).unwrap(), Request::Hello { version: VERSION });
                pipe.write(&Response::Hello { version: VERSION, session: 3 }, SHORT).unwrap();
                // The client goes: an error, not a wait for good.
                assert!(pipe.read::<Request>(None, SHORT).is_err());
            }
        });
        for _ in 0..2 {
            let pipe = open(&name);
            pipe.write(&Request::Hello { version: VERSION }, SHORT).unwrap();
            assert_eq!(pipe.read::<Response>(Some(SHORT), SHORT).unwrap(), Response::Hello { version: VERSION, session: 3 });
        }
        server.join().unwrap();
    }

    #[test]
    fn a_silent_peer_is_given_up_and_the_name_is_taken_once() {
        let (mut listener, name) = pair("silent");
        assert!(Listener::new(&name, "D:P(A;;FA;;;OW)").is_err(), "a second first instance");
        assert!(exists(&name) && !exists(&format!("{name}.none")));
        let client = open(&name);
        assert!(exists(&name), "its only instance is taken");
        let server = listener.accept().unwrap();
        let start = std::time::Instant::now();
        let failure = client.read::<Response>(Some(Duration::from_millis(100)), SHORT).unwrap_err();
        assert_eq!(failure.kind(), io::ErrorKind::TimedOut);
        assert!(start.elapsed() < SHORT);
        drop(server);
        assert!(client.read::<Response>(Some(SHORT), SHORT).is_err());
    }

    #[test]
    fn a_pipe_of_this_user_is_not_the_helpers() {
        let (_listener, name) = pair("owner");
        assert_ne!(open(&name).owner().unwrap(), SYSTEM_SID);
    }
}

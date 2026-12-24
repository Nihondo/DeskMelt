//! Interactive launches share a client per user/session. Automation CLI invocations opt out.
//! COPYDATA is copied and queued here; this WndProc never borrows APP or calls a driver.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HLOCAL, HWND, LPARAM, LRESULT, LocalFree, WPARAM,
};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    CreateMutexW, GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, CreateWindowExW, DefWindowProcW, DestroyWindow, FindWindowExW, GetWindowThreadProcessId,
    HWND_MESSAGE, PostMessageW, RegisterClassW, SMTO_ABORTIFHUNG, SMTO_BLOCK, SMTO_ERRORONEXIT, SendMessageTimeoutW,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_COPYDATA, WNDCLASSW,
};
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

pub const WM_REQUESTS: u32 = WM_APP + 5;
const CLASS: PCWSTR = w!("DeskMeltLaunchRequests");
const DATA_TAG: usize = 0x444D4C31;
static REQUESTS: Mutex<VecDeque<Request>> = Mutex::new(VecDeque::new());
static DESTINATION: AtomicIsize = AtomicIsize::new(0);
#[cfg(test)]
pub(crate) static TEST_LOCK: Mutex<()> = Mutex::new(());

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    ShowMain,
    Launch(uuid::Uuid),
}

impl Request {
    fn encode(&self) -> String {
        match self {
            Self::ShowMain => "1:show".into(),
            Self::Launch(key) => format!("1:launch:{key}"),
        }
    }

    fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > 64 {
            return None;
        }
        let text = std::str::from_utf8(bytes).ok()?;
        if text == "1:show" {
            Some(Self::ShowMain)
        } else {
            Some(Self::Launch(uuid::Uuid::parse_str(text.strip_prefix("1:launch:")?).ok()?))
        }
    }
}

struct OwnedHandle(HANDLE);
impl Drop for OwnedHandle {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn user_sid(process: HANDLE) -> windows::core::Result<String> {
    let mut token = HANDLE::default();
    unsafe {
        OpenProcessToken(process, TOKEN_QUERY, &mut token)?;
    }
    let token = OwnedHandle(token);
    let mut size = 0;
    let _ = unsafe { GetTokenInformation(token.0, TokenUser, None, 0, &mut size) };
    let mut buffer = vec![0usize; (size as usize).div_ceil(std::mem::size_of::<usize>())];
    unsafe {
        GetTokenInformation(token.0, TokenUser, Some(buffer.as_mut_ptr().cast()), size, &mut size)?;
    }
    let user = unsafe { &*buffer.as_ptr().cast::<TOKEN_USER>() };
    let mut text = PWSTR::null();
    unsafe {
        ConvertSidToStringSidW(user.User.Sid, &mut text)?;
    }
    let result = unsafe { text.to_string() };
    let _ = unsafe { LocalFree(Some(HLOCAL(text.0.cast()))) };
    Ok(result?)
}

fn same_user(source: HWND) -> bool {
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(source, Some(&mut pid));
    }
    if pid == 0 {
        return false;
    }
    let Ok(process) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else { return false };
    let process = OwnedHandle(process);
    match (user_sid(process.0), user_sid(unsafe { GetCurrentProcess() })) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

unsafe extern "system" fn receiver(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if message == WM_COPYDATA {
        let target = DESTINATION.load(Ordering::Relaxed);
        if target == 0 || lparam.0 == 0 || !same_user(HWND(wparam.0 as *mut _)) {
            return LRESULT(0);
        }
        let data = unsafe { &*(lparam.0 as *const COPYDATASTRUCT) };
        if data.dwData != DATA_TAG || data.cbData == 0 || data.cbData > 64 || data.lpData.is_null() {
            return LRESULT(0);
        }
        let bytes = unsafe { std::slice::from_raw_parts(data.lpData.cast::<u8>(), data.cbData as usize) };
        let Some(request) = Request::decode(bytes) else { return LRESULT(0) };
        enqueue(request, HWND(target as *mut _));
        return LRESULT(1);
    }
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

fn make_window(title: &str) -> windows::core::Result<HWND> {
    let instance = unsafe { GetModuleHandleW(None)? };
    let class = WNDCLASSW {
        lpfnWndProc: Some(receiver),
        hInstance: instance.into(),
        lpszClassName: CLASS,
        ..Default::default()
    };
    // Re-registering in a process that already created a test sender is harmless.
    unsafe {
        RegisterClassW(&class);
    }
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            &HSTRING::from(title),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(instance.into()),
            None,
        )
    }
}

pub struct Instance {
    _mutex: OwnedHandle,
    title: String,
    receiver: Option<HWND>,
}

impl Instance {
    pub fn listen(&mut self, target: HWND) -> windows::core::Result<()> {
        DESTINATION.store(target.0 as isize, Ordering::Relaxed);
        self.receiver = Some(make_window(&self.title)?);
        Ok(())
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        DESTINATION.store(0, Ordering::Relaxed);
        if let Some(window) = self.receiver.take() {
            let _ = unsafe { DestroyWindow(window) };
        }
    }
}

/// `None`: the existing process accepted this launch, so this process can exit before GPU initialization.
pub fn enter(request: Request) -> Result<Option<Instance>, String> {
    enter_named(request, "DeskMeltClient")
}

fn enter_named(request: Request, scope: &str) -> Result<Option<Instance>, String> {
    let sid = user_sid(unsafe { GetCurrentProcess() }).map_err(|e| e.to_string())?;
    let title = format!("{scope}.{sid}");
    let name = HSTRING::from(format!("Local\\{title}"));
    let mutex = unsafe { CreateMutexW(None, false, &name) }.map_err(|e| e.to_string())?;
    let exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    let mutex = OwnedHandle(mutex);
    if !exists {
        return Ok(Some(Instance { _mutex: mutex, title, receiver: None }));
    }
    let started = Instant::now();
    let target = loop {
        if let Ok(window) = unsafe { FindWindowExW(Some(HWND_MESSAGE), None, CLASS, &HSTRING::from(&title)) } {
            if !window.is_invalid() {
                break window;
            }
        }
        if started.elapsed() >= Duration::from_secs(5) {
            return Err("DeskMelt did not become ready in time.".into());
        }
        std::thread::sleep(Duration::from_millis(25));
    };
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(target, Some(&mut pid));
    }
    if !same_user(target) {
        return Err("Cannot contact this DeskMelt instance.".into());
    }
    let _ = unsafe { AllowSetForegroundWindow(pid) };
    let source = make_window("").map_err(|e| e.to_string())?;
    let payload = request.encode();
    let data =
        COPYDATASTRUCT { dwData: DATA_TAG, cbData: payload.len() as u32, lpData: payload.as_ptr().cast_mut().cast() };
    let mut result = 0;
    let sent = unsafe {
        SendMessageTimeoutW(
            target,
            WM_COPYDATA,
            WPARAM(source.0 as usize),
            LPARAM(&data as *const _ as isize),
            SMTO_ABORTIFHUNG | SMTO_BLOCK | SMTO_ERRORONEXIT,
            2000,
            Some(&mut result),
        )
    };
    let _ = unsafe { DestroyWindow(source) };
    if sent.0 == 0 || result != 1 {
        return Err("DeskMelt is not responding. Try again after it is ready.".into());
    }
    Ok(None)
}

pub fn enqueue(request: Request, target: HWND) {
    let mut queue = REQUESTS.lock().expect("launcher requests");
    if !queue.contains(&request) {
        queue.push_back(request);
    }
    drop(queue);
    let _ = unsafe { PostMessageW(Some(target), WM_REQUESTS, WPARAM(0), LPARAM(0)) };
}

pub fn next_request() -> Option<Request> {
    REQUESTS.lock().expect("launcher requests").pop_front()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ipc_accepts_only_versioned_bounded_keys() {
        for request in [Request::ShowMain, Request::Launch(uuid::Uuid::new_v4())] {
            assert_eq!(Request::decode(request.encode().as_bytes()), Some(request));
        }
        for invalid in ["", "1:launch:../../bad", "2:show", "1:show\0", "1:launch:"] {
            assert!(Request::decode(invalid.as_bytes()).is_none());
        }
        assert!(Request::decode(&[b'x'; 65]).is_none());
    }

    /// The child only forwards an opaque test request; it cannot initialize GPU/network or launch installed apps.
    #[test]
    #[ignore]
    fn forwarding_child() {
        let scope = std::env::var("DM_PROXY_TEST_SCOPE").expect("test scope");
        let key = std::env::var("DM_PROXY_TEST_KEY").expect("test key").parse().unwrap();
        assert!(enter_named(Request::Launch(key), &scope).unwrap().is_none());
    }

    #[test]
    fn simultaneous_launchers_wait_for_receiver_and_coalesce_in_the_primary() {
        let _serial = TEST_LOCK.lock().unwrap();
        use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, MSG, PM_REMOVE, PeekMessageW};
        let scope = format!("DeskMeltLauncherTest.{}", uuid::Uuid::new_v4());
        let key = uuid::Uuid::new_v4();
        let mut primary = enter_named(Request::ShowMain, &scope).unwrap().expect("primary");
        let start_child = || {
            std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "single_instance::tests::forwarding_child", "--ignored", "--nocapture"])
                .env("DM_PROXY_TEST_SCOPE", &scope)
                .env("DM_PROXY_TEST_KEY", key.to_string())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .unwrap()
        };
        let mut first = start_child();
        let mut second = start_child();
        std::thread::sleep(Duration::from_millis(100));
        let target = make_window("test-events").unwrap();
        primary.listen(target).unwrap();
        let started = Instant::now();
        loop {
            let mut message = MSG::default();
            while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
                unsafe {
                    DispatchMessageW(&message);
                }
            }
            let a = first.try_wait().unwrap();
            let b = second.try_wait().unwrap();
            if let (Some(a), Some(b)) = (a, b) {
                assert!(a.success() && b.success());
                break;
            }
            if started.elapsed() > Duration::from_secs(10) {
                let _ = first.kill();
                let _ = second.kill();
                let _ = first.wait();
                let _ = second.wait();
                panic!("test launcher timeout");
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(next_request(), Some(Request::Launch(key)));
        assert_eq!(next_request(), None);
        drop(primary);
        let _ = unsafe { DestroyWindow(target) };
    }
}

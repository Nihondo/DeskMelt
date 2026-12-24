//! Toast notifications for clients (`NotificationWatcher` on the Mac, protocol 18). `UserNotificationListener` lists the
//! toasts in the action center; the list is read once a second while a client wants notifications, because its change
//! event does not work for an app without package identity (reported for unpackaged apps, checked by spike S20).

use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use dm_core::notification::{AppWindow, Seen, is_own_app, opened_window, split_text, toast_has_unique_id, toast_matches, windows_of_app};
use dm_protocol::{RemoteNotification, WindowInfo};
use windows::UI::Notifications::Management::{UserNotificationListener, UserNotificationListenerAccessStatus};
use windows::UI::Notifications::{KnownNotificationBindings, NotificationKinds};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, IUIAutomation, IUIAutomationElement, IUIAutomationInvokePattern, TreeScope_Children,
    TreeScope_Descendants, UIA_InvokePatternId,
};
use windows::core::Result;

use crate::log;
use crate::win::catalog::Registry;
use crate::win::input::{self, FocusMethod};
use crate::win::{app, apps, known_folder, session_state};

/// How the system answers the server's request to read notifications.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Allowed,
    Denied,
    /// Not asked yet.
    Unspecified,
}

impl From<UserNotificationListenerAccessStatus> for Access {
    fn from(status: UserNotificationListenerAccessStatus) -> Self {
        match status {
            UserNotificationListenerAccessStatus::Allowed => Access::Allowed,
            UserNotificationListenerAccessStatus::Denied => Access::Denied,
            _ => Access::Unspecified,
        }
    }
}

/// A toast as the system lists it.
#[derive(Clone, Debug)]
pub struct Toast {
    pub id: u32,
    /// `AppInfo.AppUserModelId`.
    pub aumid: String,
    pub app_name: String,
    /// The text elements of the generic toast binding.
    pub texts: Vec<String>,
}

pub fn access_status() -> Result<Access> {
    Ok(UserNotificationListener::Current()?.GetAccessStatus()?.into())
}

/// Asks the system for the permission (once; later calls return the answer given). Blocks until it is answered, so
/// not on an STA thread.
pub fn request_access() -> Result<Access> {
    Ok(UserNotificationListener::Current()?.RequestAccessAsync()?.join()?.into())
}

/// The toasts in the action center.
pub fn toasts() -> Result<Vec<Toast>> {
    let list = UserNotificationListener::Current()?.GetNotificationsAsync(NotificationKinds::Toast)?.join()?;
    let binding_name = KnownNotificationBindings::ToastGeneric()?;
    let mut toasts = Vec::new();
    for notification in list {
        let info = notification.AppInfo()?;
        let mut texts = Vec::new();
        if let Ok(binding) = notification.Notification().and_then(|n| n.Visual()).and_then(|v| v.GetBinding(&binding_name)) {
            for element in binding.GetTextElements()? {
                texts.push(element.Text()?.to_string());
            }
        }
        toasts.push(Toast {
            id: notification.Id()?,
            aumid: info.AppUserModelId()?.to_string(),
            app_name: info.DisplayInfo()?.DisplayName()?.to_string(),
            texts,
        });
    }
    Ok(toasts)
}

/// What `open` needs to know about a toast sent earlier.
#[derive(Clone, Debug)]
struct Recent {
    id: u32,
    aumid: String,
    app_name: String,
    /// The text elements, which the toast shows as its title and body lines.
    texts: Vec<String>,
}

static RECENT: Mutex<Vec<Recent>> = Mutex::new(Vec::new());
const RECENT_LIMIT: usize = 100;

fn remember(toast: &Toast) {
    let mut recent = RECENT.lock().unwrap();
    recent.retain(|known| known.id != toast.id);
    let texts = toast.texts.iter().map(|text| text.trim().to_string()).filter(|text| !text.is_empty()).collect();
    recent.push(Recent { id: toast.id, aumid: toast.aumid.clone(), app_name: toast.app_name.clone(), texts });
    if recent.len() > RECENT_LIMIT {
        recent.remove(0);
    }
}

fn recall(id: u32) -> Option<Recent> {
    RECENT.lock().unwrap().iter().find(|known| known.id == id).cloned()
}

/// Only packaged apps named by a forwarded notification may be resolved outside the normal launchable-app list.
pub fn forwarded_package(aumid: &str) -> Option<app::Identity> {
    if !aumid.contains('!') || !RECENT.lock().unwrap().iter().any(|known| known.aumid.eq_ignore_ascii_case(aumid)) {
        return None;
    }
    app::installed_package(aumid)
}

/// Starts watching. `wanted` says whether a client asked for notifications; `send` gets each new toast.
pub fn start(wanted: impl Fn() -> bool + Send + 'static, send: impl Fn(RemoteNotification) + Send + 'static) {
    let _ = thread::Builder::new().name("notifications".into()).spawn(move || {
        let _ = unsafe { windows::Win32::System::WinRT::RoInitialize(windows::Win32::System::WinRT::RO_INIT_MULTITHREADED) };
        let mut seen = Seen::default();
        let mut access = None;
        let mut logged_error = false;
        loop {
            thread::sleep(Duration::from_secs(1));
            if !wanted() {
                seen.reset();
                continue;
            }
            if access != Some(Access::Allowed) {
                let answered = request_access().or_else(|_| access_status());
                if answered.as_ref().ok() != access.as_ref() {
                    log!("notification access: {answered:?}");
                }
                access = answered.ok();
                if access != Some(Access::Allowed) {
                    continue;
                }
            }
            let toasts = match toasts() {
                Ok(toasts) => toasts,
                Err(error) => {
                    if !logged_error {
                        log!("cannot read notifications: {error}");
                        logged_error = true;
                    }
                    continue;
                }
            };
            logged_error = false;
            let ids: Vec<u32> = toasts.iter().map(|toast| toast.id).collect();
            for id in seen.fresh(&ids) {
                let Some(toast) = toasts.iter().find(|toast| toast.id == id) else { continue };
                // The client on this PC shows forwarded notifications as its own toasts: forwarding those again
                // would loop for ever.
                if is_own_app(&toast.aumid) {
                    continue;
                }
                let (title, body) = split_text(&toast.texts);
                if title.is_empty() && body.is_empty() {
                    continue;
                }
                remember(toast);
                send(RemoteNotification {
                    id,
                    app_id: (!toast.aumid.is_empty()).then(|| toast.aumid.clone()),
                    app_name: toast.app_name.clone(),
                    title,
                    body,
                });
            }
        }
    });
}

/// The windows of the app a toast came from, front first as the registry lists them.
fn windows_of(aumid: &str, app_name: &str, windows: &[WindowInfo]) -> Vec<u32> {
    let app_windows: Vec<AppWindow> = windows
        .iter()
        .filter(|window| window.display_id.is_none())
        .map(|window| AppWindow {
            window_id: window.window_id,
            app_id: window.bundle_id.as_deref().unwrap_or_default(),
            app_name: &window.app_name,
        })
        .collect();
    windows_of_app(aumid, known_folder::path_of_aumid(aumid).as_deref(), app_name, &app_windows)
}

/// Brings the window to the front despite the foreground lock; true when it got there.
fn bring_forward(window: HWND) -> bool {
    [FocusMethod::Plain, FocusMethod::AltTap, FocusMethod::AttachThread]
        .into_iter()
        .any(|method| input::bring_to_front(window, method, Duration::from_millis(400)).is_some())
}

/// Presses the toast that is on screen and shows these texts, as a click on it does (the app then opens its content),
/// for the few seconds it stays there. Windows 11 shows toasts as `FlexibleToastView` elements (`NormalToastView`) of
/// a shell CoreWindow, which have the invoke pattern (checked by spike S20). Only a toast whose title and body lines
/// match (`toast_matches`) and whose visible text identifies exactly the requested current notification is pressed;
/// ambiguous or removed notifications fall back to their app. Needs a multithreaded COM thread.
fn press_toast(id: u32, sent: &[String]) -> bool {
    let Ok(automation) = (unsafe { CoCreateInstance::<_, IUIAutomation>(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) }) else {
        return false;
    };
    let Ok(root) = (unsafe { automation.GetRootElement() }) else { return false };
    let Ok(all) = (unsafe { automation.CreateTrueCondition() }) else { return false };
    let Ok(windows) = (unsafe { root.FindAll(TreeScope_Children, &all) }) else { return false };
    let mut candidates: Vec<(IUIAutomationElement, Vec<String>)> = Vec::new();
    for index in 0..unsafe { windows.Length() }.unwrap_or(0) {
        let Ok(window) = (unsafe { windows.GetElement(index) }) else { continue };
        if unsafe { window.CurrentClassName() }.map(|class| class.to_string()).as_deref() != Ok("Windows.UI.Core.CoreWindow") {
            continue;
        }
        let Ok(elements) = (unsafe { window.FindAll(TreeScope_Descendants, &all) }) else { continue };
        // The elements come in document order: a `NormalToastView` starts a toast, its text blocks follow.
        let mut toast: Option<(IUIAutomationElement, Vec<String>)> = None;
        let mut finish = |toast: Option<(IUIAutomationElement, Vec<String>)>| {
            if let Some((element, shown)) = toast
                && toast_matches(&shown, sent)
            {
                candidates.push((element, shown));
            }
        };
        for element in 0..unsafe { elements.Length() }.unwrap_or(0) {
            let Ok(element) = (unsafe { elements.GetElement(element) }) else { continue };
            match unsafe { element.CurrentAutomationId() }.map(|id| id.to_string()).as_deref() {
                Ok("NormalToastView") => {
                    finish(toast.take());
                    toast = Some((element, Vec::new()));
                }
                Ok("Title" | "MessageText") => {
                    if let Some((_, shown)) = toast.as_mut() {
                        shown.push(unsafe { element.CurrentName() }.map(|name| name.to_string()).unwrap_or_default());
                    }
                }
                _ => {}
            }
        }
        finish(toast.take());
    }
    let [(toast, shown)] = candidates.as_slice() else { return false };
    // The visible text alone cannot distinguish a removed toast from a newer one with the same text.
    let Ok(current) = toasts() else { return false };
    let current: Vec<_> = current.into_iter().map(|toast| (toast.id, toast.texts)).collect();
    if !toast_has_unique_id(shown, id, &current) {
        return false;
    }
    let Ok(invoke) = (unsafe { toast.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) }) else { return false };
    unsafe { invoke.Invoke() }.is_ok()
}

/// How long a window that was there already is waited out after a press, in case the app opens another one.
const OPENING_GRACE: Duration = Duration::from_millis(1500);

/// Clicks the toast `id` while it is on screen, else brings its app forward (starting it if it is not running), and
/// returns the app's front window; None when it has none to show, or while the session is locked
/// (`AppLauncher` / `NotificationWatcher.open` on the Mac). Blocks for seconds: run it on a thread of its own, which
/// must be multithreaded COM.
pub fn open(registry: &Mutex<Registry>, id: u32, app_id: Option<&str>) -> Option<u32> {
    if !session_state::current().accepts_input() {
        return None;
    }
    let (aumid, app_name, texts, was_forwarded) = match recall(id) {
        Some(recent) => (recent.aumid, recent.app_name, recent.texts, true),
        None => (app_id.unwrap_or_default().to_string(), String::new(), Vec::new(), false),
    };
    let list = || registry.lock().unwrap().list();
    let before = app_windows(registry, &windows_of(&aumid, &app_name, &list()));
    let ids_before = ids(&before);
    let front_before = front(&before);
    let is_pressed = !texts.is_empty() && press_toast(id, &texts);
    let started = Instant::now();
    loop {
        let now = app_windows(registry, &windows_of(&aumid, &app_name, &list()));
        if !is_pressed {
            if let Some(window) = front_of(&now, true) {
                return Some(window);
            }
            break;
        }
        // The press makes the app show something: a new window or another one in front. The app brings it forward
        // itself. Windows that were there already only answer once the app has had time to open another.
        let ids_now = ids(&now);
        if let Some(window) = opened_window(&ids_before, front_before, &ids_now, front(&now)) {
            return Some(window);
        }
        let waited = started.elapsed();
        if !before.is_empty() && waited > OPENING_GRACE {
            return front_of(&now, false);
        }
        if waited > Duration::from_secs(8) {
            break;
        }
        thread::sleep(Duration::from_millis(250));
    }
    if is_pressed {
        return None;
    }
    // Not running: start it, as Launch does for the Apps row, and wait for a window.
    let windows = list();
    let candidates = apps::list(&windows);
    let identity = candidates
        .iter()
        .find(|app| !aumid.is_empty() && app.identity.id.eq_ignore_ascii_case(&aumid))
        .map(|app| app.identity.clone())
        .or_else(|| (was_forwarded && aumid.contains('!')).then(|| app::installed_package(&aumid)).flatten())
        .or_else(|| {
            candidates
                .into_iter()
                .find(|app| !app_name.is_empty() && app.identity.name.eq_ignore_ascii_case(&app_name))
                .map(|app| app.identity)
        })?;
    if !apps::launch(&identity) {
        return None;
    }
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(15) {
        thread::sleep(Duration::from_millis(250));
        let found: Vec<u32> = list()
            .iter()
            .filter(|window| window.bundle_id.as_deref().is_some_and(|id| id.eq_ignore_ascii_case(&identity.id)))
            .map(|window| window.window_id)
            .collect();
        if let Some(window) = front_of(&app_windows(registry, &found), false) {
            return Some(window);
        }
    }
    None
}

/// The offered windows among `ids`, with their handles.
fn app_windows(registry: &Mutex<Registry>, ids: &[u32]) -> Vec<(u32, HWND)> {
    let registry = registry.lock().unwrap();
    ids.iter().filter_map(|&id| registry.window(id).map(|hwnd| (id, hwnd))).collect()
}

fn ids(windows: &[(u32, HWND)]) -> Vec<u32> {
    windows.iter().map(|(id, _)| *id).collect()
}

/// The window in front, if it is one of these.
fn front(windows: &[(u32, HWND)]) -> Option<u32> {
    windows.iter().find(|(_, hwnd)| input::is_in_front(*hwnd)).map(|(id, _)| *id)
}

/// The one of `windows` that is in front, else the first that is still offered; `forward` brings that one to the front.
fn front_of(windows: &[(u32, HWND)], forward: bool) -> Option<u32> {
    let (id, hwnd) = windows.iter().find(|(_, hwnd)| input::is_in_front(*hwnd)).or_else(|| windows.first()).copied()?;
    if forward {
        bring_forward(hwnd);
    }
    Some(id)
}

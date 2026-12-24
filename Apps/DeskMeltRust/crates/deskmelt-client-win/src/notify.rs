//! Notifications of the servers (`RemoteNotificationPresenter` on the Mac): each one that appears on a server is shown
//! as a toast of this app, and a click asks the server to open the app's window (`openNotification`).
//!
//! The client is not packaged, so it registers an AppUserModelID under `HKCU\Software\Classes\AppUserModelId` (without
//! it the toast is not shown: spike S24) and makes it the process's. The click arrives in this process, from the toast's
//! `Activated` event, while it runs (also after its connection ended: the click connects again, W-77); toasts are removed
//! from the action center when it ends, since a click on one later would have nothing to talk to.

use std::path::PathBuf;
use std::sync::Mutex;

use dm_protocol::RemoteNotification;
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey, RegCreateKeyExW, RegSetValueExW};
use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
use windows::core::{HSTRING, IInspectable, PCWSTR, w};

const AUMID: &str = "DeskMelt.Client";
const GROUP: &str = "DeskMelt";
/// The toasts kept alive so that their `Activated` handlers stay registered.
const KEPT: usize = 32;

static SHOWN: Mutex<Vec<ToastNotification>> = Mutex::new(Vec::new());

/// Registers the AppUserModelID (the name the toasts carry) and makes it the process's. Once, at start.
pub fn register() {
    unsafe {
        let mut key = HKEY::default();
        let path = HSTRING::from(format!("Software\\Classes\\AppUserModelId\\{AUMID}"));
        let created = RegCreateKeyExW(HKEY_CURRENT_USER, PCWSTR(path.as_ptr()), None, PCWSTR::null(), REG_OPTION_NON_VOLATILE, KEY_WRITE, None, &mut key, None);
        if created == ERROR_SUCCESS {
            let name: Vec<u8> = "DeskMelt".encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
            let _ = RegSetValueExW(key, w!("DisplayName"), None, REG_SZ, Some(&name));
            let _ = RegCloseKey(key);
        } else {
            dm_win::log!("cannot register the notification name: {created:?}");
        }
        if let Err(error) = SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(AUMID)) {
            dm_win::log!("cannot set the process's AppUserModelID: {error}");
        }
    }
}

fn escape(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '&' => "&amp;".to_string(),
            '<' => "&lt;".to_string(),
            '>' => "&gt;".to_string(),
            '"' => "&quot;".to_string(),
            '\'' => "&apos;".to_string(),
            other => other.to_string(),
        })
        .collect()
}

fn icon_file(app_id: &str, png: &[u8]) -> Option<PathBuf> {
    let name: String = app_id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' }).collect();
    let folder = crate::store::local().join("NotificationIcons");
    std::fs::create_dir_all(&folder).ok()?;
    let path = folder.join(format!("{name}.png"));
    if std::fs::read(&path).ok().as_deref() != Some(png) {
        std::fs::write(&path, png).ok()?;
    }
    Some(path)
}

/// The launch string of a toast: which notification of which connection, and the app it belongs to.
fn launch_string(connection: u32, notification: &RemoteNotification) -> String {
    format!("deskmelt-notification={connection}:{}", notification.id)
}

/// Shows one notification. Runs on the driver's thread.
pub fn show(connection: u32, notification: RemoteNotification, server_name: String, icon: Option<Vec<u8>>) {
    thread_local! {
        static COM: () = unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); };
    }
    COM.with(|()| ());
    let title = if notification.title.is_empty() { notification.app_name.clone() } else { notification.title.clone() };
    let attribution = format!("{} · {}", notification.app_name, server_name);
    let logo = match (&icon, &notification.app_id) {
        (Some(png), Some(app_id)) => icon_file(app_id, png).map(|path| format!("<image placement=\"appLogoOverride\" src=\"file:///{}\"/>", escape(&path.display().to_string().replace('\\', "/")))),
        _ => None,
    };
    let body = if notification.body.is_empty() { String::new() } else { format!("<text>{}</text>", escape(&notification.body)) };
    let xml = format!(
        "<toast launch=\"{}\" activationType=\"foreground\"><visual><binding template=\"ToastGeneric\">{}<text>{}</text>{}<text placement=\"attribution\">{}</text></binding></visual></toast>",
        escape(&launch_string(connection, &notification)),
        logo.unwrap_or_default(),
        escape(&title),
        body,
        escape(&attribution),
    );
    let result = (|| -> windows::core::Result<()> {
        let document = XmlDocument::new()?;
        document.LoadXml(&HSTRING::from(xml))?;
        let toast = ToastNotification::CreateToastNotification(&document)?;
        toast.SetTag(&HSTRING::from(format!("{connection}-{}", notification.id)))?;
        toast.SetGroup(&HSTRING::from(GROUP))?;
        let (id, app_id) = (notification.id, notification.app_id.clone());
        toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(move |_, _| {
            dm_win::log!("notification {id} of connection {connection} was clicked");
            // Not answered here, on a pool thread: the UI thread owns the connections, and connects again if this one ended.
            crate::app::notification_clicked(connection, id, app_id.clone());
            Ok(())
        }))?;
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(AUMID))?.Show(&toast)?;
        let mut shown = SHOWN.lock().expect("shown");
        shown.push(toast);
        if shown.len() > KEPT {
            shown.remove(0);
        }
        Ok(())
    })();
    match result {
        Ok(()) => dm_win::log!("notification {} of connection {connection} shown", notification.id),
        Err(error) => dm_win::log!("cannot show notification {} of connection {connection}: {error}", notification.id),
    }
}

/// The client ends: its toasts would have nothing to answer a click.
pub fn clear() {
    let _ = (|| -> windows::core::Result<()> {
        ToastNotificationManager::History()?.ClearWithId(&HSTRING::from(AUMID))
    })();
    SHOWN.lock().expect("shown").clear();
}

//! What the app keeps for one server between connections (A-12/A-13): the order the windows and apps were opened in (for the
//! "last opened" sort), and the icons of its apps (G-46) so that the tiles have them before the server answers. The same
//! files as the Windows client's: `dm_client_core::window_list`, `app_list` and `app_icon_cache`.
//!
//! The history itself is `dm_client_core::client_history`, one per app shared by every connection and written on a thread of
//! its own (G-83 G, 2026-12-07). Before this each connection kept its own copy of the files and wrote it from the connection's
//! thread: with two servers connected the last writer dropped the other's changes.
//!
//! A window counts as opened when the connection says it was presented (`Output::WindowPresented`), as in the Windows
//! client (`deskmelt-client-win/src/app.rs`). Nothing here talks to the server.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use dm_client_core::app_icon_cache::CachedIcon;
use dm_client_core::app_list::AppListSortOrder;
use dm_client_core::client_history::{ClientHistory, HistoryFiles};
use dm_client_core::window_list::{WindowListHistory, WindowListSortOrder};
use dm_protocol::{LaunchableApp, WindowInfo};
use uuid::Uuid;

/// The one history of the app's files folder (a map only so that tests can use folders of their own).
fn shared(directory: &str) -> Arc<ClientHistory> {
    static HISTORIES: OnceLock<Mutex<HashMap<PathBuf, Arc<ClientHistory>>>> = OnceLock::new();
    let directory = PathBuf::from(directory);
    let mut histories = HISTORIES.get_or_init(Mutex::default).lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    Arc::clone(histories.entry(directory.clone()).or_insert_with(|| {
        let files = HistoryFiles {
            window_history: directory.join("window_history.json"),
            app_history: directory.join("app_history.json"),
            app_icons: directory.join("AppIcons"),
        };
        Arc::new(ClientHistory::open(files, Box::new(|message| log::warn!("{message}"))))
    }))
}

pub struct ServerData {
    host_key: String,
    instance: Option<Uuid>,
    history: Arc<ClientHistory>,
    /// The app of each window that was opened, by the server's window id: the window's presented message does not say.
    bundles: HashMap<u32, String>,
}

impl ServerData {
    /// `directory` is the app's private files folder; `host_key` is `host:port`.
    pub fn new(directory: &str, host_key: &str) -> Self {
        Self { host_key: host_key.to_string(), instance: None, history: shared(directory), bundles: HashMap::new() }
    }

    /// The icons kept from the last connections, to show before the server answers.
    pub fn kept_icons(&mut self) -> HashMap<String, CachedIcon> {
        self.history.load_icons(&self.host_key)
    }

    /// The window history, for the connection (it asks for the thumbnails in the order of the cards).
    pub fn window_history(&self) -> WindowListHistory {
        self.history.window_history()
    }

    /// The server's identity for the history: ids of a server that started again are not the old ones.
    pub fn begin_history(&mut self, instance: Option<Uuid>) {
        self.instance = instance;
        self.history.begin(&self.host_key, instance);
    }

    /// A window was opened here: remember its app for when it is presented.
    pub fn opened(&mut self, window_id: u32, bundle_id: Option<&str>) {
        if let Some(bundle) = bundle_id.filter(|bundle| !bundle.is_empty()) {
            self.bundles.insert(window_id, bundle.to_string());
        }
    }

    /// A window was shown: it and its app become the most recently opened.
    pub fn presented(&mut self, window_id: u32, process_id: i32) {
        self.history.record_window(&self.host_key, self.instance, window_id, process_id);
        if let Some(bundle) = self.bundles.get(&window_id) {
            self.history.record_app(&self.host_key, bundle);
        }
    }

    /// The server sent an icon that is not what was kept (or none): keep it, or drop the copy. Failures to write are only
    /// logged: the icon is shown anyway and asked for again next time.
    pub fn icon_changed(&mut self, bundle_id: &str, png: Option<&[u8]>, modified_at: Option<i64>) {
        self.history.icon_changed(&self.host_key, bundle_id, png.map(<[u8]>::to_vec), modified_at);
    }

    /// The windows in the order of the cards.
    pub fn sorted_windows(&self, windows: &[WindowInfo], order: WindowListSortOrder) -> Vec<WindowInfo> {
        self.history.sorted_windows(windows, order, &self.host_key, self.instance)
    }

    pub fn sorted_apps(&self, apps: &[LaunchableApp], order: AppListSortOrder) -> Vec<LaunchableApp> {
        self.history.sorted_apps(apps, order, &self.host_key)
    }
}

/// Forgets what was kept for a server that the user removed from the list (also in the live connections' history: they
/// share it).
pub fn forget(directory: &str, host_key: &str) {
    shared(directory).forget(host_key);
}

#[cfg(test)]
mod tests {
    use super::*;
    use dm_protocol::Rect;

    fn folder(name: &str) -> String {
        let path = std::env::temp_dir().join(format!("deskmelt-serverview-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        path.to_string_lossy().into_owned()
    }

    fn window(id: u32, app: &str, title: &str) -> WindowInfo {
        WindowInfo {
            window_id: id,
            process_id: 7,
            bundle_id: Some(format!("app.{app}")),
            app_name: app.into(),
            title: title.into(),
            frame: Rect::new(0.0, 0.0, 100.0, 100.0),
            close_button_origin: None,
            close_button_bounds: None,
            button_background: None,
            display_id: None,
            is_minimized: None,
            is_frontmost: None,
            is_input_blocked: None,
        }
    }

    #[test]
    fn the_last_opened_window_and_app_come_first_and_are_kept() {
        let directory = folder("history");
        let instance = Some(Uuid::from_u128(5));
        let mut data = ServerData::new(&directory, "mac:47800");
        data.begin_history(instance);
        data.opened(2, Some("app.B"));
        data.presented(2, 7);
        data.opened(1, Some("app.A"));
        data.presented(1, 7);
        let windows = [window(1, "A", "x"), window(2, "B", "y"), window(3, "C", "z")];
        let ids = |sorted: Vec<WindowInfo>| sorted.iter().map(|w| w.window_id).collect::<Vec<_>>();
        assert_eq!(ids(data.sorted_windows(&windows, WindowListSortOrder::LastOpened)), [1, 2, 3]);
        let apps = [
            LaunchableApp { bundle_id: "app.B".into(), name: "B".into(), is_running: false, is_in_dock: true, modified_at: None },
            LaunchableApp { bundle_id: "app.A".into(), name: "A".into(), is_running: false, is_in_dock: true, modified_at: None },
        ];
        let first = |sorted: Vec<LaunchableApp>| sorted[0].bundle_id.clone();
        assert_eq!(first(data.sorted_apps(&apps, AppListSortOrder::LastOpened)), "app.A");
        // Another connection to the same server (the history is shared) finds the same order, for the same server instance;
        // a new start of the app reads it from the files (`client_history`'s tests).
        assert!(shared(&directory).flush());
        assert!(std::path::Path::new(&directory).join("window_history.json").exists());
        let mut again = ServerData::new(&directory, "mac:47800");
        again.begin_history(instance);
        assert_eq!(ids(again.sorted_windows(&windows, WindowListSortOrder::LastOpened)), [1, 2, 3]);
        assert_eq!(first(again.sorted_apps(&apps, AppListSortOrder::LastOpened)), "app.A");
    }

    #[test]
    fn icons_are_kept_for_the_next_connection_and_forgotten_with_the_server() {
        let directory = folder("icons");
        let mut data = ServerData::new(&directory, "win:47800");
        data.icon_changed("app.A", Some(&[1, 2, 3]), Some(100));
        data.icon_changed("app.B", Some(&[4, 5]), None);
        let mut next = ServerData::new(&directory, "win:47800");
        let kept = next.kept_icons();
        assert_eq!(kept["app.A"].png, vec![1, 2, 3]);
        assert_eq!(kept["app.A"].modified_at, Some(100));
        assert_eq!(kept["app.B"].modified_at, None);
        // An app that has no icon any more loses its copy.
        next.icon_changed("app.B", None, None);
        assert!(!ServerData::new(&directory, "win:47800").kept_icons().contains_key("app.B"));
        // Another server's icons are not touched, and removing the server removes only its own.
        ServerData::new(&directory, "mac:47800").icon_changed("app.A", Some(&[9]), None);
        forget(&directory, "win:47800");
        assert!(ServerData::new(&directory, "win:47800").kept_icons().is_empty());
        assert_eq!(ServerData::new(&directory, "mac:47800").kept_icons()["app.A"].png, vec![9]);
    }
}

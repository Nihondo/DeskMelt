//! What the client keeps between connections, for every server (G-83 G, 2026-12-07): the order the windows and apps were opened
//! in (the "last opened" sort, `window_list` / `app_list`) and the icons of the servers' apps (`app_icon_cache`, G-46).
//!
//! One `ClientHistory` serves the whole app, shared by every connection, and every file is written on a thread of its own:
//! writing can be slow (a virus scanner looks at each new file), and neither the UI thread nor the thread of a connection may
//! wait for it. Before this, Android kept a copy of both history files per connection and wrote it from the connection's
//! thread, so with two servers connected the last writer dropped the other's changes, and a server removed from the list came
//! back with the next write of a live connection; the Windows client wrote the histories on its UI thread.
//!
//! Jobs run in the order they were asked for: a `load_icons` sees every icon stored before it, and the last write of a file
//! is the newest state. A history file is written to a temporary file and renamed, so a crash never leaves half of one.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

use dm_protocol::{LaunchableApp, WindowInfo};
use uuid::Uuid;

use crate::app_icon_cache::{AppIconCache, CachedIcon};
use crate::app_list::{AppListHistory, AppListSortOrder};
use crate::window_list::{WindowListHistory, WindowListSortOrder};

/// How long a caller waits for the icons of a server; without them the icons come from the server as they did before.
const LOAD_TIMEOUT: Duration = Duration::from_secs(2);
/// How long `flush` waits for the files to be written.
const FLUSH_TIMEOUT: Duration = Duration::from_secs(5);

/// Where the files are: each client keeps its own names (the Windows client's are older than Android's).
#[derive(Clone, Debug)]
pub struct HistoryFiles {
    pub window_history: PathBuf,
    pub app_history: PathBuf,
    /// The folder of the icons.
    pub app_icons: PathBuf,
}

/// Tells the app that a file could not be written (its log); the history in memory is kept.
pub type ReportError = Box<dyn Fn(String) + Send>;

enum Job {
    Write { path: PathBuf, text: String },
    LoadIcons { host_key: String, reply: Sender<HashMap<String, CachedIcon>> },
    StoreIcon { host_key: String, bundle_id: String, png: Vec<u8>, modified_at: Option<i64> },
    RemoveIcon { host_key: String, bundle_id: String },
    ForgetIcons { host_key: String },
    Flush(Sender<()>),
}

struct Histories {
    windows: WindowListHistory,
    apps: AppListHistory,
}

pub struct ClientHistory {
    files: HistoryFiles,
    histories: Mutex<Histories>,
    jobs: Sender<Job>,
}

impl ClientHistory {
    /// Reads both histories (a file that is missing or cannot be read: an empty history) and starts the writing thread.
    pub fn open(files: HistoryFiles, report: ReportError) -> Self {
        let read = |path: &Path| std::fs::read_to_string(path).unwrap_or_default();
        let histories = Histories {
            windows: WindowListHistory::from_json(&read(&files.window_history)),
            apps: AppListHistory::from_json(&read(&files.app_history)),
        };
        let (jobs, receiver) = channel::<Job>();
        let icons = files.app_icons.clone();
        let started = std::thread::Builder::new().name("client-history".into()).spawn(move || {
            let mut cache = AppIconCache::new(icons);
            for job in receiver {
                let result = match job {
                    Job::Write { path, text } => write_replacing(&path, &text),
                    Job::LoadIcons { host_key, reply } => {
                        let _ = reply.send(cache.load(&host_key));
                        Ok(())
                    }
                    Job::StoreIcon { host_key, bundle_id, png, modified_at } => cache.store(&host_key, &bundle_id, &png, modified_at),
                    Job::RemoveIcon { host_key, bundle_id } => cache.remove(&host_key, &bundle_id),
                    Job::ForgetIcons { host_key } => cache.forget(&host_key),
                    Job::Flush(done) => {
                        let _ = done.send(());
                        Ok(())
                    }
                };
                if let Err(error) = result {
                    report(format!("client history: {error}"));
                }
            }
        });
        if let Err(error) = started {
            // Without the thread nothing is written; the histories still work in memory for this run.
            eprintln!("cannot start the client history thread: {error}");
        }
        Self { files, histories: Mutex::new(histories), jobs }
    }

    /// The server's identity for the window history: the ids of a server that started again are not the old ones.
    pub fn begin(&self, host_key: &str, instance: Option<Uuid>) {
        self.change_windows(|windows| windows.begin(host_key, instance));
    }

    /// A window was shown: it becomes the most recently opened of its server.
    pub fn record_window(&self, host_key: &str, instance: Option<Uuid>, window_id: u32, process_id: i32) {
        self.change_windows(|windows| windows.record(host_key, instance, window_id, process_id));
    }

    /// An app was opened (one of its windows was shown, or it was launched): it becomes the most recently opened.
    pub fn record_app(&self, host_key: &str, bundle_id: &str) {
        self.change_apps(|apps| apps.record(host_key, bundle_id));
    }

    /// Forgets a server that the user removed from the list: its windows, apps and icons.
    pub fn forget(&self, host_key: &str) {
        self.change_windows(|windows| windows.forget(host_key));
        self.change_apps(|apps| apps.forget(host_key));
        let _ = self.jobs.send(Job::ForgetIcons { host_key: host_key.to_string() });
    }

    /// The window history, for the connections (they ask for the thumbnails in the order of the cards).
    pub fn window_history(&self) -> WindowListHistory {
        self.lock().windows.clone()
    }

    /// The windows of a server in the order of the cards.
    pub fn sorted_windows(&self, windows: &[WindowInfo], order: WindowListSortOrder, host_key: &str, instance: Option<Uuid>) -> Vec<WindowInfo> {
        self.lock().windows.sorted(windows, order, host_key, instance)
    }

    /// The apps of a server in the order of the tiles.
    pub fn sorted_apps(&self, apps: &[LaunchableApp], order: AppListSortOrder, host_key: &str) -> Vec<LaunchableApp> {
        self.lock().apps.sorted(apps, order, host_key)
    }

    /// The icons kept for a server, by bundle ID: empty when there are none, or the thread does not answer in time.
    pub fn load_icons(&self, host_key: &str) -> HashMap<String, CachedIcon> {
        let (reply, answer) = channel();
        if self.jobs.send(Job::LoadIcons { host_key: host_key.to_string(), reply }).is_err() {
            return HashMap::new();
        }
        answer.recv_timeout(LOAD_TIMEOUT).unwrap_or_default()
    }

    /// The server sent an icon that is not what was kept (`png`), or has none for the app any more (`None`); `modified_at`
    /// is the date the server listed the app with, kept with the icon.
    pub fn icon_changed(&self, host_key: &str, bundle_id: &str, png: Option<Vec<u8>>, modified_at: Option<i64>) {
        let (host_key, bundle_id) = (host_key.to_string(), bundle_id.to_string());
        let _ = self.jobs.send(match png {
            Some(png) => Job::StoreIcon { host_key, bundle_id, png, modified_at },
            None => Job::RemoveIcon { host_key, bundle_id },
        });
    }

    /// Waits until everything asked for so far is written (the app is closing; tests). False when it took too long.
    pub fn flush(&self) -> bool {
        let (done, finished) = channel();
        self.jobs.send(Job::Flush(done)).is_ok() && finished.recv_timeout(FLUSH_TIMEOUT).is_ok()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Histories> {
        self.histories.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn change_windows(&self, change: impl FnOnce(&mut WindowListHistory)) {
        let mut histories = self.lock();
        change(&mut histories.windows);
        // Sent while the lock is held, so the writes reach the thread in the order of the changes.
        let _ = self.jobs.send(Job::Write { path: self.files.window_history.clone(), text: histories.windows.to_json() });
    }

    fn change_apps(&self, change: impl FnOnce(&mut AppListHistory)) {
        let mut histories = self.lock();
        change(&mut histories.apps);
        let _ = self.jobs.send(Job::Write { path: self.files.app_history.clone(), text: histories.apps.to_json() });
    }
}

/// Writes a file through a temporary one beside it, so that it is either the old or the new one.
fn write_replacing(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let temporary = path.with_extension("json.tmp");
    std::fs::write(&temporary, text)?;
    std::fs::rename(temporary, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn files(name: &str) -> HistoryFiles {
        let folder = std::env::temp_dir().join(format!("deskmelt-client-history-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        HistoryFiles { window_history: folder.join("windows.json"), app_history: folder.join("apps.json"), app_icons: folder.join("AppIcons") }
    }

    fn quiet() -> ReportError {
        Box::new(|_| {})
    }

    fn app(bundle_id: &str) -> LaunchableApp {
        LaunchableApp { bundle_id: bundle_id.into(), name: bundle_id.into(), is_running: false, is_in_dock: false, modified_at: None }
    }

    fn ids(apps: &[LaunchableApp]) -> Vec<&str> {
        apps.iter().map(|app| app.bundle_id.as_str()).collect()
    }

    #[test]
    fn changes_of_two_servers_are_all_kept_and_survive_a_restart() {
        let files = files("two");
        let history = Arc::new(ClientHistory::open(files.clone(), quiet()));
        // Two connections share one history: neither drops the other's change (Android kept a copy per connection).
        history.record_app("mac:1", "app.a");
        history.record_app("pc:2", "app.b");
        assert!(history.flush());
        let again = ClientHistory::open(files, quiet());
        let apps = [app("app.z"), app("app.a"), app("app.b")];
        assert_eq!(ids(&again.sorted_apps(&apps, AppListSortOrder::LastOpened, "mac:1"))[0], "app.a");
        assert_eq!(ids(&again.sorted_apps(&apps, AppListSortOrder::LastOpened, "pc:2"))[0], "app.b");
    }

    #[test]
    fn a_forgotten_server_does_not_come_back() {
        let files = files("forget");
        let history = ClientHistory::open(files.clone(), quiet());
        history.record_app("mac:1", "app.a");
        history.record_window("mac:1", None, 7, 70);
        history.icon_changed("mac:1", "app.a", Some(vec![1, 2, 3]), Some(5));
        assert_eq!(history.load_icons("mac:1").len(), 1);
        history.forget("mac:1");
        history.record_app("pc:2", "app.b");
        assert!(history.flush());
        let again = ClientHistory::open(files, quiet());
        let apps = [app("app.z"), app("app.a")];
        assert_eq!(ids(&again.sorted_apps(&apps, AppListSortOrder::LastOpened, "mac:1")), ids(&again.sorted_apps(&apps, AppListSortOrder::Registered, "mac:1")),
            "no order is left for the forgotten server");
        assert!(again.load_icons("mac:1").is_empty());
    }

    #[test]
    fn icons_are_kept_and_removed() {
        let history = ClientHistory::open(files("icons"), quiet());
        history.icon_changed("mac:1", "app.a", Some(vec![9]), None);
        assert_eq!(history.load_icons("mac:1").get("app.a").map(|icon| icon.png.clone()), Some(vec![9]));
        history.icon_changed("mac:1", "app.a", None, None);
        assert!(history.load_icons("mac:1").is_empty());
    }

    #[test]
    fn a_file_that_cannot_be_written_is_reported_and_the_history_stays_in_memory() {
        let mut files = files("broken");
        // A folder where the file should be: the rename fails.
        std::fs::create_dir_all(&files.app_history).unwrap();
        files.window_history = files.app_history.join("windows.json");
        let reports = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&reports);
        let history = ClientHistory::open(files, Box::new(move |message| seen.lock().unwrap().push(message)));
        history.record_app("mac:1", "app.a");
        assert!(history.flush());
        assert_eq!(reports.lock().unwrap().len(), 1);
        let apps = [app("app.z"), app("app.a")];
        assert_eq!(ids(&history.sorted_apps(&apps, AppListSortOrder::LastOpened, "mac:1"))[0], "app.a");
    }
}

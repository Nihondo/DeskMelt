//! The app icons that servers sent, kept on disk so that a new connection shows them at once instead of waiting for the
//! app list and one request per app (G-46). The connection still asks for every icon afterwards: an icon that changed
//! replaces its copy here, and an app the server no longer has an icon for loses it.
//!
//! A port of `Packages/DeskMeltKit/Sources/DMClient/AppIconCache.swift` with the same file layout. `index.json` maps
//! each server (`host:port`) and bundle ID to a PNG file named by a UUID: a bundle ID cannot be the file name, since on
//! a Windows server it is a path or an AppUserModelID. The least recently used icons go first when there are too many.
//! Every file is written whole and then moved into place, so an interrupted write leaves the old copy (or a stray file
//! that the next start removes). There is no locking: whoever owns the cache calls it from one thread.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

pub const PER_SERVER_LIMIT: usize = 256;
pub const TOTAL_LIMIT: usize = 2_000;
/// A larger icon is not kept (a server's 256 px PNG is far below this).
pub const LARGEST_ICON: usize = 2_000_000;

const INDEX_FILE: &str = "index.json";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Entry {
    file: String,
    /// Seconds since 1970 of the last time the icon was stored or loaded.
    #[serde(rename = "lastUsed")]
    last_used: u64,
    /// The app's `LaunchableApp.modified_at` when the icon was kept: while the server lists the same date, the icon is
    /// still the app's and need not be asked for. None when the server did not say.
    #[serde(rename = "modifiedAt", default, skip_serializing_if = "Option::is_none")]
    modified_at: Option<i64>,
}

/// An icon kept on disk with the date of the app it belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CachedIcon {
    pub png: Vec<u8>,
    pub modified_at: Option<i64>,
}

type Index = BTreeMap<String, BTreeMap<String, Entry>>;

pub struct AppIconCache {
    root: PathBuf,
    index: Index,
    is_loaded: bool,
    clock: Box<dyn Fn() -> u64 + Send>,
    per_server_limit: usize,
    total_limit: usize,
}

impl AppIconCache {
    pub fn new(root: PathBuf) -> Self {
        Self::with_limits(root, Box::new(seconds_since_epoch), PER_SERVER_LIMIT, TOTAL_LIMIT)
    }

    pub fn with_limits(root: PathBuf, clock: Box<dyn Fn() -> u64 + Send>, per_server_limit: usize, total_limit: usize) -> Self {
        Self { root, index: Index::new(), is_loaded: false, clock, per_server_limit, total_limit }
    }

    /// The icons kept for a server, by bundle ID. Empty when there are none (or the index cannot be read).
    pub fn load(&mut self, host_key: &str) -> HashMap<String, CachedIcon> {
        self.prepare();
        let now = (self.clock)();
        let Some(icons) = self.index.get_mut(host_key) else { return HashMap::new() };
        let mut loaded = HashMap::new();
        icons.retain(|bundle_id, entry| match std::fs::read(self.root.join(&entry.file)) {
            Ok(data) if !data.is_empty() => {
                loaded.insert(bundle_id.clone(), CachedIcon { png: data, modified_at: entry.modified_at });
                entry.last_used = now;
                true
            }
            _ => false,
        });
        if icons.is_empty() {
            self.index.remove(host_key);
        }
        let _ = self.write_index();
        loaded
    }

    /// Keeps the icon of an app, replacing an earlier one, with the date the server listed the app with. Icons that are
    /// empty or too large are not kept.
    pub fn store(&mut self, host_key: &str, bundle_id: &str, png: &[u8], modified_at: Option<i64>) -> io::Result<()> {
        if bundle_id.is_empty() || png.is_empty() || png.len() > LARGEST_ICON {
            return Ok(());
        }
        self.prepare();
        let file = format!("{}.png", uuid::Uuid::new_v4());
        write_whole(&self.root.join(&file), png)?;
        let mut obsolete: Vec<String> = Vec::new();
        let icons = self.index.entry(host_key.to_string()).or_default();
        if let Some(old) = icons.insert(bundle_id.to_string(), Entry { file, last_used: (self.clock)(), modified_at }) {
            obsolete.push(old.file);
        }
        obsolete.extend(self.prune_to_limits());
        let result = self.write_index();
        self.remove_files(&obsolete);
        result
    }

    /// Drops the icon of an app (the server has none).
    pub fn remove(&mut self, host_key: &str, bundle_id: &str) -> io::Result<()> {
        self.prepare();
        let Some(icons) = self.index.get_mut(host_key) else { return Ok(()) };
        let Some(entry) = icons.remove(bundle_id) else { return Ok(()) };
        if icons.is_empty() {
            self.index.remove(host_key);
        }
        let result = self.write_index();
        self.remove_files(&[entry.file]);
        result
    }

    /// Drops every icon of a server (it is forgotten).
    pub fn forget(&mut self, host_key: &str) -> io::Result<()> {
        self.prepare();
        let Some(icons) = self.index.remove(host_key) else { return Ok(()) };
        let result = self.write_index();
        let files: Vec<String> = icons.into_values().map(|entry| entry.file).collect();
        self.remove_files(&files);
        result
    }

    /// Reads the index the first time, and tidies up after an interrupted write: entries whose file is gone, and PNG
    /// files that no entry names.
    fn prepare(&mut self) {
        if self.is_loaded {
            return;
        }
        self.is_loaded = true;
        if let Ok(text) = std::fs::read_to_string(self.root.join(INDEX_FILE))
            && let Ok(saved) = serde_json::from_str::<Index>(&text)
        {
            self.index = saved;
        }
        let files: HashSet<String> = std::fs::read_dir(&self.root)
            .map(|entries| entries.filter_map(Result::ok).filter_map(|entry| entry.file_name().into_string().ok()).collect())
            .unwrap_or_default();
        self.index.retain(|_, icons| {
            icons.retain(|_, entry| is_plain_name(&entry.file) && files.contains(&entry.file));
            !icons.is_empty()
        });
        let named: HashSet<String> = self.index.values().flat_map(|icons| icons.values().map(|entry| entry.file.clone())).collect();
        let strays: Vec<String> =
            files.into_iter().filter(|file| (file.ends_with(".png") || file.ends_with(".tmp")) && !named.contains(file)).collect();
        self.remove_files(&strays);
    }

    /// Drops the least recently used icons of a server over the per-server limit, then of all over the total limit.
    /// Returns the files to delete once the index no longer names them.
    fn prune_to_limits(&mut self) -> Vec<String> {
        let mut removed = Vec::new();
        let mut drop = |index: &mut Index, host_key: &str, bundle_id: &str| {
            if let Some(entry) = index.get_mut(host_key).and_then(|icons| icons.remove(bundle_id)) {
                removed.push(entry.file);
            }
        };
        let oldest_first = |index: &Index, only: Option<&str>| -> Vec<(String, String)> {
            let mut all: Vec<(u64, String, String)> = index
                .iter()
                .filter(|(host_key, _)| only.is_none_or(|only| only == host_key.as_str()))
                .flat_map(|(host_key, icons)| icons.iter().map(move |(id, entry)| (entry.last_used, host_key.clone(), id.clone())))
                .collect();
            all.sort();
            all.into_iter().map(|(_, host_key, id)| (host_key, id)).collect()
        };
        let crowded: Vec<String> =
            self.index.iter().filter(|(_, icons)| icons.len() > self.per_server_limit).map(|(host_key, _)| host_key.clone()).collect();
        for host_key in crowded {
            let excess = self.index[&host_key].len() - self.per_server_limit;
            for (host, id) in oldest_first(&self.index, Some(&host_key)).into_iter().take(excess) {
                drop(&mut self.index, &host, &id);
            }
        }
        let total: usize = self.index.values().map(BTreeMap::len).sum();
        if total > self.total_limit {
            for (host, id) in oldest_first(&self.index, None).into_iter().take(total - self.total_limit) {
                drop(&mut self.index, &host, &id);
            }
        }
        self.index.retain(|_, icons| !icons.is_empty());
        removed
    }

    fn write_index(&self) -> io::Result<()> {
        let text = serde_json::to_string(&self.index).map_err(io::Error::other)?;
        write_whole(&self.root.join(INDEX_FILE), text.as_bytes())
    }

    fn remove_files(&self, names: &[String]) {
        for name in names.iter().filter(|name| is_plain_name(name)) {
            let _ = std::fs::remove_file(self.root.join(name));
        }
    }
}

/// A file name from the index must stay inside the folder.
fn is_plain_name(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\'])
}

/// Writes next to the file and moves it into place, so that a reader never sees half of it.
fn write_whole(path: &Path, data: &[u8]) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let temporary = path.with_extension("tmp");
    std::fs::write(&temporary, data)?;
    std::fs::rename(&temporary, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&temporary);
    })
}

fn seconds_since_epoch() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            Self(std::env::temp_dir().join(format!("deskmelt-app-icon-cache-{}", uuid::Uuid::new_v4())))
        }

        fn png_files(&self) -> Vec<String> {
            let mut names: Vec<String> = std::fs::read_dir(&self.0)
                .map(|entries| entries.filter_map(Result::ok).filter_map(|e| e.file_name().into_string().ok()).collect())
                .unwrap_or_default();
            names.retain(|name| name.ends_with(".png"));
            names
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A clock that moves one second at each reading, so that "least recently used" is unambiguous.
    fn ticking() -> Box<dyn Fn() -> u64 + Send> {
        let seconds = Arc::new(AtomicU64::new(1_000_000));
        Box::new(move || seconds.fetch_add(1, Ordering::SeqCst) + 1)
    }

    fn icon(name: &str) -> Vec<u8> {
        format!("png:{name}").into_bytes()
    }

    fn icons(entries: &[(&str, &str)]) -> HashMap<String, CachedIcon> {
        entries.iter().map(|(id, name)| ((*id).to_string(), CachedIcon { png: icon(name), modified_at: None })).collect()
    }

    #[test]
    fn icons_come_back_after_a_restart() {
        let folder = Folder::new();
        let mut cache = AppIconCache::new(folder.0.clone());
        cache.store("imac:47800", "com.apple.Safari", &icon("safari"), None).unwrap();
        cache.store("imac:47800", "com.apple.mail", &icon("mail"), None).unwrap();
        cache.store("m4:47800", "com.apple.Safari", &icon("other"), None).unwrap();
        let mut reopened = AppIconCache::new(folder.0.clone());
        assert_eq!(reopened.load("imac:47800"), icons(&[("com.apple.Safari", "safari"), ("com.apple.mail", "mail")]));
        assert_eq!(reopened.load("m4:47800"), icons(&[("com.apple.Safari", "other")]));
        assert!(reopened.load("unknown:1").is_empty());
    }

    #[test]
    fn a_bundle_id_that_is_not_a_file_name_is_kept() {
        let folder = Folder::new();
        let mut cache = AppIconCache::new(folder.0.clone());
        let ids = [r"C:\Program Files\Tool\tool.exe", "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App", "../../escape", "日本語/アプリ"];
        for id in ids {
            cache.store("pc:47800", id, &icon(id), None).unwrap();
        }
        let loaded = AppIconCache::new(folder.0.clone()).load("pc:47800");
        assert_eq!(loaded.len(), ids.len());
        assert!(ids.iter().all(|id| loaded.get(*id).map(|kept| &kept.png) == Some(&icon(id))));
        assert!(!folder.0.parent().unwrap().join("escape").exists());
    }

    #[test]
    fn storing_again_replaces_the_icon_and_its_file() {
        let folder = Folder::new();
        let mut cache = AppIconCache::new(folder.0.clone());
        cache.store("h:1", "app", &icon("v1"), None).unwrap();
        cache.store("h:1", "app", &icon("v2"), None).unwrap();
        assert_eq!(cache.load("h:1"), icons(&[("app", "v2")]));
        assert_eq!(folder.png_files().len(), 1);
    }

    #[test]
    fn remove_and_forget_delete_their_files_only() {
        let folder = Folder::new();
        let mut cache = AppIconCache::new(folder.0.clone());
        cache.store("h:1", "a", &icon("a"), None).unwrap();
        cache.store("h:1", "b", &icon("b"), None).unwrap();
        cache.store("g:2", "c", &icon("c"), None).unwrap();
        cache.remove("h:1", "a").unwrap();
        cache.remove("h:1", "missing").unwrap();
        assert_eq!(cache.load("h:1"), icons(&[("b", "b")]));
        assert_eq!(folder.png_files().len(), 2);
        cache.forget("h:1").unwrap();
        assert!(AppIconCache::new(folder.0.clone()).load("h:1").is_empty());
        assert_eq!(AppIconCache::new(folder.0.clone()).load("g:2"), icons(&[("c", "c")]));
        assert_eq!(folder.png_files().len(), 1);
    }

    #[test]
    fn the_oldest_go_first_when_a_server_has_too_many() {
        let folder = Folder::new();
        let mut cache = AppIconCache::with_limits(folder.0.clone(), ticking(), 3, 100);
        for id in ["a", "b", "c", "d"] {
            cache.store("h:1", id, &icon(id), None).unwrap();
        }
        cache.store("g:2", "a", &icon("other"), None).unwrap();
        assert_eq!(cache.load("h:1"), icons(&[("b", "b"), ("c", "c"), ("d", "d")]));
        assert_eq!(cache.load("g:2"), icons(&[("a", "other")]), "another server has its own limit");
        assert_eq!(folder.png_files().len(), 4);
    }

    #[test]
    fn loading_counts_as_using() {
        let folder = Folder::new();
        let mut cache = AppIconCache::with_limits(folder.0.clone(), ticking(), 100, 2);
        cache.store("h:1", "x", &icon("x"), None).unwrap();
        cache.store("h:2", "y", &icon("y"), None).unwrap();
        // "x" was stored first, but used last: "y" is the oldest now.
        cache.load("h:1");
        cache.store("h:3", "z", &icon("z"), None).unwrap();
        assert_eq!(cache.load("h:1"), icons(&[("x", "x")]));
        assert!(cache.load("h:2").is_empty());
        assert_eq!(cache.load("h:3"), icons(&[("z", "z")]));
    }

    #[test]
    fn the_oldest_go_first_when_there_are_too_many_in_all() {
        let folder = Folder::new();
        let mut cache = AppIconCache::with_limits(folder.0.clone(), ticking(), 100, 4);
        for (host, id) in [("a:1", "1"), ("b:1", "2"), ("a:1", "3"), ("b:1", "4"), ("c:1", "5"), ("c:1", "6")] {
            cache.store(host, id, &icon(id), None).unwrap();
        }
        assert_eq!(cache.load("a:1"), icons(&[("3", "3")]));
        assert_eq!(cache.load("b:1"), icons(&[("4", "4")]));
        assert_eq!(cache.load("c:1").len(), 2);
        assert_eq!(folder.png_files().len(), 4);
    }

    #[test]
    fn leftovers_of_an_interrupted_write_are_tidied_up() {
        let folder = Folder::new();
        let mut cache = AppIconCache::new(folder.0.clone());
        cache.store("h:1", "kept", &icon("kept"), None).unwrap();
        cache.store("h:1", "lost", &icon("lost"), None).unwrap();
        // One icon's file disappears (the folder was cleaned), and files nobody names are left behind.
        let index: Index = serde_json::from_str(&std::fs::read_to_string(folder.0.join(INDEX_FILE)).unwrap()).unwrap();
        std::fs::remove_file(folder.0.join(&index["h:1"]["lost"].file)).unwrap();
        std::fs::write(folder.0.join("stray.png"), icon("stray")).unwrap();
        std::fs::write(folder.0.join("half-written.tmp"), b"x").unwrap();
        let mut reopened = AppIconCache::new(folder.0.clone());
        assert_eq!(reopened.load("h:1"), icons(&[("kept", "kept")]));
        assert_eq!(folder.png_files().len(), 1);
        assert!(!folder.0.join("half-written.tmp").exists());
    }

    #[test]
    fn an_index_that_names_a_file_outside_the_folder_is_ignored() {
        let folder = Folder::new();
        std::fs::create_dir_all(&folder.0).unwrap();
        let outside = folder.0.parent().unwrap().join(format!("outside-{}.png", uuid::Uuid::new_v4()));
        std::fs::write(&outside, icon("secret")).unwrap();
        let entry = Entry { file: format!("../{}", outside.file_name().unwrap().to_str().unwrap()), last_used: 1, modified_at: None };
        let index: Index = BTreeMap::from([("h:1".to_string(), BTreeMap::from([("app".to_string(), entry)]))]);
        std::fs::write(folder.0.join(INDEX_FILE), serde_json::to_string(&index).unwrap()).unwrap();
        assert!(AppIconCache::new(folder.0.clone()).load("h:1").is_empty());
        assert!(outside.exists(), "a file outside is never deleted");
        let _ = std::fs::remove_file(&outside);
    }

    #[test]
    fn an_unreadable_index_is_an_empty_cache_that_still_works() {
        let folder = Folder::new();
        std::fs::create_dir_all(&folder.0).unwrap();
        std::fs::write(folder.0.join(INDEX_FILE), "not json").unwrap();
        let mut cache = AppIconCache::new(folder.0.clone());
        assert!(cache.load("h:1").is_empty());
        cache.store("h:1", "a", &icon("a"), None).unwrap();
        assert_eq!(AppIconCache::new(folder.0.clone()).load("h:1"), icons(&[("a", "a")]));
    }

    #[test]
    fn empty_and_oversized_icons_are_not_kept() {
        let folder = Folder::new();
        let mut cache = AppIconCache::new(folder.0.clone());
        cache.store("h:1", "empty", &[], None).unwrap();
        cache.store("h:1", "huge", &vec![0; LARGEST_ICON + 1], None).unwrap();
        cache.store("h:1", "", &icon("x"), None).unwrap();
        assert!(cache.load("h:1").is_empty());
        assert!(folder.png_files().is_empty());
    }

    #[test]
    fn the_index_is_compatible_with_the_swift_clients_layout() {
        // The same JSON shape as `AppIconCache.swift` writes: host → bundle ID → { file, lastUsed }.
        let index: Index = serde_json::from_str(r#"{"imac:47800":{"com.apple.Safari":{"file":"A.png","lastUsed":5}}}"#).unwrap();
        assert_eq!(index["imac:47800"]["com.apple.Safari"], Entry { file: "A.png".into(), last_used: 5, modified_at: None });
        let dated: Index = serde_json::from_str(r#"{"h:1":{"a":{"file":"A.png","lastUsed":5,"modifiedAt":1767225600}}}"#).unwrap();
        assert_eq!(dated["h:1"]["a"].modified_at, Some(1_767_225_600));
    }

    #[test]
    fn the_date_of_the_app_is_kept_with_the_icon_and_replaced_with_it() {
        let folder = Folder::new();
        let mut cache = AppIconCache::new(folder.0.clone());
        cache.store("h:1", "dated", &icon("dated"), Some(1_700_000_000)).unwrap();
        cache.store("h:1", "undated", &icon("undated"), None).unwrap();
        cache.store("h:1", "changed", &icon("changed"), Some(1)).unwrap();
        cache.store("h:1", "changed", &icon("changed"), Some(2)).unwrap();
        let loaded = AppIconCache::new(folder.0.clone()).load("h:1");
        assert_eq!(loaded["dated"], CachedIcon { png: icon("dated"), modified_at: Some(1_700_000_000) });
        assert_eq!(loaded["undated"], CachedIcon { png: icon("undated"), modified_at: None });
        assert_eq!(loaded["changed"].modified_at, Some(2));
    }

    #[test]
    fn an_index_written_before_dates_were_kept_still_loads() {
        let folder = Folder::new();
        std::fs::create_dir_all(&folder.0).unwrap();
        std::fs::write(folder.0.join("A.png"), icon("old")).unwrap();
        std::fs::write(folder.0.join(INDEX_FILE), r#"{"h:1":{"app":{"file":"A.png","lastUsed":5}}}"#).unwrap();
        assert_eq!(AppIconCache::new(folder.0.clone()).load("h:1"), icons(&[("app", "old")]));
    }
}

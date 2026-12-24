//! The key remapping rules of this device (`key_remap::KeyRemapSet`), kept in `key_remap.json` next to the settings: one store
//! serves every connection. Android (A-44) and Windows (W-87) share it (G-83 C, 2026-12-07); before that each client had its
//! own copy. Windows reads the file again before it uses the rules (`reload`), so that a change made by hand in the file takes
//! effect at the next window activation; Android reads it once at start.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use dm_protocol::ServerPlatform;

use crate::key_remap::{KeyRemapRule, KeyRemapSet};

pub struct KeyRemapStore {
    /// `None`: kept in memory only (tests, a session without a settings store).
    path: Option<PathBuf>,
    set: Mutex<KeyRemapSet>,
    /// Raised by every change, so that a connection that applied the rules once knows when to read them again.
    revision: AtomicU64,
}

impl KeyRemapStore {
    /// `directory` is the folder of the settings; the file is `key_remap.json` in it (none yet: no rules).
    pub fn open(directory: &Path) -> Self {
        let path = directory.join("key_remap.json");
        let set = KeyRemapSet::load(&path);
        Self { path: Some(path), set: Mutex::new(set), revision: AtomicU64::new(1) }
    }

    pub fn in_memory() -> Self {
        Self { path: None, set: Mutex::default(), revision: AtomicU64::new(1) }
    }

    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Relaxed)
    }

    /// Reads the file again (a change made by hand in it). The revision rises only when the rules changed.
    pub fn reload(&self) {
        let Some(path) = &self.path else { return };
        let fresh = KeyRemapSet::load(path);
        let mut set = self.set.lock().expect("key remap");
        if *set != fresh {
            *set = fresh;
            self.revision.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// All the rules (the key mapping page lists these).
    pub fn all(&self) -> KeyRemapSet {
        self.set.lock().expect("key remap").clone()
    }

    /// The rules for the servers of a platform.
    pub fn rules(&self, platform: ServerPlatform) -> Vec<KeyRemapRule> {
        self.set.lock().expect("key remap").rules(platform).to_vec()
    }

    /// Whether the key has a rule for the servers of a platform.
    pub fn has_rule(&self, platform: ServerPlatform, from: u16) -> bool {
        self.set.lock().expect("key remap").rules(platform).iter().any(|rule| rule.from == from)
    }

    /// Applies `change` and, when it says something changed (true), writes the file. `Ok(false)`: nothing changed. An error is
    /// a failed write: the change is still kept in memory until the app is closed (or until `reload` reads the file again).
    pub fn update(&self, change: impl FnOnce(&mut KeyRemapSet) -> bool) -> std::io::Result<bool> {
        let mut set = self.set.lock().expect("key remap");
        let mut next = set.clone();
        if !change(&mut next) {
            return Ok(false);
        }
        let written = match &self.path {
            Some(path) => path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| next.save(path)),
            None => Ok(()),
        };
        *set = next;
        self.revision.fetch_add(1, Ordering::Relaxed);
        written.map(|()| true)
    }

    /// Adds a rule (or replaces the key's). False for a rule that cannot work (nothing changes); a failed write still counts
    /// as added (the rule stays in memory).
    pub fn add(&self, platform: ServerPlatform, rule: KeyRemapRule) -> bool {
        self.update(|set| set.add(platform, rule)).unwrap_or(true)
    }

    /// Removes the key's rule. False when it had none.
    pub fn remove(&self, platform: ServerPlatform, from: u16) -> bool {
        self.update(|set| set.remove(platform, from)).unwrap_or(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::key_remap::KeyChord;

    fn folder(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("deskmelt-remap-store-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    fn rule(from: u16, to: u16) -> KeyRemapRule {
        KeyRemapRule { from, to: KeyChord { key_code: to, modifiers: 0 } }
    }

    #[test]
    fn rules_are_kept_per_platform_and_survive_a_restart() {
        let directory = folder("kept");
        let store = KeyRemapStore::open(&directory);
        assert!(store.rules(ServerPlatform::Windows).is_empty());
        let before = store.revision();
        assert!(store.add(ServerPlatform::Windows, rule(104, 256)));
        assert!(store.revision() > before, "a change raises the revision");
        assert!(!store.add(ServerPlatform::MacOs, rule(55, 1)), "a modifier key cannot be remapped");
        let again = KeyRemapStore::open(&directory);
        assert_eq!(again.rules(ServerPlatform::Windows), vec![rule(104, 256)]);
        assert!(again.rules(ServerPlatform::MacOs).is_empty());
        assert!(again.has_rule(ServerPlatform::Windows, 104));
        assert!(again.remove(ServerPlatform::Windows, 104));
        assert!(!again.remove(ServerPlatform::Windows, 104), "no rule left to remove");
        assert!(KeyRemapStore::open(&directory).rules(ServerPlatform::Windows).is_empty());
    }

    #[test]
    fn a_file_that_cannot_be_read_gives_no_rules() {
        let directory = folder("broken");
        std::fs::write(directory.join("key_remap.json"), "not json").unwrap();
        assert!(KeyRemapStore::open(&directory).rules(ServerPlatform::MacOs).is_empty());
    }

    #[test]
    fn reload_picks_up_a_change_made_by_hand() {
        let directory = folder("reload");
        let store = KeyRemapStore::open(&directory);
        let unchanged = store.revision();
        store.reload();
        assert_eq!(store.revision(), unchanged, "the same rules do not raise the revision");
        let mut edited = KeyRemapSet::default();
        assert!(edited.add(ServerPlatform::MacOs, rule(4, 5)));
        edited.save(&directory.join("key_remap.json")).unwrap();
        assert!(store.rules(ServerPlatform::MacOs).is_empty(), "read only at reload");
        store.reload();
        assert_eq!(store.all().rules(ServerPlatform::MacOs), [rule(4, 5)]);
        assert!(store.revision() > unchanged);
    }

    #[test]
    fn update_writes_only_a_change_and_makes_the_folder() {
        let directory = folder("update").join("not-yet");
        let store = KeyRemapStore::open(&directory);
        assert!(!store.update(|_| false).unwrap());
        assert!(!directory.exists(), "nothing changed: nothing written");
        assert!(store.update(|set| set.add(ServerPlatform::Windows, rule(4, 5))).unwrap());
        assert_eq!(KeyRemapSet::load(&directory.join("key_remap.json")).rules(ServerPlatform::Windows), [rule(4, 5)]);
    }

    #[test]
    fn in_memory_keeps_changes_without_a_file() {
        let store = KeyRemapStore::in_memory();
        assert!(store.add(ServerPlatform::MacOs, rule(4, 5)));
        store.reload();
        assert_eq!(store.rules(ServerPlatform::MacOs), [rule(4, 5)]);
    }
}

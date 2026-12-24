//! The key remapping rules of this PC (W-87, `dm_client_core::key_remap`), kept in `key_remap.json` next to the settings. Read
//! when the program starts and once more when a window is activated (so a change made on the key mapping page of the
//! settings window, or by hand in the file, takes effect when the window in front is activated again). The page writes the
//! file through `update` (B4 of `docs/plan/windows-key-remap-ui-20261124.md`). The store itself is
//! `dm_client_core::key_remap_store`, shared with Android (G-83 C, 2026-12-07).

use std::sync::OnceLock;

use dm_client_core::key_remap::{KeyRemapRule, KeyRemapSet};
use dm_client_core::key_remap_store::KeyRemapStore;
use dm_protocol::ServerPlatform;

fn store() -> &'static KeyRemapStore {
    static STORE: OnceLock<KeyRemapStore> = OnceLock::new();
    STORE.get_or_init(|| KeyRemapStore::open(&crate::store::roaming()))
}

/// The rules for the servers of a platform, read from the file again (a change made by hand takes effect at the next window
/// activation).
pub fn rules(platform: ServerPlatform) -> Vec<KeyRemapRule> {
    store().reload();
    store().rules(platform)
}

/// All the rules, read from the file again (the key mapping page lists these).
pub fn all() -> KeyRemapSet {
    store().reload();
    store().all()
}

/// Changes the rules in the file: it is read again, `change` is applied to it and, when `change` says something changed (true),
/// it is written. False when nothing changed or the file could not be written.
pub fn update(change: impl FnOnce(&mut KeyRemapSet) -> bool) -> bool {
    store().reload();
    match store().update(change) {
        Ok(changed) => changed,
        Err(error) => {
            dm_win::log!("cannot save the key mapping: {error}");
            false
        }
    }
}

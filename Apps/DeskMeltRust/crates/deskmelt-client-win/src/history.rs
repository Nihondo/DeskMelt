//! What the client keeps between connections (the "last opened" order of windows and apps, G-46's app icons):
//! `dm_client_core::client_history`, shared with Android (G-83 G, 2026-12-07). Every file is written on its thread: neither the
//! UI thread nor the driver thread of a connection waits for a disk (a virus scanner looks at each new file). Before this the
//! icons had a thread of their own here (`icon_cache.rs`) and the histories were written on the UI thread.

use std::sync::OnceLock;

use dm_client_core::client_history::{ClientHistory, HistoryFiles};

pub fn history() -> &'static ClientHistory {
    static HISTORY: OnceLock<ClientHistory> = OnceLock::new();
    HISTORY.get_or_init(|| {
        let roaming = crate::store::roaming();
        let files = HistoryFiles {
            window_history: roaming.join("window-list-history.json"),
            app_history: roaming.join("app-list-history.json"),
            app_icons: crate::store::app_icons_path(),
        };
        ClientHistory::open(files, Box::new(|message| dm_win::log!("{message}")))
    })
}

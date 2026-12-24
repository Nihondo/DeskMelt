//! The remote app's menu bar of each window being viewed (A-14; Mac servers only): the tree the server sent
//! (`WindowCommand::SetMenus`), with a submenu replaced when the server read it again (`UpdateMenu`), and what Kotlin reads
//! of it one level at a time (a recursive record is awkward over UniFFI, and a menu is long).

use std::collections::{HashMap, HashSet};

use dm_client_core::keys::MacModifierMapping;
use dm_client_core::menu::{item_matching, mac_shortcut_text, replacing_children, shortcut_text};
use dm_protocol::{MenuPathElement, RemoteMenuItem};

/// One step of the way to a menu item: its position and its title, as the server finds it.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct MenuStep {
    pub index: i64,
    pub title: String,
}

/// An item of one level of a menu.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct MenuEntry {
    pub index: i64,
    pub title: String,
    pub is_separator: bool,
    pub is_enabled: bool,
    pub is_checked: bool,
    /// The key equivalent as the Mac writes it (`⇧⌘S`), empty when there is none.
    pub shortcut: String,
    /// It opens a submenu (which may not have been read yet: `Session::refresh_menu` asks the server).
    pub has_submenu: bool,
}

#[derive(Default)]
pub struct MenuStore {
    by_window: HashMap<u32, Vec<RemoteMenuItem>>,
    /// Counts every change, so that Kotlin knows when to read a level again.
    revision: u32,
    /// The server is a Windows PC: its key equivalents are written the way Windows writes them (`Ctrl+S`), and its menus open
    /// on demand, so a menu that was opened is collapsed again when the user is done with it (A-37).
    is_windows_server: bool,
    /// The windows whose menu was opened on a Windows server and has not been closed.
    opened: HashSet<u32>,
}

impl MenuStore {
    pub fn revision(&self) -> u32 {
        self.revision
    }

    /// Which kind of server the menus are from (known once the hello has succeeded).
    pub fn set_windows_server(&mut self, is_windows_server: bool) {
        self.is_windows_server = is_windows_server;
    }

    /// A menu of the window was opened (read again): on a Windows server it must be closed afterwards.
    pub fn note_opened(&mut self, window_id: u32) {
        if self.is_windows_server {
            self.opened.insert(window_id);
        }
    }

    /// Whether a menu of the window is still open on the server (and is now counted as closed).
    pub fn take_opened(&mut self, window_id: u32) -> bool {
        self.opened.remove(&window_id)
    }

    /// The window's menu bar came (or an empty one: the app has none).
    pub fn set(&mut self, window_id: u32, items: Vec<RemoteMenuItem>) {
        self.by_window.insert(window_id, items);
        self.revision = self.revision.wrapping_add(1);
    }

    /// A submenu was read again: its items replace the stored ones.
    pub fn update(&mut self, window_id: u32, path: &[MenuPathElement], items: Vec<RemoteMenuItem>) {
        let stored = self.by_window.get(&window_id).map(Vec::as_slice).unwrap_or(&[]);
        let replaced = replacing_children(stored, path, items);
        self.by_window.insert(window_id, replaced);
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn forget(&mut self, window_id: u32) {
        self.opened.remove(&window_id);
        if self.by_window.remove(&window_id).is_some() {
            self.revision = self.revision.wrapping_add(1);
        }
    }

    /// Whether the window has a menu bar to show.
    pub fn has_menu(&self, window_id: u32) -> bool {
        self.by_window.get(&window_id).is_some_and(|items| !items.is_empty())
    }

    /// The items at the end of `path` (empty for the menu bar itself), or none when there is no such menu.
    pub fn entries(&self, window_id: u32, path: &[MenuStep]) -> Vec<MenuEntry> {
        let mut level: &[RemoteMenuItem] = self.by_window.get(&window_id).map(Vec::as_slice).unwrap_or(&[]);
        for step in path {
            let element = MenuPathElement { index: step.index, title: step.title.clone() };
            match item_matching(&element, level).and_then(|item| item.children.as_deref()) {
                Some(children) => level = children,
                None => return Vec::new(),
            }
        }
        level
            .iter()
            .map(|item| MenuEntry {
                index: item.index,
                title: item.title.clone(),
                is_separator: item.is_separator,
                is_enabled: item.is_enabled,
                is_checked: item.is_checked,
                shortcut: if self.is_windows_server { shortcut_text(item, MacModifierMapping::CtrlIsCommand) } else { mac_shortcut_text(item) }
                    .unwrap_or_default(),
                has_submenu: item.children.is_some(),
            })
            .collect()
    }
}

/// The path the server takes (`MenuPathElement`s) for the steps Kotlin holds.
pub fn path_of(steps: Vec<MenuStep>) -> Vec<MenuPathElement> {
    steps.into_iter().map(|step| MenuPathElement { index: step.index, title: step.title }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(index: i64, title: &str, children: Option<Vec<RemoteMenuItem>>) -> RemoteMenuItem {
        RemoteMenuItem {
            index,
            title: title.into(),
            is_enabled: true,
            is_separator: false,
            is_checked: false,
            key_equivalent: String::new(),
            key_modifiers: 0,
            children,
        }
    }

    fn step(index: i64, title: &str) -> MenuStep {
        MenuStep { index, title: title.into() }
    }

    #[test]
    fn a_level_is_read_by_the_way_to_it_and_a_submenu_that_was_not_read_is_empty() {
        let mut store = MenuStore::default();
        assert!(!store.has_menu(1));
        let mut save = item(0, "Save", None);
        save.key_equivalent = "s".into();
        save.key_modifiers = 0;
        let mut save_as = item(1, "Save As…", None);
        save_as.key_equivalent = "s".into();
        save_as.key_modifiers = 1;
        let file = item(1, "File", Some(vec![save, save_as, item(2, "Export", Some(vec![]))]));
        store.set(7, vec![item(0, "App", Some(vec![])), file]);
        assert!(store.has_menu(7));
        let bar = store.entries(7, &[]);
        assert_eq!(bar.iter().map(|entry| entry.title.as_str()).collect::<Vec<_>>(), ["App", "File"]);
        assert!(bar.iter().all(|entry| entry.has_submenu));
        let file_items = store.entries(7, &[step(1, "File")]);
        assert_eq!(file_items.len(), 3);
        assert_eq!(file_items[0].shortcut, "⌘S");
        assert_eq!(file_items[1].shortcut, "⇧⌘S");
        assert!(!file_items[0].has_submenu && file_items[2].has_submenu);
        // Not read yet, and no such menu.
        assert!(store.entries(7, &[step(1, "File"), step(2, "Export")]).is_empty());
        assert!(store.entries(7, &[step(9, "Nope")]).is_empty());
        assert!(store.entries(8, &[]).is_empty());
    }

    #[test]
    fn a_windows_servers_shortcuts_are_written_the_way_windows_writes_them_and_an_opened_menu_is_closed_once() {
        let mut store = MenuStore::default();
        let mut save = item(0, "Save", None);
        save.key_equivalent = "s".into();
        let mut save_as = item(1, "Save As…", None);
        save_as.key_equivalent = "s".into();
        save_as.key_modifiers = 1;
        store.set(7, vec![item(1, "File", Some(vec![save, save_as]))]);
        // A Mac server: the Mac's own symbols, and nothing to close.
        store.note_opened(7);
        assert!(!store.take_opened(7));
        assert_eq!(store.entries(7, &[step(1, "File")])[0].shortcut, "⌘S");
        store.set_windows_server(true);
        let entries = store.entries(7, &[step(1, "File")]);
        assert_eq!((entries[0].shortcut.as_str(), entries[1].shortcut.as_str()), ("Ctrl+S", "Ctrl+Shift+S"));
        store.note_opened(7);
        assert!(store.take_opened(7));
        assert!(!store.take_opened(7));
    }

    #[test]
    fn a_submenu_that_the_server_read_again_replaces_the_stored_one_and_changes_the_revision() {
        let mut store = MenuStore::default();
        store.set(1, vec![item(0, "File", Some(vec![item(0, "Export", Some(vec![]))]))]);
        let before = store.revision();
        store.update(
            1,
            &[MenuPathElement { index: 0, title: "File".into() }, MenuPathElement { index: 0, title: "Export".into() }],
            vec![item(0, "PDF", None)],
        );
        assert_ne!(store.revision(), before);
        let exported = store.entries(1, &[step(0, "File"), step(0, "Export")]);
        assert_eq!(exported.iter().map(|entry| entry.title.as_str()).collect::<Vec<_>>(), ["PDF"]);
        store.forget(1);
        assert!(!store.has_menu(1));
    }
}

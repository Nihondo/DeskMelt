//! A Mac server's menu bar as the window's own menu (`RemoteMenuBuilder` on the Mac, `RemoteMenuBar` on iPad): the
//! server reads the focused app's menus with Accessibility (three levels at once) and sends them with `menuBar`; a menu
//! that is opened is read again (`refreshMenu` → `menuUpdated`) and a chosen item is pressed by its path.
//!
//! A menu that is open is not emptied and filled again (it went blank and filled before the user's eyes, W-103): with the
//! same items (`menu_shape::same_shape`, the Mac client's `applyStatesInPlace`) only the items whose state changed are
//! rewritten, and a changed menu is filled once it is closed. A menu that shows only "Loading…" is filled at once.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use dm_client_core::keys::MacModifierMapping;
use dm_client_core::menu::{path_of, replacing_children, shortcut_text};
use dm_client_core::menu_shape::{children_at, same_shape, states_differ, with_states_of};
use dm_protocol::{MenuPathElement, RemoteMenuItem};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DeleteMenu, DrawMenuBar, FindWindowExW, GetMenuItemInfoW, GetWindowThreadProcessId,
    InsertMenuW, SendMessageW, SetMenuItemInfoW, HMENU, MENUITEMINFOW, MENU_ITEM_STATE, MFS_CHECKED, MFS_GRAYED,
    MF_BYPOSITION, MF_CHECKED, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING, MIIM_STATE, MIIM_STRING,
};
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

type Path = Vec<MenuPathElement>;

#[derive(Default)]
pub struct RemoteMenu {
    items: Vec<RemoteMenuItem>,
    bar: Option<HMENU>,
    top_level_count: u32,
    /// Command id → the item it presses.
    commands: HashMap<u32, Path>,
    /// Ids of items a submenu lost when it was filled again as it was closing: the chosen item's `WM_COMMAND` comes after
    /// the menu's `WM_UNINITMENUPOPUP`, so the id still presses its item. Dropped when a menu is opened again.
    retired: HashMap<u32, Path>,
    /// Submenu handle → the path of the item that opens it.
    popups: HashMap<isize, Path>,
    next_id: u32,
    /// The text of an unread submenu while it is read.
    loading: String,
    /// Submenus that show only `loading`.
    placeholders: HashSet<isize>,
    /// Submenus open on the screen, with the time the server was asked to read them again.
    open: HashMap<isize, Instant>,
    /// What an open submenu of another shape takes once it is closed.
    pending: HashMap<isize, (Path, Vec<RemoteMenuItem>)>,
}

/// What `RemoteMenu::update` did with a submenu read again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuUpdate {
    /// Not one of the menus (any more).
    Unknown,
    /// Emptied and filled: it was closed or showed only "Loading…".
    Filled,
    /// Open with the same items: `changed` items had another state.
    InPlace { changed: usize },
    /// Open with other items: filled once it is closed.
    Deferred,
}

/// MN_GETHMENU: the menu shown by a popup menu window (class `#32768`).
const MN_GETHMENU: u32 = 0x01E1;

/// `&` is a mnemonic in a Windows menu.
fn label(text: &str, shortcut: Option<String>) -> HSTRING {
    let mut label = text.replace('&', "&&");
    if let Some(shortcut) = shortcut {
        label.push('\t');
        label.push_str(&shortcut);
    }
    HSTRING::from(label)
}

impl RemoteMenu {
    pub fn new(loading: &str) -> Self {
        Self { next_id: 0x2000, loading: loading.to_string(), ..Self::default() }
    }

    pub fn has_menus(&self) -> bool {
        self.bar.is_some()
    }

    pub fn command_path(&self, id: u32) -> Option<Path> {
        self.commands.get(&id).or_else(|| self.retired.get(&id)).cloned()
    }

    /// The path of the item whose submenu is `menu`, if it is one of the remote menus.
    pub fn popup_path(&self, menu: HMENU) -> Option<Path> {
        self.popups.get(&(menu.0 as isize)).cloned()
    }

    fn fill(&mut self, menu: HMENU, parent: &[MenuPathElement], items: &[RemoteMenuItem], mapping: MacModifierMapping) {
        for item in items {
            if item.is_separator {
                unsafe {
                    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                }
                continue;
            }
            let path = path_of(item, parent);
            let text = label(&item.title, shortcut_text(item, mapping));
            let enabled = if item.is_enabled { Default::default() } else { MF_GRAYED };
            match &item.children {
                Some(children) => {
                    let Ok(popup) = (unsafe { CreatePopupMenu() }) else { continue };
                    self.popups.insert(popup.0 as isize, path.clone());
                    if children.is_empty() {
                        // Not read yet: opening it asks the server, and the answer replaces this.
                        self.append_loading(popup);
                    } else {
                        self.fill(popup, &path, children, mapping);
                    }
                    unsafe {
                        let _ = AppendMenuW(menu, MF_POPUP | enabled, popup.0 as usize, PCWSTR(text.as_ptr()));
                    }
                }
                None => {
                    let Some(id) = (self.next_id..0x8000).chain(0x2000..self.next_id)
                        .find(|id| !self.commands.contains_key(id) && !self.retired.contains_key(id)) else { continue };
                    self.next_id = id + 1;
                    self.commands.insert(id, path);
                    let checked = if item.is_checked { MF_CHECKED } else { Default::default() };
                    unsafe {
                        let _ = AppendMenuW(menu, MF_STRING | enabled | checked, id as usize, PCWSTR(text.as_ptr()));
                    }
                }
            }
        }
    }

    /// Replaces the window's menu with the server's menu bar.
    pub fn install(&mut self, window: HWND, bar: HMENU, items: Vec<RemoteMenuItem>, mapping: MacModifierMapping) {
        self.remove(window);
        self.bar = Some(bar);
        // The top level: every item is a menu (the first is the app's).
        for item in items.iter().filter(|item| !item.is_separator) {
            let path = path_of(item, &[]);
            let Ok(popup) = (unsafe { CreatePopupMenu() }) else { continue };
            self.popups.insert(popup.0 as isize, path.clone());
            match item.children.as_deref() {
                Some(children) if !children.is_empty() => self.fill(popup, &path, children, mapping),
                _ => self.append_loading(popup),
            }
            let title = label(&item.title, None);
            unsafe {
                let _ = InsertMenuW(bar, self.top_level_count, MF_BYPOSITION | MF_POPUP, popup.0 as usize, PCWSTR(title.as_ptr()));
                self.top_level_count += 1;
            }
        }
        self.items = items;
        self.bar = Some(bar);
        unsafe {
            let _ = DrawMenuBar(window);
        }
    }

    /// "Loading…" as the only item of `menu`.
    fn append_loading(&mut self, menu: HMENU) {
        self.placeholders.insert(menu.0 as isize);
        unsafe {
            let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, PCWSTR(HSTRING::from(self.loading.as_str()).as_ptr()));
        }
    }

    /// `menu` (one of the remote menus) is on the screen and the server has been asked to read it again.
    pub fn opened(&mut self, menu: HMENU) {
        self.retired.clear();
        self.open.insert(menu.0 as isize, Instant::now());
    }

    /// `menu` left the screen: a reading of another shape that waited for this fills it now.
    pub fn closed(&mut self, menu: HMENU, mapping: MacModifierMapping) {
        let handle = menu.0 as isize;
        self.open.remove(&handle);
        if let Some((path, children)) = self.pending.remove(&handle) {
            self.replace(handle, &path, children, mapping);
        }
    }

    /// A submenu was read again; also how long ago it was opened, when it is open.
    pub fn update(&mut self, path: &[MenuPathElement], children: Vec<RemoteMenuItem>, mapping: MacModifierMapping) -> (MenuUpdate, Option<Duration>) {
        let Some((&handle, _)) = self.popups.iter().find(|(_, known)| known.as_slice() == path) else { return (MenuUpdate::Unknown, None) };
        let Some(asked) = self.open.get(&handle).copied() else {
            self.replace(handle, path, children, mapping);
            return (MenuUpdate::Filled, None);
        };
        let waited = Some(asked.elapsed());
        if self.placeholders.contains(&handle) {
            self.replace(handle, path, children, mapping);
            return (MenuUpdate::Filled, waited);
        }
        let shown = children_at(&self.items, path).map(<[_]>::to_vec).unwrap_or_default();
        if !same_shape(&shown, &children) {
            self.pending.insert(handle, (path.to_vec(), children));
            return (MenuUpdate::Deferred, waited);
        }
        // A newer reading of the same shape replaces one that waited.
        self.pending.remove(&handle);
        let changed = self.apply_states(HMENU(handle as *mut _), &shown, &children, mapping);
        self.items = replacing_children(&self.items, path, with_states_of(&shown, &children));
        (MenuUpdate::InPlace { changed }, waited)
    }

    /// Rewrites the items of an open menu whose state changed (greyed, checked, the key equivalent), keeping the others'
    /// state bits (the highlighted item stays highlighted). The number of items rewritten.
    fn apply_states(&self, menu: HMENU, shown: &[RemoteMenuItem], items: &[RemoteMenuItem], mapping: MacModifierMapping) -> usize {
        let mut changed = 0;
        for (position, (before, item)) in shown.iter().zip(items).enumerate() {
            if item.is_separator || !states_differ(std::slice::from_ref(before), std::slice::from_ref(item)) {
                continue;
            }
            let mut info = MENUITEMINFOW { cbSize: size_of::<MENUITEMINFOW>() as u32, fMask: MIIM_STATE, ..Default::default() };
            if unsafe { GetMenuItemInfoW(menu, position as u32, true, &mut info) }.is_err() {
                continue;
            }
            let mut state = info.fState.0 & !(MFS_GRAYED.0 | MFS_CHECKED.0);
            if !item.is_enabled {
                state |= MFS_GRAYED.0;
            }
            if item.is_checked && item.children.is_none() {
                state |= MFS_CHECKED.0;
            }
            let text = label(&item.title, shortcut_text(item, mapping));
            let info = MENUITEMINFOW {
                cbSize: size_of::<MENUITEMINFOW>() as u32,
                fMask: MIIM_STATE | MIIM_STRING,
                fState: MENU_ITEM_STATE(state),
                dwTypeData: PWSTR(text.as_ptr() as *mut _),
                ..Default::default()
            };
            if unsafe { SetMenuItemInfoW(menu, position as u32, true, &info) }.is_ok() {
                changed += 1;
            }
        }
        if changed > 0 {
            repaint_open_popup(menu);
        }
        changed
    }

    /// Empties the submenu `handle` and fills it with `children` (what was below it is gone with its items).
    fn replace(&mut self, handle: isize, path: &[MenuPathElement], children: Vec<RemoteMenuItem>, mapping: MacModifierMapping) {
        let menu = HMENU(handle as *mut _);
        self.items = replacing_children(&self.items, path, children.clone());
        let stale: Vec<isize> = self.popups.iter().filter(|(_, known)| known.len() > path.len() && known.starts_with(path)).map(|(h, _)| *h).collect();
        for handle in stale {
            self.popups.remove(&handle);
            self.placeholders.remove(&handle);
            self.open.remove(&handle);
            self.pending.remove(&handle);
        }
        let lost: Vec<u32> = self.commands.iter().filter(|(_, known)| known.len() > path.len() && known.starts_with(path)).map(|(&id, _)| id).collect();
        for id in lost {
            if let Some(known) = self.commands.remove(&id) {
                self.retired.insert(id, known);
            }
        }
        self.placeholders.remove(&handle);
        unsafe {
            while DeleteMenu(menu, 0, MF_BYPOSITION).is_ok() {}
        }
        if children.is_empty() {
            self.append_loading(menu);
        } else {
            self.fill(menu, path, &children, mapping);
        }
    }

    /// Takes the menu off the window.
    pub fn remove(&mut self, window: HWND) {
        if let Some(bar) = self.bar.take() {
            for _ in 0..self.top_level_count { let _ = unsafe { DeleteMenu(bar, 0, MF_BYPOSITION) }; }
            let _ = unsafe { DrawMenuBar(window) };
        }
        self.top_level_count = 0;
        self.next_id = 0x2000;
        self.items.clear();
        self.commands.clear();
        self.retired.clear();
        self.popups.clear();
        self.placeholders.clear();
        self.open.clear();
        self.pending.clear();
    }
}

/// Redraws the popup window that shows `menu`, if it is on the screen (this thread's popup menu windows, class `#32768`):
/// a changed item is otherwise drawn only when the pointer passes over it.
fn repaint_open_popup(menu: HMENU) {
    let thread = unsafe { GetCurrentThreadId() };
    let mut after = None;
    while let Ok(window) = unsafe { FindWindowExW(None, after, w!("#32768"), PCWSTR::null()) } {
        if window.is_invalid() {
            break;
        }
        after = Some(window);
        if unsafe { GetWindowThreadProcessId(window, None) } != thread {
            continue;
        }
        let shown = unsafe { SendMessageW(window, MN_GETHMENU, Some(WPARAM(0)), Some(LPARAM(0))) };
        if shown.0 == menu.0 as isize {
            unsafe {
                let _ = InvalidateRect(Some(window), None, false);
            }
        }
    }
}

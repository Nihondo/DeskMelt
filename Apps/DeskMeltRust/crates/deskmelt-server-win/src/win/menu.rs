//! Remote menus: native HMENU first, then menu bars exposed through UI Automation.
//! All calls belong to the input thread (MTA, no windows), after activating the stream's window.
//! Never search the desktop or invoke a command by its shortcut: both can target another app.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

use dm_core::keymap::CommandKeyMapping;
use dm_protocol::{MenuPathElement, RemoteMenuItem};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Interface, PWSTR};

use crate::menu::{NO_COMMAND, ParsedLabel, matching, parse_hmenu_label, parse_uia_label, separators_after};

const MAX_ITEMS: usize = 150;
const MAX_PATH: usize = 12;
const BUDGET: Duration = Duration::from_millis(750);
/// A menu opened for the client closes by itself if the client never reports closing it.
const HOLD_LIMIT: Duration = Duration::from_secs(20);

/// What a read of one menu branch found.
pub enum Read {
    Items(Vec<RemoteMenuItem>),
    /// The provider lists the items only while the menu is open (WinUI): `MenuReader::open` is needed.
    Hidden,
}

/// One expanded menu level held open while the client's menu is open.
struct HeldStep {
    step: MenuPathElement,
    element: IUIAutomationElement,
    popup: Option<IUIAutomationElement>,
    expanded: Option<IUIAutomationExpandCollapsePattern>,
}

/// The menu branch opened for the client; it follows the client's open menu until it closes.
struct Held {
    hwnd: HWND,
    until: Instant,
    steps: Vec<HeldStep>,
}

impl Held {
    fn truncate(&mut self, keep: usize) {
        while self.steps.len() > keep {
            if let Some(step) = self.steps.pop()
                && let Some(pattern) = step.expanded
                && unsafe { pattern.CurrentExpandCollapseState() }.ok() != Some(ExpandCollapseState_Collapsed)
            {
                let _ = unsafe { pattern.Collapse() };
            }
        }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.truncate(0);
    }
}

/// COM objects stay on their creating MTA thread. Unavailable UIA still permits native menus.
pub struct MenuReader {
    automation: Option<IUIAutomation>,
    command: CommandKeyMapping,
    held: RefCell<Option<Held>>,
}

impl Default for MenuReader {
    fn default() -> Self {
        Self::new(CommandKeyMapping::default())
    }
}

impl MenuReader {
    pub fn new(command: CommandKeyMapping) -> Self {
        let automation = unsafe {
            CoCreateInstance::<_, IUIAutomation2>(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)
                .and_then(|automation| {
                    automation.SetConnectionTimeout(100)?;
                    automation.SetTransactionTimeout(100)?;
                    automation.cast::<IUIAutomation>()
                })
                .ok()
        };
        Self { automation, command, held: RefCell::new(None) }
    }

    pub fn menu_bar(&self, hwnd: HWND) -> Vec<RemoteMenuItem> {
        self.release();
        let deadline = Instant::now() + BUDGET;
        let menu = unsafe { GetMenu(hwnd) };
        if !menu.is_invalid() {
            native_items(menu, 2, self.command, deadline)
        } else {
            // Passive 2-level read: WPF exposes closed items immediately, while WinUI leaves collapsed headings empty
            // without opening any flyout.
            self.uia_menu_bar(hwnd, 2)
        }
    }

    /// Inspect the accessibility backend directly (two levels deep), for the standalone menu diagnostics.
    pub fn automation_menu_bar(&self, hwnd: HWND) -> Vec<RemoteMenuItem> {
        self.uia_menu_bar(hwnd, 2)
    }

    fn uia_menu_bar(&self, hwnd: HWND, depth: usize) -> Vec<RemoteMenuItem> {
        let deadline = Instant::now() + BUDGET;
        self.uia_bar(hwnd, deadline)
            .map(|(automation, root, bar)| {
                uia_items(&mut UiaMenuTree::new(&automation, root, self.command), &bar, depth, deadline)
            })
            .unwrap_or_default()
    }

    /// Collapse what `open` expanded. Safe to call at any time.
    pub fn release(&self) {
        self.held.borrow_mut().take();
    }

    /// When the opened menu must be closed even though the client said nothing.
    pub fn held_until(&self) -> Option<Instant> {
        self.held.borrow().as_ref().map(|held| held.until)
    }

    /// Keep the open prefix of `target_prefix` on `hwnd`, collapsing anything deeper or from another branch/window.
    #[allow(clippy::type_complexity)]
    fn prepare_held(
        &self,
        hwnd: HWND,
        target_prefix: &[MenuPathElement],
    ) -> (usize, Option<IUIAutomationElement>, Vec<(IUIAutomationElement, IUIAutomationElement)>) {
        let mut slot = self.held.borrow_mut();
        let Some(held) = slot.as_mut() else { return (0, None, Vec::new()) };
        if held.hwnd != hwnd {
            *slot = None;
            return (0, None, Vec::new());
        }
        let keep = held
            .steps
            .iter()
            .zip(target_prefix)
            .take_while(|(existing, wanted)| {
                existing.step == **wanted
                    && unsafe { existing.element.CurrentIsEnabled() }.is_ok_and(|enabled| enabled.as_bool())
                    && existing.expanded.as_ref().is_none_or(|pattern| {
                        unsafe { pattern.CurrentExpandCollapseState() }.ok() != Some(ExpandCollapseState_Collapsed)
                    })
            })
            .count();
        held.truncate(keep);
        if keep == 0 {
            *slot = None;
            return (0, None, Vec::new());
        }
        held.until = Instant::now() + HOLD_LIMIT;
        let start = held.steps.last().map(|step| step.element.clone());
        let popups = held
            .steps
            .iter()
            .filter_map(|step| Some((step.element.clone(), step.popup.clone()?)))
            .collect();
        (keep, start, popups)
    }

    /// Always answer refreshes, even when the menu vanished, so deferred client menus can finish loading.
    /// Reads without expanding anything further; `Read::Hidden` tells the caller that `open` is needed.
    pub fn read(&self, hwnd: HWND, path: &[MenuPathElement]) -> Read {
        if path.is_empty() || path.len() > MAX_PATH {
            self.release();
            return Read::Items(Vec::new());
        }
        let deadline = Instant::now() + BUDGET;
        let menu = unsafe { GetMenu(hwnd) };
        if !menu.is_invalid() {
            self.release();
            let Some(selected) = native_path(hwnd, menu, path, self.command, deadline) else {
                return Read::Items(Vec::new());
            };
            let item = selected.item;
            if item.hSubMenu.is_invalid() {
                return Read::Items(Vec::new());
            }
            // native_path already initialized the selected popup.
            return Read::Items(native_items(item.hSubMenu, 1, self.command, deadline));
        }
        let (keep, start, popups) = self.prepare_held(hwnd, path);
        let Some((automation, root, bar)) = self.uia_bar(hwnd, deadline) else {
            self.release();
            return Read::Items(Vec::new());
        };
        let mut tree = UiaMenuTree::with_popups(&automation, root, self.command, popups);
        let mut current = start.unwrap_or(bar);
        for step in &path[keep..] {
            let snapshot = uia_snapshot(&mut tree, &current, 0, deadline);
            if snapshot.is_empty() && expandable(&current).is_some() {
                return Read::Hidden;
            }
            let items: Vec<_> = snapshot.iter().map(|(item, _)| item.clone()).collect();
            let Some(matched) = matching(&items, step) else { return Read::Items(Vec::new()) };
            if items[matched].is_separator {
                return Read::Items(Vec::new());
            }
            let next = snapshot[matched].1.clone();
            if !unsafe { next.CurrentIsEnabled() }.is_ok_and(|enabled| enabled.as_bool()) {
                return Read::Items(Vec::new());
            }
            current = next;
        }
        let items = uia_items(&mut tree, &current, 1, deadline);
        if items.is_empty() && keep < path.len() && expandable(&current).is_some() {
            Read::Hidden
        } else {
            Read::Items(items)
        }
    }

    /// Reading for a menu the user has open on the client: reuse any matching open prefix, expand the rest of `path`,
    /// read it, and keep it open until `release`, a branch change, a command, or `HOLD_LIMIT`.
    pub fn open(&self, hwnd: HWND, path: &[MenuPathElement]) -> Vec<RemoteMenuItem> {
        if path.is_empty() || path.len() > MAX_PATH || !unsafe { GetMenu(hwnd) }.is_invalid() {
            self.release();
            return Vec::new();
        }
        let deadline = Instant::now() + BUDGET;
        let (keep, start, popups) = self.prepare_held(hwnd, path);
        let Some((automation, root, bar)) = self.uia_bar(hwnd, deadline) else {
            self.release();
            return Vec::new();
        };
        let mut tree = UiaMenuTree::with_popups(&automation, root, self.command, popups);
        let mut current = start.unwrap_or(bar);
        let mut added = Held { hwnd, until: Instant::now() + HOLD_LIMIT, steps: Vec::new() };
        for step in &path[keep..] {
            let snapshot = uia_snapshot(&mut tree, &current, 0, deadline);
            let items: Vec<_> = snapshot.iter().map(|(item, _)| item.clone()).collect();
            let Some(matched) = matching(&items, step) else { return Vec::new() };
            if items[matched].is_separator {
                return Vec::new();
            }
            let next = snapshot[matched].1.clone();
            if !unsafe { next.CurrentIsEnabled() }.is_ok_and(|enabled| enabled.as_bool()) {
                return Vec::new();
            }
            let expanded = expand_once(&next);
            wait_for_items(&mut tree, &next, deadline);
            let popup = tree.popup_for(&next);
            added.steps.push(HeldStep { step: step.clone(), element: next.clone(), popup, expanded });
            current = next;
        }
        let items = uia_items(&mut tree, &current, 1, deadline);
        if let Some(last) = added.steps.last_mut()
            && last.popup.is_none()
        {
            last.popup = tree.popup_for(&current);
        }
        let new_steps = std::mem::take(&mut added.steps);
        let mut slot = self.held.borrow_mut();
        if let Some(held) = slot.as_mut() {
            held.until = Instant::now() + HOLD_LIMIT;
            held.steps.extend(new_steps);
        } else {
            *slot = Some(Held { hwnd, until: Instant::now() + HOLD_LIMIT, steps: new_steps });
        }
        items
    }

    /// Read-only convenience for diagnostics: items, or none when the menu is only listed while open.
    pub fn items(&self, hwnd: HWND, path: &[MenuPathElement]) -> Vec<RemoteMenuItem> {
        match self.read(hwnd, path) {
            Read::Items(items) => items,
            Read::Hidden => Vec::new(),
        }
    }

    pub fn press(&self, hwnd: HWND, path: &[MenuPathElement]) -> bool {
        if path.is_empty() || path.len() > MAX_PATH || !unsafe { IsWindowEnabled(hwnd) }.as_bool() {
            self.release();
            return false;
        }
        let deadline = Instant::now() + BUDGET;
        let menu = unsafe { GetMenu(hwnd) };
        if !menu.is_invalid() {
            self.release();
            let Some(selected) = native_path(hwnd, menu, path, self.command, deadline) else { return false };
            let (parent, position, item) = (selected.parent, selected.position, selected.item);
            if !item.hSubMenu.is_invalid()
                || item.fType.contains(MFT_SEPARATOR)
                || item.fState.0 & (MFS_DISABLED.0 | MFS_GRAYED.0) != 0
                || !super::input::is_in_front(hwnd)
            {
                return false;
            }
            let mut info = MENUINFO { cbSize: size_of::<MENUINFO>() as u32, fMask: MIM_STYLE, ..Default::default() };
            let by_position =
                unsafe { GetMenuInfo(parent, &mut info) }.is_ok() && info.dwStyle.contains(MNS_NOTIFYBYPOS);
            // Post rather than send: a command may enter a modal loop (Open/Save/About).
            unsafe {
                if by_position {
                    PostMessageW(Some(hwnd), WM_MENUCOMMAND, WPARAM(position as usize), LPARAM(parent.0 as isize))
                } else {
                    PostMessageW(Some(hwnd), WM_COMMAND, WPARAM(item.wID as usize), LPARAM(0))
                }
            }
            .is_ok()
        } else {
            let parents = &path[..path.len() - 1];
            let (keep, start, popups) = self.prepare_held(hwnd, parents);
            // Move the held parents onto this stack frame: they stay open while locating/invoking the item, and
            // collapse automatically when `press` returns.
            let _held = self.held.borrow_mut().take();
            let Some((automation, root, bar)) = self.uia_bar(hwnd, deadline) else { return false };
            let mut tree = UiaMenuTree::with_popups(&automation, root, self.command, popups);
            let mut opened = OpenedMenus::default();
            let Some(item) = uia_path(&mut tree, start.unwrap_or(bar), &path[keep..], &mut opened, deadline) else {
                return false;
            };
            unsafe {
                if !item.CurrentIsEnabled().is_ok_and(|enabled| enabled.as_bool())
                    || expandable(&item).is_some()
                    || !super::input::is_in_front(hwnd)
                {
                    return false;
                }
                if let Ok(invoke) = item.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) {
                    invoke.Invoke().is_ok()
                } else if let Ok(toggle) = item.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId) {
                    toggle.Toggle().is_ok()
                } else {
                    false
                }
            }
        }
    }

    fn uia_bar(
        &self,
        hwnd: HWND,
        deadline: Instant,
    ) -> Option<(IUIAutomation, IUIAutomationElement, IUIAutomationElement)> {
        let automation = self.automation.as_ref()?;
        let root = unsafe { automation.ElementFromHandle(hwnd) }.ok()?;
        let walker = unsafe { automation.ControlViewWalker() }.ok()?;
        let mut pending = VecDeque::from([(root.clone(), 0)]);
        let mut remaining = 300;
        while let Some((element, depth)) = pending.pop_front() {
            if remaining == 0 || Instant::now() >= deadline {
                break;
            }
            remaining -= 1;
            let Ok(kind) = (unsafe { element.CurrentControlType() }) else { continue };
            // WPF exposes its horizontal menu as Menu, while WinUI and other providers use MenuBar.
            if (kind == UIA_MenuBarControlTypeId || kind == UIA_MenuControlTypeId)
                && !unsafe { element.CurrentIsOffscreen() }.is_ok_and(|hidden| hidden.as_bool())
                && !uia_children(automation, &element, deadline).is_empty()
            {
                return Some((automation.clone(), root, element));
            }
            // The title bar's system menu is not the application's menu bar. Do not enter child dialogs.
            if depth >= 8
                || kind == UIA_TitleBarControlTypeId
                || kind == UIA_MenuItemControlTypeId
                || (depth > 0 && kind == UIA_WindowControlTypeId)
            {
                continue;
            }
            let mut child = unsafe { walker.GetFirstChildElement(&element) }.ok();
            let mut siblings = 0;
            while let Some(current) = child {
                if siblings >= MAX_ITEMS || Instant::now() >= deadline {
                    break;
                }
                siblings += 1;
                child = unsafe { walker.GetNextSiblingElement(&current) }.ok();
                pending.push_back((current, depth + 1));
            }
        }
        None
    }
}

fn notify(hwnd: HWND, message: u32, value: usize, position: usize) -> bool {
    unsafe {
        SendMessageTimeoutW(
            hwnd,
            message,
            WPARAM(value),
            LPARAM(position as isize),
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            100,
            None,
        )
        .0 != 0
    }
}

fn native_item(menu: HMENU, position: u32, command: CommandKeyMapping) -> Option<(MENUITEMINFOW, ParsedLabel)> {
    let mut text = [0u16; 2048];
    let mut item = MENUITEMINFOW {
        cbSize: size_of::<MENUITEMINFOW>() as u32,
        fMask: MIIM_STRING | MIIM_FTYPE | MIIM_STATE | MIIM_SUBMENU | MIIM_ID,
        dwTypeData: PWSTR(text.as_mut_ptr()),
        cch: text.len() as u32,
        ..Default::default()
    };
    unsafe { GetMenuItemInfoW(menu, position, true, &mut item) }.ok()?;
    let parsed = parse_hmenu_label(&String::from_utf16_lossy(&text[..(item.cch as usize).min(text.len())]), command);
    // Never retain a pointer to this stack buffer.
    item.dwTypeData = PWSTR::null();
    Some((item, parsed))
}

fn native_items(menu: HMENU, depth: usize, command: CommandKeyMapping, deadline: Instant) -> Vec<RemoteMenuItem> {
    let count = unsafe { GetMenuItemCount(Some(menu)) }.max(0) as usize;
    (0..count.min(MAX_ITEMS))
        .take_while(|_| Instant::now() < deadline)
        .filter_map(|position| {
            let (item, parsed) = native_item(menu, position as u32, command)?;
            let children = (!item.hSubMenu.is_invalid()).then(|| {
                if depth == 0 { Vec::new() } else { native_items(item.hSubMenu, depth - 1, command, deadline) }
            });
            Some(RemoteMenuItem {
                index: position as i64,
                title: parsed.title,
                is_enabled: item.fState.0 & (MFS_DISABLED.0 | MFS_GRAYED.0) == 0,
                is_separator: item.fType.contains(MFT_SEPARATOR),
                is_checked: item.fState.contains(MFS_CHECKED),
                key_equivalent: parsed.key_equivalent,
                key_modifiers: parsed.key_modifiers,
                children,
            })
        })
        .collect()
}

struct NativeSelection {
    hwnd: HWND,
    parent: HMENU,
    position: u32,
    item: MENUITEMINFOW,
    opened: Vec<HMENU>,
}

impl Drop for NativeSelection {
    fn drop(&mut self) {
        for menu in self.opened.iter().rev() {
            notify(self.hwnd, WM_UNINITMENUPOPUP, menu.0 as usize, 0);
        }
    }
}

fn native_path(
    hwnd: HWND,
    mut menu: HMENU,
    path: &[MenuPathElement],
    command: CommandKeyMapping,
    deadline: Instant,
) -> Option<NativeSelection> {
    let mut selected =
        NativeSelection { hwnd, parent: menu, position: 0, item: MENUITEMINFOW::default(), opened: Vec::new() };
    if !notify(hwnd, WM_INITMENU, menu.0 as usize, 0) {
        return None;
    }
    for (depth, step) in path.iter().enumerate() {
        if Instant::now() >= deadline {
            return None;
        }
        let items = native_items(menu, 0, command, deadline);
        let matched = matching(&items, step)?;
        let position = items[matched].index as u32;
        let (item, parsed) = native_item(menu, position, command)?;
        if parsed.title != items[matched].title {
            return None;
        }
        if item.fState.0 & (MFS_DISABLED.0 | MFS_GRAYED.0) != 0 {
            return None;
        }
        if !item.hSubMenu.is_invalid() && !notify(hwnd, WM_INITMENUPOPUP, item.hSubMenu.0 as usize, position as usize) {
            return None;
        }
        if !item.hSubMenu.is_invalid() {
            selected.opened.push(item.hSubMenu);
        }
        if depth + 1 == path.len() {
            selected.parent = menu;
            selected.position = position;
            selected.item = item;
            return Some(selected);
        }
        if item.hSubMenu.is_invalid() {
            return None;
        }
        menu = item.hSubMenu;
    }
    None
}

fn expandable(element: &IUIAutomationElement) -> Option<IUIAutomationExpandCollapsePattern> {
    let pattern =
        unsafe { element.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId) }
            .ok()?;
    (unsafe { pattern.CurrentExpandCollapseState() }.ok()? != ExpandCollapseState_LeafNode).then_some(pattern)
}

fn expand_once(element: &IUIAutomationElement) -> Option<IUIAutomationExpandCollapsePattern> {
    let pattern = expandable(element)?;
    (unsafe { pattern.CurrentExpandCollapseState() }.ok() != Some(ExpandCollapseState_Expanded)
        && unsafe { pattern.Expand() }.is_ok())
    .then_some(pattern)
}

/// Collapse only menus we expanded, including early-return/error paths; never synthesize Escape.
#[derive(Default)]
struct OpenedMenus(Vec<IUIAutomationExpandCollapsePattern>);

impl OpenedMenus {
    fn expand(&mut self, element: &IUIAutomationElement) {
        if let Some(pattern) = expand_once(element) {
            self.0.push(pattern);
        }
    }
}

impl Drop for OpenedMenus {
    fn drop(&mut self) {
        for pattern in self.0.iter().rev() {
            if unsafe { pattern.CurrentExpandCollapseState() }.ok() != Some(ExpandCollapseState_Collapsed) {
                let _ = unsafe { pattern.Collapse() };
            }
        }
    }
}

/// Menu wrappers are allowed; never walk through unrelated controls to find command-like buttons.
fn uia_children(
    automation: &IUIAutomation,
    parent: &IUIAutomationElement,
    deadline: Instant,
) -> Vec<IUIAutomationElement> {
    // WinUI leaves decorative separators out of ControlView; RawView preserves their order.
    let Ok(walker) = (unsafe { automation.RawViewWalker() }) else { return Vec::new() };
    let mut result = Vec::new();
    let mut pending = VecDeque::from([(parent.clone(), 0)]);
    let mut visited = 0;
    while let Some((parent, depth)) = pending.pop_front() {
        let mut child = unsafe { walker.GetFirstChildElement(&parent) }.ok();
        while let Some(element) = child {
            if visited >= MAX_ITEMS * 2 || result.len() >= MAX_ITEMS || Instant::now() >= deadline {
                return result;
            }
            visited += 1;
            child = unsafe { walker.GetNextSiblingElement(&element) }.ok();
            let kind = unsafe { element.CurrentControlType() }.ok();
            let separator = is_uia_separator(&element);
            if kind == Some(UIA_MenuItemControlTypeId) || separator {
                result.push(element);
            } else if depth < 4
                && [
                    Some(UIA_MenuControlTypeId),
                    Some(UIA_PaneControlTypeId),
                    Some(UIA_GroupControlTypeId),
                    Some(UIA_CustomControlTypeId),
                ]
                .contains(&kind)
            {
                pending.push_back((element, depth + 1));
            }
        }
    }
    result
}

fn is_uia_separator(element: &IUIAutomationElement) -> bool {
    unsafe { element.CurrentControlType() }.ok() == Some(UIA_SeparatorControlTypeId)
        || unsafe { element.CurrentClassName() }.is_ok_and(|name| crate::menu::is_separator_class(&name.to_string()))
}

/// Some providers (WinUI Notepad) put flyouts beside the menu bar, under the window's PopupWindowSiteBridge.
/// Bind each expanded item to its one unclaimed popup within this window. Nested flyouts keep separate bindings;
/// ambiguity fails closed, and neither the desktop nor other apps/windows are searched.
struct UiaMenuTree<'a> {
    automation: &'a IUIAutomation,
    root: IUIAutomationElement,
    command: CommandKeyMapping,
    popups: Vec<(IUIAutomationElement, IUIAutomationElement)>,
}

impl<'a> UiaMenuTree<'a> {
    fn new(automation: &'a IUIAutomation, root: IUIAutomationElement, command: CommandKeyMapping) -> Self {
        Self { automation, root, command, popups: Vec::new() }
    }

    fn with_popups(
        automation: &'a IUIAutomation,
        root: IUIAutomationElement,
        command: CommandKeyMapping,
        popups: Vec<(IUIAutomationElement, IUIAutomationElement)>,
    ) -> Self {
        Self { automation, root, command, popups }
    }

    fn popup_for(&self, parent: &IUIAutomationElement) -> Option<IUIAutomationElement> {
        self.popups.iter().find(|(item, _)| self.same(item, parent)).map(|(_, popup)| popup.clone())
    }

    fn same(&self, left: &IUIAutomationElement, right: &IUIAutomationElement) -> bool {
        unsafe { self.automation.CompareElements(left, right) }.is_ok_and(|same| same.as_bool())
    }

    /// The children, and whether they come from a popup bound to `parent` (WinUI), whose separators UI Automation
    /// does not expose and are recovered from the item layout.
    fn children(&mut self, parent: &IUIAutomationElement, deadline: Instant) -> (Vec<IUIAutomationElement>, bool) {
        let direct = uia_children(self.automation, parent, deadline);
        if !direct.is_empty() {
            return (direct, false);
        }
        (self.popup_children(parent, deadline), true)
    }

    fn popup_children(&mut self, parent: &IUIAutomationElement, deadline: Instant) -> Vec<IUIAutomationElement> {
        let expanded = expandable(parent).and_then(|pattern| unsafe { pattern.CurrentExpandCollapseState() }.ok());
        if expanded != Some(ExpandCollapseState_Expanded) && expanded != Some(ExpandCollapseState_PartiallyExpanded) {
            return Vec::new();
        }
        if let Some((_, popup)) = self.popups.iter().find(|(item, _)| self.same(item, parent)) {
            return uia_children(self.automation, popup, deadline);
        }
        let mut candidates = self
            .popup_menus(deadline)
            .into_iter()
            .filter(|popup| !self.popups.iter().any(|(_, used)| self.same(used, popup)));
        let Some(popup) = candidates.next() else { return Vec::new() };
        if candidates.next().is_some() {
            return Vec::new();
        }
        let items = uia_children(self.automation, &popup, deadline);
        if !items.is_empty() {
            self.popups.push((parent.clone(), popup));
        }
        items
    }

    fn popup_menus(&self, deadline: Instant) -> Vec<IUIAutomationElement> {
        let Ok(walker) = (unsafe { self.automation.ControlViewWalker() }) else { return Vec::new() };
        // Reacquire the HWND's element after expansion: a WinUI popup attaches a new fragment to the window.
        let root = unsafe { self.root.CurrentNativeWindowHandle() }
            .and_then(|hwnd| unsafe { self.automation.ElementFromHandle(hwnd) })
            .unwrap_or_else(|_| self.root.clone());
        let mut pending = VecDeque::from([(root, 0, false)]);
        let mut result = Vec::new();
        let mut remaining = 300;
        while let Some((element, depth, in_popup)) = pending.pop_front() {
            if remaining == 0 || Instant::now() >= deadline {
                break;
            }
            remaining -= 1;
            let Ok(kind) = (unsafe { element.CurrentControlType() }) else { continue };
            let class = unsafe { element.CurrentClassName() }.map(|value| value.to_string()).unwrap_or_default();
            let in_popup = in_popup || class == "Microsoft.UI.Content.PopupWindowSiteBridge" || class == "Popup";
            if kind == UIA_MenuControlTypeId && in_popup {
                if unsafe { element.CurrentIsOffscreen() }.is_ok_and(|hidden| !hidden.as_bool()) {
                    result.push(element);
                }
                continue;
            }
            // Traverse structural containers only, never document text, controls, menu items, or other dialogs.
            let wrapper =
                kind == UIA_PaneControlTypeId || kind == UIA_GroupControlTypeId || kind == UIA_CustomControlTypeId;
            if depth >= 8 || (depth > 0 && !wrapper && !(kind == UIA_WindowControlTypeId && in_popup)) {
                continue;
            }
            let mut child = unsafe { walker.GetFirstChildElement(&element) }.ok();
            let mut siblings = 0;
            while let Some(element) = child {
                if siblings >= MAX_ITEMS || Instant::now() >= deadline {
                    break;
                }
                siblings += 1;
                child = unsafe { walker.GetNextSiblingElement(&element) }.ok();
                pending.push_back((element, depth + 1, in_popup));
            }
        }
        result
    }
}

fn uia_items(
    tree: &mut UiaMenuTree<'_>,
    parent: &IUIAutomationElement,
    depth: usize,
    deadline: Instant,
) -> Vec<RemoteMenuItem> {
    uia_snapshot(tree, parent, depth, deadline).into_iter().map(|(item, _)| item).collect()
}

fn uia_snapshot(
    tree: &mut UiaMenuTree<'_>,
    parent: &IUIAutomationElement,
    depth: usize,
    deadline: Instant,
) -> Vec<(RemoteMenuItem, IUIAutomationElement)> {
    let (children, from_popup) = tree.children(parent, deadline);
    // WinUI separators have no automation peer; a wider gap between two items is the only trace of one.
    let separators = if from_popup {
        let spans: Vec<_> = children
            .iter()
            .map(|element| unsafe { element.CurrentBoundingRectangle() }.map(|rect| (rect.top, rect.bottom)).ok())
            .collect();
        separators_after(&spans)
    } else {
        vec![false; children.len()]
    };
    let mut position = 0;
    let mut result = Vec::new();
    for (element, separator_after) in children.into_iter().zip(separators) {
        if Instant::now() >= deadline {
            break;
        }
        let Some(item) = uia_item(tree, &element, position, depth, deadline) else { continue };
        position += 1;
        result.push((item, element.clone()));
        if separator_after {
            // The separator keeps its neighbour's element only to fill the pair: `uia_path` never selects it.
            result.push((layout_separator(position), element));
            position += 1;
        }
    }
    result
}

fn layout_separator(position: usize) -> RemoteMenuItem {
    RemoteMenuItem {
        index: position as i64,
        title: String::new(),
        is_enabled: false,
        is_separator: true,
        is_checked: false,
        key_equivalent: String::new(),
        key_modifiers: NO_COMMAND,
        children: None,
    }
}

fn uia_item(
    tree: &mut UiaMenuTree<'_>,
    element: &IUIAutomationElement,
    position: usize,
    depth: usize,
    deadline: Instant,
) -> Option<RemoteMenuItem> {
    unsafe {
        let is_separator = is_uia_separator(element);
        let name = if is_separator { String::new() } else { element.CurrentName().ok()?.to_string() };
        let shortcut = if is_separator {
            String::new()
        } else {
            element.CurrentAcceleratorKey().map(|key| key.to_string()).unwrap_or_default()
        };
        let parsed = parse_uia_label(&name, &shortcut, tree.command);
        let children = expandable(element)
            .map(|_| if depth == 0 { Vec::new() } else { uia_items(tree, element, depth - 1, deadline) });
        let is_checked = element
            .GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)
            .and_then(|pattern| pattern.CurrentToggleState())
            .is_ok_and(|state| state == ToggleState_On);
        Some(RemoteMenuItem {
            index: position as i64,
            title: parsed.title,
            is_enabled: element.CurrentIsEnabled().is_ok_and(|enabled| enabled.as_bool()),
            is_separator,
            is_checked,
            key_equivalent: parsed.key_equivalent,
            key_modifiers: parsed.key_modifiers,
            children,
        })
    }
}

fn wait_for_items(tree: &mut UiaMenuTree<'_>, parent: &IUIAutomationElement, deadline: Instant) {
    let wait_until = deadline.min(Instant::now() + Duration::from_millis(500));
    while Instant::now() < wait_until {
        if !tree.children(parent, deadline).0.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

fn uia_path(
    tree: &mut UiaMenuTree<'_>,
    mut parent: IUIAutomationElement,
    path: &[MenuPathElement],
    opened: &mut OpenedMenus,
    deadline: Instant,
) -> Option<IUIAutomationElement> {
    for (depth, step) in path.iter().enumerate() {
        let snapshot = uia_snapshot(tree, &parent, 0, deadline);
        let items: Vec<_> = snapshot.iter().map(|(item, _)| item.clone()).collect();
        let matched = matching(&items, step)?;
        // A separator (also one found from the layout, which carries a neighbour's element) is never a target.
        if items[matched].is_separator {
            return None;
        }
        parent = snapshot[matched].1.clone();
        if !unsafe { parent.CurrentIsEnabled() }.ok()?.as_bool() {
            return None;
        }
        if depth + 1 < path.len() {
            opened.expand(&parent);
            wait_for_items(tree, &parent, deadline);
        }
    }
    Some(parent)
}


//! Choosing a server's desktop widgets and their order (G-102 / W-127; the Mac's and the iPad's `WidgetPickerView`). A
//! modal dialog built in memory like `text_prompt`: one list with a check box per widget, the chosen ones first in their
//! order, then the others; Move Up and Move Down reorder the chosen ones. Every change is kept at once
//! (`app::change_widget_keys`). The list follows the connection (`refresh`, called when it changes). The Mac and the iPad
//! show each widget's picture in the list; this one shows the titles (`docs/ref/ux-parity.md`).

use std::cell::{Cell, RefCell};

use dm_client_core::main_view;
use dm_client_core::overlay::Language;
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    ICC_LISTVIEW_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx, LIST_VIEW_ITEM_STATE_FLAGS, LVCF_WIDTH, LVCOLUMNW, LVIF_STATE,
    LVIF_TEXT, LVIS_FOCUSED, LVIS_SELECTED, LVIS_STATEIMAGEMASK, LVITEMW, LVM_DELETEALLITEMS, LVM_ENSUREVISIBLE, LVM_GETNEXTITEM,
    LVM_INSERTCOLUMNW, LVM_INSERTITEMW, LVM_SETEXTENDEDLISTVIEWSTYLE, LVM_SETITEMSTATE, LVN_ITEMCHANGED, LVNI_SELECTED,
    LVS_EX_CHECKBOXES, LVS_EX_FULLROWSELECT, LVS_NOCOLUMNHEADER, LVS_REPORT, LVS_SHOWSELALWAYS, LVS_SINGLESEL, NMHDR, NMLISTVIEW,
};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, GetFocus};
use windows::Win32::UI::WindowsAndMessaging::{
    DLGTEMPLATE, DS_CENTER, DS_MODALFRAME, DS_SETFONT, DialogBoxIndirectParamW, EndDialog, GetClientRect, GetDlgItem, PostMessageW,
    SM_CXVSCROLL, SW_HIDE, SW_SHOW, SendMessageW, SetWindowTextW, ShowWindow, WM_APP, WM_COMMAND, WM_INITDIALOG, WM_NEXTDLGCTL, WM_NOTIFY, WS_BORDER, WS_CAPTION,
    WS_CHILD, WS_POPUP, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};
use windows::core::{HSTRING, PCWSTR, PWSTR};

use crate::app::{self, WidgetView};

const ID_OK: u16 = 1;
const ID_CANCEL: u16 = 2;
const ID_STATUS: u16 = 100;
const ID_LIST: u16 = 101;
const ID_UP: u16 = 102;
const ID_DOWN: u16 = 103;
const ID_FORGET: u16 = 104;
/// The list is filled again after a change, outside the list's own notification.
const WM_REFILL: u32 = WM_APP + 1;
/// The state image of a check box: 1 unchecked, 2 checked (`INDEXTOSTATEIMAGEMASK`).
const UNCHECKED: u32 = 1 << 12;
const CHECKED: u32 = 2 << 12;

struct Picker {
    dialog: HWND,
    connection: u32,
    language: Language,
    view: WidgetView,
    /// The widget keys in the list's rows, in order.
    rows: Vec<String>,
    /// The row to select after the list is filled again (the one just moved).
    selects: Option<String>,
    /// The list was filled once (the first fill happens whatever the view).
    is_filled: bool,
}

thread_local! {
    static PICKER: RefCell<Option<Picker>> = const { RefCell::new(None) };
    /// The list is being filled: its check box notifications are not the user's.
    static FILLING: Cell<bool> = const { Cell::new(false) };
    /// A `WM_REFILL` is on its way: more changes of the connection need no other.
    static REFILL_POSTED: Cell<bool> = const { Cell::new(false) };
}

/// Whether the picker is up (its dialog is modal to the main window only, so a viewer could still ask for the panel).
pub fn is_open() -> bool {
    PICKER.with(|slot| slot.borrow().is_some())
}

/// Chooses the widgets of `connection` over `owner`. `shows_after`: it came from "Show Widgets" with none chosen, so the
/// panel comes once something is chosen.
pub fn show(connection: u32, owner: HWND, shows_after: bool) {
    if PICKER.with(|slot| slot.borrow().is_some()) {
        return;
    }
    let language = crate::add_server::language();
    unsafe {
        let controls = INITCOMMONCONTROLSEX { dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32, dwICC: ICC_LISTVIEW_CLASSES };
        let _ = InitCommonControlsEx(&controls);
    }
    // A `WM_REFILL` posted to an earlier picker that ended before it came is never coming (review 09b174a..aab214b,
    // agy R1 / Codex R8).
    REFILL_POSTED.with(|posted| posted.set(false));
    PICKER.with(|slot| {
        *slot.borrow_mut() =
            Some(Picker { dialog: HWND::default(), connection, language, view: WidgetView::default(), rows: Vec::new(), selects: None, is_filled: false });
    });
    let token = app::show_widgets(connection, dm_client_core::widget_refresh::Mode::Titles);
    let words = template(language);
    // A dialog template must start on a DWORD boundary.
    let mut buffer = vec![0u32; words.len().div_ceil(2)];
    unsafe { std::ptr::copy_nonoverlapping(words.as_ptr(), buffer.as_mut_ptr().cast::<u16>(), words.len()) };
    unsafe {
        if let Ok(instance) = GetModuleHandleW(None) {
            DialogBoxIndirectParamW(Some(instance.into()), buffer.as_ptr().cast::<DLGTEMPLATE>(), Some(owner), Some(procedure), LPARAM(0));
        }
    }
    PICKER.with(|slot| slot.borrow_mut().take());
    REFILL_POSTED.with(|posted| posted.set(false));
    app::hide_widgets(connection, token);
    let has_chosen = app::widget_view(connection, None).is_some_and(|view| !view.chosen.is_empty());
    if shows_after && has_chosen {
        crate::widget_panel::open(connection, owner, false);
    }
}

/// The connection changed: the list follows it, once the message being handled is over. It may be the list's own
/// notification (a choice publishes the main window, which comes here), which must not see the list filled under it.
pub fn refresh() {
    let Some(dialog) = PICKER.with(|slot| slot.borrow().as_ref().map(|picker| picker.dialog)) else { return };
    if !dialog.is_invalid() {
        post_refill(dialog);
    }
}

fn post_refill(dialog: HWND) {
    if REFILL_POSTED.with(|posted| posted.replace(true)) {
        return;
    }
    // Not posted (the dialog is gone): the next change posts again.
    if unsafe { PostMessageW(Some(dialog), WM_REFILL, WPARAM(0), LPARAM(0)) }.is_err() {
        REFILL_POSTED.with(|posted| posted.set(false));
    }
}

/// Reads the widgets again and fills the list when they changed.
fn refill(dialog: HWND) {
    let Some(connection) = PICKER.with(|slot| slot.borrow().as_ref().map(|picker| picker.connection)) else { return };
    // Titles only: no picture is copied (agy R26).
    let Some(view) = app::widget_view(connection, None) else {
        unsafe {
            let _ = EndDialog(dialog, 0);
        }
        return;
    };
    // What the list needs, taken out of the state: filling the list sends notifications that read it.
    let filling = PICKER.with(|slot| {
        let mut slot = slot.borrow_mut();
        let picker = slot.as_mut()?;
        let same = picker.view.is_listed == view.is_listed && picker.view.all == view.all && picker.view.keys == view.keys;
        picker.view = view;
        if same && picker.selects.is_none() && picker.is_filled {
            return None;
        }
        picker.is_filled = true;
        Some((picker.language, picker.view.clone(), picker.selects.take(), picker.rows.clone()))
    });
    let Some((language, view, selects, old_rows)) = filling else { return };
    FILLING.with(|filling| filling.set(true));
    let rows = fill(dialog, language, &view, selects, &old_rows);
    FILLING.with(|filling| filling.set(false));
    PICKER.with(|slot| {
        if let Some(picker) = slot.borrow_mut().as_mut() {
            picker.rows = rows;
        }
    });
    PICKER.with(|slot| {
        if let Some(picker) = slot.borrow().as_ref() {
            update_buttons(picker);
        }
    });
}

/// Fills the status line and the list from `view`; returns the rows' keys. `old_rows` are the keys of the rows before, for
/// the selection to stay on the same widget.
fn fill(dialog: HWND, language: Language, view: &WidgetView, selects: Option<String>, old_rows: &[String]) -> Vec<String> {
    let status = if !view.is_listed {
        main_view::WIDGETS_LOADING
    } else if view.all.is_empty() {
        main_view::WIDGETS_SERVER_HAS_NONE
    } else if view.chosen.len() < view.keys.len() {
        main_view::WIDGETS_SOME_MISSING
    } else {
        main_view::WIDGETS_CHOOSE_BELOW
    };
    let has_missing = view.is_listed && view.chosen.len() < view.keys.len();
    let mut rows: Vec<(String, String, bool)> =
        view.chosen.iter().map(|widget| (widget.key.clone(), row_text(&widget.title, &widget.app_name), true)).collect();
    rows.extend(
        view.all
            .iter()
            .filter(|widget| !view.keys.contains(&widget.key))
            .map(|widget| (widget.key.clone(), row_text(&widget.title, &widget.app_name), false)),
    );
    unsafe {
        if let Ok(label) = GetDlgItem(Some(dialog), i32::from(ID_STATUS)) {
            let text = HSTRING::from(main_view::pick(language, status));
            let _ = SetWindowTextW(label, PCWSTR(text.as_ptr()));
        }
        if let Ok(forget) = GetDlgItem(Some(dialog), i32::from(ID_FORGET)) {
            if !has_missing {
                keep_focus_off(dialog, forget);
            }
            let _ = ShowWindow(forget, if has_missing { SW_SHOW } else { SW_HIDE });
        }
        if let Ok(list) = GetDlgItem(Some(dialog), i32::from(ID_LIST)) {
            let selected = selects.or_else(|| selected_row(list).and_then(|row| old_rows.get(row).cloned()));
            SendMessageW(list, LVM_DELETEALLITEMS, None, None);
            for (index, (key, text, is_chosen)) in rows.iter().enumerate() {
                let mut wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
                let item = LVITEMW { mask: LVIF_TEXT, iItem: index as i32, pszText: PWSTR(wide.as_mut_ptr()), ..Default::default() };
                SendMessageW(list, LVM_INSERTITEMW, None, Some(LPARAM(std::ptr::from_ref(&item) as isize)));
                set_state(list, index, if *is_chosen { CHECKED } else { UNCHECKED }, LVIS_STATEIMAGEMASK.0);
                if selected.as_deref() == Some(key.as_str()) {
                    set_state(list, index, LVIS_SELECTED.0 | LVIS_FOCUSED.0, LVIS_SELECTED.0 | LVIS_FOCUSED.0);
                    SendMessageW(list, LVM_ENSUREVISIBLE, Some(WPARAM(index)), Some(LPARAM(0)));
                }
            }
        }
    }
    rows.into_iter().map(|(key, _, _)| key).collect()
}

fn row_text(title: &str, app_name: &str) -> String {
    if title == app_name || app_name.is_empty() { title.to_string() } else { format!("{title} — {app_name}") }
}

fn set_state(list: HWND, index: usize, state: u32, mask: u32) {
    let item = LVITEMW {
        mask: LVIF_STATE,
        state: LIST_VIEW_ITEM_STATE_FLAGS(state),
        stateMask: LIST_VIEW_ITEM_STATE_FLAGS(mask),
        ..Default::default()
    };
    unsafe { SendMessageW(list, LVM_SETITEMSTATE, Some(WPARAM(index)), Some(LPARAM(std::ptr::from_ref(&item) as isize))) };
}

fn selected_row(list: HWND) -> Option<usize> {
    let row = unsafe { SendMessageW(list, LVM_GETNEXTITEM, Some(WPARAM(usize::MAX)), Some(LPARAM(LVNI_SELECTED as isize))) }.0;
    usize::try_from(row).ok()
}

/// Move Up / Move Down work on a chosen row that can move that way.
fn update_buttons(picker: &Picker) {
    let dialog = picker.dialog;
    let chosen = picker.view.chosen.len();
    let row = unsafe { GetDlgItem(Some(dialog), i32::from(ID_LIST)) }.ok().and_then(selected_row);
    unsafe {
        if let Ok(up) = GetDlgItem(Some(dialog), i32::from(ID_UP)) {
            let is_enabled = row.is_some_and(|row| row > 0 && row < chosen);
            if !is_enabled {
                keep_focus_off(dialog, up);
            }
            let _ = EnableWindow(up, is_enabled);
        }
        if let Ok(down) = GetDlgItem(Some(dialog), i32::from(ID_DOWN)) {
            let is_enabled = row.is_some_and(|row| row + 1 < chosen);
            if !is_enabled {
                keep_focus_off(dialog, down);
            }
            let _ = EnableWindow(down, is_enabled);
        }
    }
}

/// A control about to be disabled or hidden gives its focus to the list first: a dialog whose focused control is
/// disabled takes no more keys (agy R26).
fn keep_focus_off(dialog: HWND, control: HWND) {
    unsafe {
        if GetFocus() != control {
            return;
        }
        if let Ok(list) = GetDlgItem(Some(dialog), i32::from(ID_LIST)) {
            SendMessageW(dialog, WM_NEXTDLGCTL, Some(WPARAM(list.0 as usize)), Some(LPARAM(1)));
        }
    }
}

/// Makes `change` and fills the list again once the notification that led here is over.
fn choose(dialog: HWND, connection: u32, change: app::WidgetChange, selects: Option<String>) {
    PICKER.with(|slot| {
        if let Some(picker) = slot.borrow_mut().as_mut() {
            picker.selects = selects;
        }
    });
    app::change_widget_keys(connection, change);
    post_refill(dialog);
}

unsafe extern "system" fn procedure(dialog: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> isize {
    unsafe {
        match message {
            WM_INITDIALOG => {
                PICKER.with(|slot| {
                    if let Some(picker) = slot.borrow_mut().as_mut() {
                        picker.dialog = dialog;
                    }
                });
                if let Ok(list) = GetDlgItem(Some(dialog), i32::from(ID_LIST)) {
                    let styles = (LVS_EX_CHECKBOXES | LVS_EX_FULLROWSELECT) as isize;
                    SendMessageW(list, LVM_SETEXTENDEDLISTVIEWSTYLE, Some(WPARAM(styles as usize)), Some(LPARAM(styles)));
                    let mut client = RECT::default();
                    let _ = GetClientRect(list, &mut client);
                    // Room for the vertical scroll bar, which a long list shows: the column would otherwise be wider
                    // than the list and bring a horizontal one too (agy R26).
                    let scroll_bar = GetSystemMetricsForDpi(SM_CXVSCROLL, GetDpiForWindow(list));
                    let column = LVCOLUMNW { mask: LVCF_WIDTH, cx: (client.right - client.left - scroll_bar).max(1), ..Default::default() };
                    SendMessageW(list, LVM_INSERTCOLUMNW, Some(WPARAM(0)), Some(LPARAM(std::ptr::from_ref(&column) as isize)));
                }
                refill(dialog);
                // TRUE: the focus goes to the first tab stop, the list.
                1
            }
            WM_REFILL => {
                REFILL_POSTED.with(|posted| posted.set(false));
                refill(dialog);
                1
            }
            WM_NOTIFY => {
                let header = &*(lparam.0 as *const NMHDR);
                if header.idFrom == usize::from(ID_LIST) && header.code == LVN_ITEMCHANGED {
                    let change = &*(lparam.0 as *const NMLISTVIEW);
                    item_changed(dialog, change);
                }
                0
            }
            WM_COMMAND => {
                let id = (wparam.0 & 0xFFFF) as u16;
                match id {
                    ID_OK | ID_CANCEL => {
                        let _ = EndDialog(dialog, 1);
                    }
                    ID_UP | ID_DOWN => move_selected(dialog, if id == ID_UP { -1 } else { 1 }),
                    ID_FORGET => {
                        if let Some(connection) = PICKER.with(|slot| slot.borrow().as_ref().map(|picker| picker.connection)) {
                            choose(dialog, connection, app::WidgetChange::ForgetMissing, None);
                        }
                    }
                    _ => return 0,
                }
                1
            }
            _ => 0,
        }
    }
}

/// A check box was ticked or cleared (by the user: not while the list is filled), or the selection moved.
fn item_changed(dialog: HWND, change: &NMLISTVIEW) {
    if FILLING.with(Cell::get) {
        return;
    }
    let toggled = PICKER.with(|slot| {
        let slot = slot.borrow();
        let picker = slot.as_ref()?;
        update_buttons(picker);
        let changed = (change.uNewState ^ change.uOldState) & LVIS_STATEIMAGEMASK.0;
        if changed == 0 || change.uOldState & LVIS_STATEIMAGEMASK.0 == 0 {
            return None;
        }
        let key = picker.rows.get(usize::try_from(change.iItem).ok()?)?.clone();
        Some((picker.connection, key))
    });
    if let Some((connection, key)) = toggled {
        choose(dialog, connection, app::WidgetChange::Toggle(key.clone()), Some(key));
    }
}

fn move_selected(dialog: HWND, offset: isize) {
    let moved = PICKER.with(|slot| {
        let slot = slot.borrow();
        let picker = slot.as_ref()?;
        let list = unsafe { GetDlgItem(Some(dialog), i32::from(ID_LIST)) }.ok()?;
        let row = selected_row(list)?;
        // The rows are what the list shows: the move itself is worked out on the connection's latest choice.
        if row >= picker.view.chosen.len() {
            return None;
        }
        let key = picker.rows.get(row)?.clone();
        Some((picker.connection, key))
    });
    if let Some((connection, key)) = moved {
        choose(dialog, connection, app::WidgetChange::Move(key.clone(), offset), Some(key));
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// The dialog in dialog units: the status line, the list, Move Up / Move Down / Forget Them, and Done.
fn template(language: Language) -> Vec<u16> {
    const WIDTH: i16 = 260;
    const HEIGHT: i16 = 236;
    let say = |text| main_view::pick(language, text);
    let mut words = Vec::new();
    let style = (DS_MODALFRAME | DS_CENTER | DS_SETFONT) as u32 | (WS_POPUP | WS_CAPTION | WS_SYSMENU).0;
    push_u32(&mut words, style);
    push_u32(&mut words, 0);
    words.push(6); // items
    words.extend([0, 0, WIDTH as u16, HEIGHT as u16]);
    words.push(0); // no menu
    words.push(0); // the standard dialog class
    words.extend(wide(say(main_view::WIDGETS)));
    words.push(9); // point size
    words.extend(wide("Segoe UI"));
    let child = WS_CHILD.0 | WS_VISIBLE.0;
    item(&mut words, child, (7, 7, WIDTH - 14, 18), ID_STATUS, Class::Atom(0x0082), "");
    let list_style = child | WS_BORDER.0 | WS_TABSTOP.0 | WS_VSCROLL.0 | LVS_REPORT | LVS_SINGLESEL | LVS_SHOWSELALWAYS | LVS_NOCOLUMNHEADER;
    item(&mut words, list_style, (7, 28, WIDTH - 14, HEIGHT - 76), ID_LIST, Class::Name("SysListView32"), "");
    let row = HEIGHT - 43;
    item(&mut words, child | WS_TABSTOP.0, (7, row, 62, 14), ID_UP, Class::Atom(0x0080), say(main_view::WIDGETS_MOVE_UP));
    item(&mut words, child | WS_TABSTOP.0, (73, row, 62, 14), ID_DOWN, Class::Atom(0x0080), say(main_view::WIDGETS_MOVE_DOWN));
    // Shown only while some chosen widgets are not on the server.
    item(&mut words, WS_CHILD.0 | WS_TABSTOP.0, (WIDTH - 85, row, 78, 14), ID_FORGET, Class::Atom(0x0080), say(main_view::WIDGETS_FORGET_MISSING));
    // BS_DEFPUSHBUTTON = 1: Enter presses Done; Esc is Cancel, which closes too.
    item(&mut words, child | WS_TABSTOP.0 | 1, (WIDTH - 61, HEIGHT - 21, 54, 14), ID_OK, Class::Atom(0x0080), say(main_view::WIDGETS_DONE));
    words
}

enum Class {
    /// A system class by its atom (0x0080 button, 0x0082 static).
    Atom(u16),
    /// A class by its name (a common control).
    Name(&'static str),
}

fn item(words: &mut Vec<u16>, style: u32, (x, y, width, height): (i16, i16, i16, i16), id: u16, class: Class, text: &str) {
    // Each item starts on a DWORD boundary.
    if words.len() % 2 == 1 {
        words.push(0);
    }
    push_u32(words, style);
    push_u32(words, 0);
    words.extend([x as u16, y as u16, width as u16, height as u16, id]);
    match class {
        Class::Atom(atom) => words.extend([0xFFFF, atom]),
        Class::Name(name) => words.extend(wide(name)),
    }
    words.extend(wide(text));
    words.push(0); // no creation data
}

fn push_u32(words: &mut Vec<u16>, value: u32) {
    words.push((value & 0xFFFF) as u16);
    words.push((value >> 16) as u16);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_header_counts_every_item_and_the_list_names_its_class() {
        let words = template(Language::English);
        assert_eq!(words[4], 6);
        let list: Vec<u16> = "SysListView32".encode_utf16().collect();
        assert!(words.windows(list.len()).any(|window| window == list.as_slice()));
    }

    #[test]
    fn a_change_is_made_on_the_latest_keys_and_a_move_keeps_the_missing_ones_last() {
        let keys = |list: &[&str]| list.iter().map(|key| key.to_string()).collect::<Vec<_>>();
        // "a" is chosen but the server lacks it; "b" and "c" are there.
        let chosen = keys(&["a", "b", "c"]);
        let present = keys(&["b", "c"]);
        assert_eq!(app::WidgetChange::Move("c".into(), -1).apply(&chosen, Some(present.as_slice())), keys(&["c", "b", "a"]));
        assert_eq!(app::WidgetChange::Move("x".into(), -1).apply(&chosen, Some(present.as_slice())), chosen);
        assert_eq!(app::WidgetChange::Toggle("b".into()).apply(&chosen, Some(present.as_slice())), keys(&["a", "c"]));
        assert_eq!(app::WidgetChange::Toggle("d".into()).apply(&chosen, Some(present.as_slice())), keys(&["a", "b", "c", "d"]));
        assert_eq!(app::WidgetChange::ForgetMissing.apply(&chosen, Some(present.as_slice())), present);
        // Without a list nothing is known to be missing: forgetting and moving keep every key (Codex R2).
        assert_eq!(app::WidgetChange::ForgetMissing.apply(&chosen, None), chosen);
        assert_eq!(app::WidgetChange::Move("c".into(), -1).apply(&chosen, None), chosen);
        assert_eq!(app::WidgetChange::Toggle("d".into()).apply(&chosen, None), keys(&["a", "b", "c", "d"]));
        assert_eq!(row_text("Calendar", "Calendar"), "Calendar");
        assert_eq!(row_text("Up Next", "Calendar"), "Up Next — Calendar");
    }
}

//! Whether an open remote menu can take a menu read again in place (`DMProtocol/RemoteMenuShape.swift`, used by
//! `NSMenu.applyStatesInPlace` on the Mac): a Windows menu that is open and emptied and filled again goes blank and fills
//! before the user's eyes (W-103), so a menu with the same items only takes their states, and a changed one waits until it
//! is closed. Both sides pass `Tests/Fixtures/client/menu-shape.json`.

use dm_protocol::{MenuPathElement, RemoteMenuItem};

use crate::menu::item_matching;

/// The same number of items, separators in the same places, and every other item with the same title and with a submenu
/// or not. Enabled, checked, the key equivalent, the position number and a submenu's own items may differ.
// parity: P-menu-shape
pub fn same_shape(current: &[RemoteMenuItem], new: &[RemoteMenuItem]) -> bool {
    current.len() == new.len()
        && current.iter().zip(new).all(|(shown, item)| {
            shown.is_separator == item.is_separator
                && (item.is_separator || (shown.title == item.title && shown.children.is_some() == item.children.is_some()))
        })
}

/// The items of the submenu at `path` in a stored tree (Windows only).
pub fn children_at<'a>(items: &'a [RemoteMenuItem], path: &[MenuPathElement]) -> Option<&'a [RemoteMenuItem]> {
    let (step, rest) = path.split_first()?;
    let children = item_matching(step, items)?.children.as_deref()?;
    if rest.is_empty() { Some(children) } else { children_at(children, rest) }
}

/// `new` updated into a menu that shows `current` (of the same shape): the states of `new` with the submenus that are
/// shown, so that the stored tree keeps describing what the menus hold (Windows only).
pub fn with_states_of(current: &[RemoteMenuItem], new: &[RemoteMenuItem]) -> Vec<RemoteMenuItem> {
    current
        .iter()
        .zip(new)
        .map(|(shown, item)| RemoteMenuItem { children: shown.children.clone(), ..item.clone() })
        .collect()
}

/// Whether an item shown as `current` looks different as `new`: greyed, checked or its key equivalent.
pub fn states_differ(current: &[RemoteMenuItem], new: &[RemoteMenuItem]) -> bool {
    current.iter().zip(new).any(|(a, b)| {
        a.is_enabled != b.is_enabled || a.is_checked != b.is_checked || a.key_equivalent != b.key_equivalent || a.key_modifiers != b.key_modifiers
    })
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

    fn step(index: i64, title: &str) -> MenuPathElement {
        MenuPathElement { index, title: title.into() }
    }

    #[test]
    fn the_shared_cases_give_the_same_answer() {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/client/menu-shape.json");
        let fixture: serde_json::Value = serde_json::from_str(text).unwrap();
        let cases = fixture["cases"].as_array().unwrap();
        assert!(cases.len() >= 10);
        for case in cases {
            let current: Vec<RemoteMenuItem> = serde_json::from_value(case["current"].clone()).unwrap();
            let new: Vec<RemoteMenuItem> = serde_json::from_value(case["new"].clone()).unwrap();
            assert_eq!(same_shape(&current, &new), case["same"].as_bool().unwrap(), "{}", case["name"]);
        }
    }

    #[test]
    fn a_submenu_is_found_at_any_depth() {
        let tree = vec![item(0, "File", Some(vec![item(0, "New", None), item(1, "Open Recent", Some(vec![item(0, "a.txt", None)]))]))];
        assert_eq!(children_at(&tree, &[step(0, "File")]).map(<[_]>::len), Some(2));
        assert_eq!(children_at(&tree, &[step(0, "File"), step(1, "Open Recent")]).unwrap()[0].title, "a.txt");
        assert!(children_at(&tree, &[step(0, "File"), step(0, "New")]).is_none());
        assert!(children_at(&tree, &[step(0, "Edit")]).is_none());
        assert!(children_at(&tree, &[]).is_none());
    }

    #[test]
    fn states_come_from_the_new_items_and_submenus_from_the_shown_ones() {
        let shown = vec![item(0, "New", None), item(1, "Open Recent", Some(vec![item(0, "a.txt", None)]))];
        let mut new = vec![item(0, "New", None), item(1, "Open Recent", Some(vec![item(0, "b.txt", None), item(1, "c.txt", None)]))];
        new[0].is_enabled = false;
        new[1].is_checked = true;
        let merged = with_states_of(&shown, &new);
        assert!(!merged[0].is_enabled);
        assert!(merged[1].is_checked);
        assert_eq!(merged[1].children, shown[1].children);
        assert!(states_differ(&shown, &new));
        assert!(!states_differ(&shown, &shown));
        let mut shortcut = shown.clone();
        shortcut[0].key_equivalent = "n".into();
        assert!(states_differ(&shown, &shortcut));
    }
}

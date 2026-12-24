//! `DMClient/RemoteMenuModel.swift`: the pure parts of a remote app's menus (Mac servers only): finding an item the way
//! the server does, replacing a submenu in the stored tree, and the key equivalent as this PC's menu shows it.
//!
//! In the protocol an item with `children: None` is a plain item, `Some(vec![])` a submenu the server has not read yet
//! (it reads three levels at once and the rest when asked: `refreshMenu`), and `Some(items)` a submenu.

use dm_protocol::{MenuPathElement, RemoteMenuItem};

use crate::keys::MacModifierMapping;

/// The same item as the server finds it: by position and title, or by title when the menu changed.
pub fn item_matching<'a>(step: &MenuPathElement, items: &'a [RemoteMenuItem]) -> Option<&'a RemoteMenuItem> {
    items
        .iter()
        .find(|item| item.index == step.index && item.title == step.title)
        .or_else(|| items.iter().find(|item| item.title == step.title))
}

/// The path of `item` below `parent`.
pub fn path_of(item: &RemoteMenuItem, parent: &[MenuPathElement]) -> Vec<MenuPathElement> {
    let mut path = parent.to_vec();
    path.push(MenuPathElement { index: item.index, title: item.title.clone() });
    path
}

/// Replaces the submenu at `path` in a stored tree (an unknown path leaves the tree as it is).
pub fn replacing_children(items: &[RemoteMenuItem], path: &[MenuPathElement], children: Vec<RemoteMenuItem>) -> Vec<RemoteMenuItem> {
    let Some((step, rest)) = path.split_first() else { return items.to_vec() };
    let Some(target) = item_matching(step, items) else { return items.to_vec() };
    let (index, title) = (target.index, target.title.clone());
    items
        .iter()
        .map(|item| {
            if item.index != index || item.title != title {
                return item.clone();
            }
            let mut item = item.clone();
            item.children = Some(if rest.is_empty() {
                children.clone()
            } else {
                replacing_children(item.children.as_deref().unwrap_or(&[]), rest, children.clone())
            });
            item
        })
        .collect()
}

/// The key of a key equivalent in Mac symbols (`RemoteMenuItem.shortcutDescription` on the Mac and the iPad), for the
/// keys that have one; the others are named as on a PC.
fn mac_key_display(character: char) -> Option<String> {
    let symbol = match character as u32 {
        0x0003 | 0x000D => "↩",
        0x0008 | 0x007F => "⌫",
        0x0009 => "⇥",
        0x001B => "⎋",
        0xF728 => "⌦",
        0xF729 => "↖",
        0xF72B => "↘",
        0xF72C => "⇞",
        0xF72D => "⇟",
        _ => return key_display(character),
    };
    Some(symbol.into())
}

/// The key of a key equivalent as text, for the characters AppKit gives special meanings (a private-use range).
fn key_display(character: char) -> Option<String> {
    Some(match character as u32 {
        0x0003 | 0x000D => "Enter".into(),
        0x0008 | 0x007F => "Backspace".into(),
        0x0009 => "Tab".into(),
        0x001B => "Esc".into(),
        0x0020 => "Space".into(),
        0xF700 => "↑".into(),
        0xF701 => "↓".into(),
        0xF702 => "←".into(),
        0xF703 => "→".into(),
        code @ 0xF704..=0xF717 => format!("F{}", code - 0xF704 + 1),
        0xF727 => "Ins".into(),
        0xF728 => "Del".into(),
        0xF729 => "Home".into(),
        0xF72B => "End".into(),
        0xF72C => "PgUp".into(),
        0xF72D => "PgDn".into(),
        0x0000..=0x001F | 0xE000..=0xF8FF => return None,
        _ => character.to_uppercase().collect(),
    })
}

/// The key equivalent as a Mac menu writes it, e.g. `⇧⌘S` (the phone and tablet clients show the remote Mac's own symbols):
/// `key_modifiers` has 1 = ⇧, 2 = ⌥, 4 = ⌃ and 8 = "without ⌘". None when the item has no key equivalent.
// parity: P-menu-shortcut-text
pub fn mac_shortcut_text(item: &RemoteMenuItem) -> Option<String> {
    let mut characters = item.key_equivalent.chars();
    let character = characters.next()?;
    if characters.next().is_some() {
        return None;
    }
    let key = mac_key_display(character)?;
    let mut text = String::new();
    if item.key_modifiers & 4 != 0 {
        text.push('⌃');
    }
    if item.key_modifiers & 2 != 0 {
        text.push('⌥');
    }
    if item.key_modifiers & 1 != 0 {
        text.push('⇧');
    }
    if item.key_modifiers & 8 == 0 {
        text.push('⌘');
    }
    text.push_str(&key);
    Some(text)
}

/// The key equivalent as a Windows menu shows it, e.g. `Ctrl+Shift+S`: `key_modifiers` has 1 = ⇧, 2 = ⌥, 4 = ⌃ and 8 =
/// "without ⌘" (as `RemoteMenuItem.shortcutDescription`), and ⌘ and ⌃ are named after the PC key that sends them.
pub fn shortcut_text(item: &RemoteMenuItem, mapping: MacModifierMapping) -> Option<String> {
    let mut characters = item.key_equivalent.chars();
    let character = characters.next()?;
    if characters.next().is_some() {
        return None;
    }
    let key = key_display(character)?;
    let (command, control) = match mapping {
        MacModifierMapping::CtrlIsCommand => ("Ctrl", "Win"),
        MacModifierMapping::Physical => ("Win", "Ctrl"),
    };
    let mut parts: Vec<&str> = Vec::new();
    let has_command = item.key_modifiers & 8 == 0;
    // Ctrl first, then Alt, Shift and Win, as Windows writes them.
    let wanted = [
        (has_command, command),
        (item.key_modifiers & 4 != 0, control),
        (item.key_modifiers & 2 != 0, "Alt"),
        (item.key_modifiers & 1 != 0, "Shift"),
    ];
    for name in ["Ctrl", "Alt", "Shift", "Win"] {
        if wanted.iter().any(|(on, label)| *on && *label == name) {
            parts.push(name);
        }
    }
    let mut text = parts.join("+");
    if !text.is_empty() {
        text.push('+');
    }
    text.push_str(&key);
    Some(text)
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
    fn items_are_found_by_position_and_title_or_by_title() {
        let items = vec![item(0, "File", None), item(1, "Edit", None)];
        assert_eq!(item_matching(&step(1, "Edit"), &items).map(|i| i.index), Some(1));
        assert_eq!(item_matching(&step(5, "Edit"), &items).map(|i| i.index), Some(1));
        assert!(item_matching(&step(1, "Nothing"), &items).is_none());
    }

    #[test]
    fn a_submenu_is_replaced_at_any_depth() {
        let tree = vec![item(0, "File", Some(vec![item(0, "Open", Some(vec![]))])), item(1, "Edit", Some(vec![]))];
        let replaced = replacing_children(&tree, &[step(0, "File"), step(0, "Open")], vec![item(0, "Recent", None)]);
        let open = &replaced[0].children.as_ref().unwrap()[0];
        assert_eq!(open.children.as_ref().unwrap()[0].title, "Recent");
        assert_eq!(replaced[1], tree[1]);
        assert_eq!(replacing_children(&tree, &[step(0, "Nowhere")], vec![]), tree);
        assert_eq!(path_of(&tree[0], &[step(9, "App")]), vec![step(9, "App"), step(0, "File")]);
    }

    #[test]
    fn shortcuts_are_named_after_the_pc_keys() {
        let mut save = item(0, "Save", None);
        save.key_equivalent = "s".into();
        // ⌘S: key_modifiers 0 means ⌘ alone.
        assert_eq!(shortcut_text(&save, MacModifierMapping::CtrlIsCommand).as_deref(), Some("Ctrl+S"));
        assert_eq!(shortcut_text(&save, MacModifierMapping::Physical).as_deref(), Some("Win+S"));
        // ⇧⌘S
        save.key_modifiers = 1;
        assert_eq!(shortcut_text(&save, MacModifierMapping::CtrlIsCommand).as_deref(), Some("Ctrl+Shift+S"));
        // ⌃⌥ without ⌘, F5
        let mut run = item(1, "Run", None);
        run.key_equivalent = "\u{F708}".into();
        run.key_modifiers = 8 | 4 | 2;
        assert_eq!(shortcut_text(&run, MacModifierMapping::CtrlIsCommand).as_deref(), Some("Alt+Win+F5"));
        assert_eq!(shortcut_text(&run, MacModifierMapping::Physical).as_deref(), Some("Ctrl+Alt+F5"));
        // No key, or more than one character: nothing.
        assert_eq!(shortcut_text(&item(2, "Plain", None), MacModifierMapping::Physical), None);
        let mut many = item(3, "Many", None);
        many.key_equivalent = "ab".into();
        assert_eq!(shortcut_text(&many, MacModifierMapping::Physical), None);
    }

    /// The cases of `Tests/Fixtures/client/menu-shortcut-text.json` are run by the Swift
    /// `RemoteMenuItem.shortcutDescription` too (P-menu-shortcut-text): Android shows a Mac's menus as the iPad does.
    #[test]
    fn mac_symbols_match_the_shared_cases() {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/client/menu-shortcut-text.json");
        let fixture: serde_json::Value = serde_json::from_str(text).unwrap();
        let cases = fixture["cases"].as_array().unwrap();
        assert!(cases.len() >= 20);
        for case in cases {
            let mut entry = item(0, "Item", None);
            entry.key_equivalent = case["keyEquivalent"].as_str().unwrap().into();
            entry.key_modifiers = case["keyModifiers"].as_i64().unwrap();
            assert_eq!(mac_shortcut_text(&entry).as_deref(), case["expected"].as_str(), "{}", case["name"]);
        }
    }
}

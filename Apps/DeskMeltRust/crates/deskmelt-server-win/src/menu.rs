//! Windows menu labels and paths, shared by the HMENU and UI Automation readers.

use dm_core::keymap::CommandKeyMapping;
use dm_protocol::{MenuPathElement, RemoteMenuItem};

/// `kAXMenuItemCmdModifiersAttribute` bit masks (`RemoteMenuItem.keyModifiers`).
const MOD_SHIFT: i64 = 1;
const MOD_OPTION: i64 = 2;
const MOD_CONTROL: i64 = 4;
pub const NO_COMMAND: i64 = 8;

/// Title and parsed Apple-style menu shortcut (`key_equivalent` is empty and `key_modifiers == NO_COMMAND` when none).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedLabel {
    pub title: String,
    pub key_equivalent: String,
    pub key_modifiers: i64,
}

impl ParsedLabel {
    pub fn plain(title: impl Into<String>) -> Self {
        Self { title: title.into(), key_equivalent: String::new(), key_modifiers: NO_COMMAND }
    }
}

/// Some WinUI separators have no control type in RawView; their framework class is still explicit.
pub fn is_separator_class(class: &str) -> bool {
    matches!(class, "MenuFlyoutSeparator" | "Microsoft.UI.Xaml.Controls.MenuFlyoutSeparator")
}

/// Where WinUI draws a separator: it has no automation peer, so the only trace is a wider gap between the vertical
/// extents (top, bottom) of two neighbouring items than between the others. Returns, per item, whether a separator
/// follows it. Items whose extent is unknown, and menus with fewer than two gaps, never get one.
pub fn separators_after(spans: &[Option<(i32, i32)>]) -> Vec<bool> {
    let gaps: Vec<Option<i32>> = spans
        .windows(2)
        .map(|pair| match (pair[0], pair[1]) {
            (Some((_, bottom)), Some((top, _))) => Some(top - bottom),
            _ => None,
        })
        .collect();
    let known: Vec<i32> = gaps.iter().flatten().copied().collect();
    let heights: Vec<i32> = spans.iter().flatten().map(|(top, bottom)| bottom - top).filter(|h| *h > 0).collect();
    let mut result = vec![false; spans.len()];
    if known.len() < 2 || heights.is_empty() {
        return result;
    }
    let base = *known.iter().min().unwrap();
    let average_height = heights.iter().sum::<i32>() / heights.len() as i32;
    // WinUI MenuFlyoutSeparator adds ~3 dp (7 px vs 4 px between 29 px items at 1x, ~4-5 px at 1.75x);
    // ~7.5% of item height (at least 3 px) catches fractional-DPI separators while ignoring 1 px rounding jitter.
    let extra = ((average_height * 3 + 20) / 40).max(3);
    for (index, gap) in gaps.iter().enumerate() {
        result[index] = gap.is_some_and(|gap| gap - base >= extra);
    }
    result
}

/// Parse a Win32 `HMENU` string (`"名前を付けて保存(&A)\tCtrl+Shift+S"`): strip access-key markup while preserving
/// literal `&&`, and convert single-chord shortcuts into `key_equivalent` + `key_modifiers` (falling back to inline
/// text when a shortcut string cannot be represented as a single Mac menu chord).
pub fn parse_hmenu_label(value: &str, command: CommandKeyMapping) -> ParsedLabel {
    let (name, shortcut) = value.split_once('\t').unwrap_or((value, ""));
    finish_label(strip_access_key(name), shortcut, command)
}

/// Parse a UI Automation menu item's `CurrentName` and `CurrentAcceleratorKey`. UIA names already have access-key
/// markup stripped (so a single `&` is literal), though some providers still append `\tShortcut` to `CurrentName`.
pub fn parse_uia_label(name: &str, accelerator: &str, command: CommandKeyMapping) -> ParsedLabel {
    let (base, inline_shortcut) = match name.split_once('\t') {
        Some((left, right)) => (left.trim(), right.trim()),
        None => (name, ""),
    };
    let shortcut = if !inline_shortcut.is_empty() { inline_shortcut } else { accelerator.trim() };
    finish_label(base.to_string(), shortcut, command)
}

fn strip_access_key(name: &str) -> String {
    // Japanese resources often put the access key after the name: ファイル(&F).
    let name = if name.ends_with(')') {
        name.rfind("(&")
            .filter(|&start| name[start + 2..name.len() - 1].chars().count() == 1)
            .map_or(name, |start| &name[..start])
    } else {
        name
    };
    let mut result = String::new();
    let mut chars = name.chars();
    while let Some(character) = chars.next() {
        if character == '&' {
            if let Some(next) = chars.next() {
                result.push(next);
            }
        } else {
            result.push(character);
        }
    }
    result.trim().into()
}

fn finish_label(title: String, shortcut: &str, command: CommandKeyMapping) -> ParsedLabel {
    let shortcut = shortcut.trim();
    if shortcut.is_empty() {
        return ParsedLabel::plain(title);
    }
    if let Some((key_equivalent, key_modifiers)) = parse_shortcut(shortcut, command) {
        return ParsedLabel { title, key_equivalent, key_modifiers };
    }
    let fallback = if title.is_empty() { shortcut.to_string() } else { format!("{title}    {shortcut}") };
    ParsedLabel::plain(fallback)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum KeyKind {
    Character,
    Special,
}

/// Convert a Windows menu accelerator (e.g. `"Ctrl+Shift+S"`, `"Shift+F3"`, `"Del"`, `"Ctrl++"`) into `RemoteMenuItem`
/// fields. Returns `None` for multi-chord or unrecognized strings so the caller keeps the raw text inline.
pub fn parse_shortcut(raw: &str, command: CommandKeyMapping) -> Option<(String, i64)> {
    let mut rest = raw.trim();
    if rest.is_empty() {
        return None;
    }
    let (mut shift, mut alt, mut ctrl, mut win) = (false, false, false, false);
    while let Some((prefix, suffix)) = rest.split_once('+') {
        let token = prefix.trim();
        if token.eq_ignore_ascii_case("ctrl") || token.eq_ignore_ascii_case("control") {
            if ctrl {
                return None;
            }
            ctrl = true;
        } else if token.eq_ignore_ascii_case("shift") {
            if shift {
                return None;
            }
            shift = true;
        } else if token.eq_ignore_ascii_case("alt") {
            if alt {
                return None;
            }
            alt = true;
        } else if token.eq_ignore_ascii_case("win") || token.eq_ignore_ascii_case("windows") {
            if win {
                return None;
            }
            win = true;
        } else {
            break;
        }
        rest = suffix.trim_start();
    }
    let (ch, kind) = parse_key(rest.trim())?;
    if kind == KeyKind::Character && !ctrl && !alt && !win {
        return None;
    }
    let (mac_ctrl, mac_cmd) = match command {
        CommandKeyMapping::Control | CommandKeyMapping::Split => {
            if win {
                // Under Control mapping, ⌘ is already Ctrl; Windows-key chords have no distinct Mac symbol.
                return None;
            }
            if ctrl && (ch == '\t' || ch == ' ') {
                // ⌘Tab and ⌘Space work on the Mac unless the client is set to send them (`SystemShortcut`);
                // pressing ⌃Tab / ⌃Space sends Ctrl+Tab / Ctrl+Space to Windows.
                (true, false)
            } else {
                (false, ctrl)
            }
        }
        CommandKeyMapping::Windows => {
            if win && !ctrl && (ch == '\t' || ch == ' ') {
                return None;
            }
            (ctrl, win)
        }
    };
    if mac_ctrl && alt && mac_cmd {
        // ⌃⌥⌘ combinations are reserved for DeskMelt's own local shortcuts (`KeyForwardingPolicy.isReserved`).
        return None;
    }
    let mut modifiers = if mac_cmd { 0 } else { NO_COMMAND };
    if shift {
        modifiers |= MOD_SHIFT;
    }
    if alt {
        modifiers |= MOD_OPTION;
    }
    if mac_ctrl {
        modifiers |= MOD_CONTROL;
    }
    Some((ch.to_string(), modifiers))
}

fn parse_key(token: &str) -> Option<(char, KeyKind)> {
    if token.is_empty() {
        return None;
    }
    let mut chars = token.chars();
    if let (Some(ch), None) = (chars.next(), chars.next())
        && ch.is_ascii_graphic()
    {
        return Some((ch.to_ascii_uppercase(), KeyKind::Character));
    }
    // Localized WinUI / Windows key descriptions often append the ASCII symbol in parentheses,
    // e.g. "プラス記号 (+)" or "マイナス記号 (-)" in Notepad's Zoom menu.
    if let Some((_, symbol)) = token.strip_suffix(')').and_then(|value| value.rsplit_once(" (")) {
        let mut symbol_chars = symbol.trim().chars();
        if let (Some(ch), None) = (symbol_chars.next(), symbol_chars.next())
            && ch.is_ascii_graphic()
        {
            return Some((ch.to_ascii_uppercase(), KeyKind::Character));
        }
    }
    if let Some(digits) = token.strip_prefix('F').or_else(|| token.strip_prefix('f'))
        && !digits.starts_with('0')
        && let Ok(number @ 1..=20) = digits.parse::<u32>()
    {
        return Some((char::from_u32(0xF704 + number - 1)?, KeyKind::Special));
    }
    match token.to_ascii_lowercase().as_str() {
        "del" | "delete" | "削除" => Some(('\u{F728}', KeyKind::Special)),
        "bksp" | "backspace" | "back" | "バックスペース" => Some(('\u{08}', KeyKind::Special)),
        "esc" | "escape" | "エスケープ" => Some(('\u{1B}', KeyKind::Special)),
        "enter" | "return" => Some(('\r', KeyKind::Special)),
        "tab" | "タブ" => Some(('\t', KeyKind::Special)),
        "space" | "spacebar" | "スペース" | "空白" => Some((' ', KeyKind::Special)),
        "up" | "uparrow" | "up arrow" | "上" | "↑" => Some(('\u{F700}', KeyKind::Special)),
        "down" | "downarrow" | "down arrow" | "下" | "↓" => Some(('\u{F701}', KeyKind::Special)),
        "left" | "leftarrow" | "left arrow" | "左" | "←" => Some(('\u{F702}', KeyKind::Special)),
        "right" | "rightarrow" | "right arrow" | "右" | "→" => Some(('\u{F703}', KeyKind::Special)),
        "ins" | "insert" => Some(('\u{F727}', KeyKind::Special)),
        "home" => Some(('\u{F729}', KeyKind::Special)),
        "end" => Some(('\u{F72B}', KeyKind::Special)),
        "pgup" | "pageup" | "page up" | "prior" => Some(('\u{F72C}', KeyKind::Special)),
        "pgdn" | "pagedown" | "page down" | "next" => Some(('\u{F72D}', KeyKind::Special)),
        "plus" | "add" | "oem_plus" | "oemplus" | "num +" | "numpad+" | "プラス" | "プラス記号" | "テンキーの +" => {
            Some(('+', KeyKind::Character))
        }
        "minus" | "subtract" | "oem_minus" | "oemminus" | "num -" | "numpad-" | "マイナス" | "マイナス記号" | "テンキーの -" => {
            Some(('-', KeyKind::Character))
        }
        "comma" | "oem_comma" | "oemcomma" | "カンマ" | "コンマ" => Some((',', KeyKind::Character)),
        "period" | "oem_period" | "oemperiod" | "decimal" | "ピリオド" => Some(('.', KeyKind::Character)),
        _ => None,
    }
}

/// Match position and title together; if positions shifted, only an unambiguous title is safe (the rule shared with
/// the Mac server, `dm_core::menu_path`).
pub fn matching(items: &[RemoteMenuItem], step: &MenuPathElement) -> Option<usize> {
    dm_core::menu_path::position(items.iter().map(|item| (item.index, item.title.as_str())), step.index, &step.title)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separators_are_framework_elements_not_inferred_from_blank_titles() {
        assert!(is_separator_class("MenuFlyoutSeparator"));
        assert!(is_separator_class("Microsoft.UI.Xaml.Controls.MenuFlyoutSeparator"));
        assert!(!is_separator_class("MenuFlyoutItem"));
        assert!(!is_separator_class(""));
    }

    #[test]
    fn windows_labels_extract_shortcuts_and_preserve_literal_ampersands() {
        let ctrl = CommandKeyMapping::Control;
        assert_eq!(parse_hmenu_label("&File", ctrl), ParsedLabel::plain("File"));
        assert_eq!(
            parse_hmenu_label("Save && E&xit\tCtrl+Shift+S", ctrl),
            ParsedLabel { title: "Save & Exit".into(), key_equivalent: "S".into(), key_modifiers: MOD_SHIFT }
        );
        assert_eq!(parse_hmenu_label("ファイル(&F)", ctrl), ParsedLabel::plain("ファイル"));
        assert_eq!(
            parse_hmenu_label("名前を付けて保存(&A)\tCtrl+Shift+S", ctrl),
            ParsedLabel { title: "名前を付けて保存".into(), key_equivalent: "S".into(), key_modifiers: MOD_SHIFT }
        );
        assert_eq!(parse_hmenu_label("Rock && Roll", ctrl), ParsedLabel::plain("Rock & Roll"));
        assert_eq!(parse_hmenu_label("", ctrl), ParsedLabel::plain(""));

        // UIA CurrentName keeps literal '&' untouched and takes shortcuts from CurrentAcceleratorKey or inline '\t'.
        assert_eq!(
            parse_uia_label("Rock & Roll", "Ctrl+R", ctrl),
            ParsedLabel { title: "Rock & Roll".into(), key_equivalent: "R".into(), key_modifiers: 0 }
        );
        assert_eq!(
            parse_uia_label("Save\tCtrl+Alt+S", "", ctrl),
            ParsedLabel { title: "Save".into(), key_equivalent: "S".into(), key_modifiers: MOD_OPTION }
        );
        // Multi-chord or unrepresentable shortcuts stay inline instead of inventing a broken binding.
        assert_eq!(
            parse_uia_label("Comment", "Ctrl+K, Ctrl+C", ctrl),
            ParsedLabel::plain("Comment    Ctrl+K, Ctrl+C")
        );
        assert_eq!(
            parse_hmenu_label("&Explorer\tWin+E", ctrl),
            ParsedLabel::plain("Explorer    Win+E")
        );
    }

    #[test]
    fn shortcuts_map_modifiers_special_keys_and_local_mac_exceptions() {
        let ctrl = CommandKeyMapping::Control;
        assert_eq!(parse_shortcut("Ctrl+N", ctrl), Some(("N".into(), 0)));
        assert_eq!(parse_shortcut("Ctrl+Shift+S", ctrl), Some(("S".into(), MOD_SHIFT)));
        assert_eq!(parse_shortcut("Ctrl+Alt+S", ctrl), Some(("S".into(), MOD_OPTION)));
        assert_eq!(parse_shortcut("Ctrl++", ctrl), Some(("+".into(), 0)));
        assert_eq!(parse_shortcut("Ctrl+Plus", ctrl), Some(("+".into(), 0)));
        assert_eq!(parse_shortcut("Ctrl+プラス", ctrl), Some(("+".into(), 0)));
        assert_eq!(parse_shortcut("Ctrl + プラス記号 (+)", ctrl), Some(("+".into(), 0)));
        assert_eq!(parse_shortcut("Ctrl+-", ctrl), Some(("-".into(), 0)));
        assert_eq!(parse_shortcut("Ctrl+マイナス", ctrl), Some(("-".into(), 0)));
        assert_eq!(parse_shortcut("Ctrl + マイナス記号 (-)", ctrl), Some(("-".into(), 0)));
        assert_eq!(parse_shortcut("Ctrl+0", ctrl), Some(("0".into(), 0)));
        assert_eq!(parse_shortcut("Ctrl+,", ctrl), Some((",".into(), 0)));
        assert_eq!(parse_shortcut("F3", ctrl), Some(("\u{F706}".into(), NO_COMMAND)));
        assert_eq!(parse_shortcut("Shift+F3", ctrl), Some(("\u{F706}".into(), MOD_SHIFT | NO_COMMAND)));
        assert_eq!(parse_shortcut("F5", ctrl), Some(("\u{F708}".into(), NO_COMMAND)));
        assert_eq!(parse_shortcut("Alt+F4", ctrl), Some(("\u{F707}".into(), MOD_OPTION | NO_COMMAND)));
        assert_eq!(parse_shortcut("Del", ctrl), Some(("\u{F728}".into(), NO_COMMAND)));
        assert_eq!(parse_shortcut("Backspace", ctrl), Some(("\u{08}".into(), NO_COMMAND)));

        // ⌘Tab and ⌘Space stay local on Mac, so Ctrl+Tab / Ctrl+Space must display ⌃, matching what forwards.
        assert_eq!(parse_shortcut("Ctrl+Tab", ctrl), Some(("\t".into(), MOD_CONTROL | NO_COMMAND)));
        assert_eq!(
            parse_shortcut("Ctrl+Shift+Tab", ctrl),
            Some(("\t".into(), MOD_SHIFT | MOD_CONTROL | NO_COMMAND))
        );
        assert_eq!(parse_shortcut("Ctrl+Space", ctrl), Some((" ".into(), MOD_CONTROL | NO_COMMAND)));

        // Bare characters and malformed strings never become unmodified shortcuts.
        assert_eq!(parse_shortcut("A", ctrl), None);
        assert_eq!(parse_shortcut("Shift+A", ctrl), None);
        assert_eq!(parse_shortcut("Ctrl+", ctrl), None);

        // When ⌘ is mapped to the Windows key, Ctrl stays ⌃ and Win becomes ⌘.
        let win = CommandKeyMapping::Windows;
        assert_eq!(parse_shortcut("Ctrl+N", win), Some(("N".into(), MOD_CONTROL | NO_COMMAND)));
        assert_eq!(parse_shortcut("Win+E", win), Some(("E".into(), 0)));
        assert_eq!(parse_shortcut("Win+Tab", win), None);
        assert_eq!(parse_shortcut("Ctrl+Alt+Win+I", win), None);

        // With the left ⌘ as Ctrl and the right ⌘ as Windows, shortcuts read as under Control; the Windows key has no
        // Mac key equivalent.
        let split = CommandKeyMapping::Split;
        assert_eq!(parse_shortcut("Ctrl+C", split), parse_shortcut("Ctrl+C", ctrl));
        assert_eq!(parse_shortcut("Ctrl+Tab", split), Some(("\t".into(), MOD_CONTROL | NO_COMMAND)));
        assert_eq!(parse_shortcut("Win+E", split), None);
    }

    #[test]
    fn a_wider_gap_between_items_is_a_separator_and_even_spacing_is_not() {
        let rows = |tops: &[i32]| tops.iter().map(|top| Some((*top, top + 32))).collect::<Vec<_>>();
        // 32-high rows 4 apart, with a separator after the second and after the fourth.
        assert_eq!(
            separators_after(&rows(&[0, 36, 80, 116, 160, 196])),
            [false, true, false, true, false, false]
        );
        assert_eq!(separators_after(&rows(&[0, 36, 72, 108])), [false; 4]);
        assert_eq!(separators_after(&rows(&[0, 36])), [false; 2]);
        assert_eq!(separators_after(&[None, Some((0, 32)), Some((36, 68)), None]), [false; 4]);

        // Measured WinUI Notepad Edit menu (1x: 29 px items, 4 px normal gap, 7 px separator gap) and 1.75x rounding.
        let edit_1x = [
            (127, 156), (163, 192), (196, 225), (229, 258), (262, 291), (298, 327), (334, 363),
            (367, 396), (400, 429), (433, 462), (466, 495), (502, 531), (535, 564), (571, 600),
        ]
        .map(Some);
        assert_eq!(
            separators_after(&edit_1x),
            [true, false, false, false, true, true, false, false, false, false, true, false, true, false]
        );
        let scaled_175 = [Some((0, 51)), Some((58, 109)), Some((120, 171)), Some((178, 229))];
        assert_eq!(separators_after(&scaled_175), [false, true, false, false]);
    }

    fn item(index: i64, title: &str) -> RemoteMenuItem {
        RemoteMenuItem {
            index,
            title: title.into(),
            is_enabled: true,
            is_separator: false,
            is_checked: false,
            key_equivalent: String::new(),
            key_modifiers: 8,
            children: None,
        }
    }

    #[test]
    fn changed_positions_never_select_an_unrelated_or_ambiguous_command() {
        let items = [item(0, "New"), item(1, "Open"), item(2, "Open")];
        let step = |index, title: &str| MenuPathElement { index, title: title.into() };
        assert_eq!(matching(&items, &step(0, "Open")), None);
        assert_eq!(matching(&items, &step(1, "Open")), Some(1));
        assert_eq!(matching(&items, &step(-1, "New")), Some(0));
        assert_eq!(matching(&items, &step(100, "Quit")), None);
    }
}

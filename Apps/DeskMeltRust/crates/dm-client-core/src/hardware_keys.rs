//! `Apps/DeskMeltiOS/HardwareKeyboard.swift` and `DMInput/HIDKeyMap.swift` for a keyboard on an Android device: the keys
//! go to the server as Mac key codes (`kVK_*`, physical positions), so the remote machine's input source does the typing
//! as it does for the Mac client's keys. Android reports Linux scan codes (also physical positions: the JIS keys have their
//! own), and `KeyEvent.keyCode` for a device that has no scan codes (a virtual keyboard, `adb shell input`).

use std::collections::{BTreeSet, HashMap, HashSet};

use dm_core::keymap::{flags, mac};
use dm_protocol::InputEvent;

use crate::key_remap::{KeyRemapRule, KeyRemapper, Remapped, SourceKind};

/// The Mac key code for a Linux input scan code (`KEY_*`), or `None` for a key the Mac has no code for.
pub fn mac_key_code_for_scan_code(scan_code: i32) -> Option<u16> {
    Some(match scan_code {
        1 => 0x35,  // ESC
        2 => 0x12,  // 1
        3 => 0x13,  // 2
        4 => 0x14,  // 3
        5 => 0x15,  // 4
        6 => 0x17,  // 5
        7 => 0x16,  // 6
        8 => 0x1A,  // 7
        9 => 0x1C,  // 8
        10 => 0x19, // 9
        11 => 0x1D, // 0
        12 => 0x1B, // -
        13 => 0x18, // =
        14 => 0x33, // BACKSPACE
        15 => 0x30, // TAB
        16 => 0x0C, // Q
        17 => 0x0D, // W
        18 => 0x0E, // E
        19 => 0x0F, // R
        20 => 0x11, // T
        21 => 0x10, // Y
        22 => 0x20, // U
        23 => 0x22, // I
        24 => 0x1F, // O
        25 => 0x23, // P
        26 => 0x21, // [
        27 => 0x1E, // ]
        28 => 0x24, // ENTER
        29 => mac::CONTROL,
        30 => 0x00, // A
        31 => 0x01, // S
        32 => 0x02, // D
        33 => 0x03, // F
        34 => 0x05, // G
        35 => 0x04, // H
        36 => 0x26, // J
        37 => 0x28, // K
        38 => 0x25, // L
        39 => 0x29, // ;
        40 => 0x27, // '
        41 => 0x32, // `
        42 => mac::SHIFT,
        43 => 0x2A, // \
        44 => 0x06, // Z
        45 => 0x07, // X
        46 => 0x08, // C
        47 => 0x09, // V
        48 => 0x0B, // B
        49 => 0x2D, // N
        50 => 0x2E, // M
        51 => 0x2B, // ,
        52 => 0x2F, // .
        53 => 0x2C, // /
        54 => mac::RIGHT_SHIFT,
        55 => 0x43, // KP *
        56 => mac::OPTION,
        57 => 0x31, // SPACE
        58 => mac::CAPS_LOCK,
        59 => 0x7A, // F1
        60 => 0x78, // F2
        61 => 0x63, // F3
        62 => 0x76, // F4
        63 => 0x60, // F5
        64 => 0x61, // F6
        65 => 0x62, // F7
        66 => 0x64, // F8
        67 => 0x65, // F9
        68 => 0x6D, // F10
        69 => 0x47, // NUMLOCK → Clear
        71 => 0x59, // KP 7
        72 => 0x5B, // KP 8
        73 => 0x5C, // KP 9
        74 => 0x4E, // KP -
        75 => 0x56, // KP 4
        76 => 0x57, // KP 5
        77 => 0x58, // KP 6
        78 => 0x45, // KP +
        79 => 0x53, // KP 1
        80 => 0x54, // KP 2
        81 => 0x55, // KP 3
        82 => 0x52, // KP 0
        83 => 0x41, // KP .
        85 => mac::INPUT_METHOD_TOGGLE, // ZENKAKUHANKAKU: 半角/全角 (the grave accent's position is 41)
        86 => 0x0A, // 102ND (the ISO key next to left shift)
        87 => 0x67, // F11
        88 => 0x6F, // F12
        89 => 0x5E, // RO (JIS ろ / _)
        90 => mac::KATAKANA_HIRAGANA, // KATAKANA
        91 => mac::KATAKANA_HIRAGANA, // HIRAGANA
        92 => mac::HENKAN, // HENKAN: 変換 (the key right of the space bar)
        93 => mac::KATAKANA_HIRAGANA, // KATAKANAHIRAGANA
        94 => mac::MUHENKAN, // MUHENKAN: 無変換 (the key left of the space bar)
        95 => 0x5F, // KPJPCOMMA
        96 => 0x4C, // KP ENTER
        97 => mac::RIGHT_CONTROL,
        98 => 0x4B, // KP /
        100 => mac::RIGHT_OPTION,
        102 => 0x73, // HOME
        103 => 0x7E, // UP
        104 => 0x74, // PAGEUP
        105 => 0x7B, // LEFT
        106 => 0x7C, // RIGHT
        107 => 0x77, // END
        108 => 0x7D, // DOWN
        109 => 0x79, // PAGEDOWN
        110 => 0x72, // INSERT (Help)
        111 => 0x75, // DELETE (forward)
        117 => 0x51, // KP =
        // An Apple JIS keyboard's かな is HID LANG1 (0x90) and its 英数 is LANG2 (0x91), as for macOS and the iPad (`HIDKeyMap`). Linux
        // makes LANG1 KEY_HANGEUL (122) and LANG2 KEY_HANJA (123) (`hid_keyboard[]` in drivers/hid/hid-input.c; checked in the kernel
        // source, 2026-11-22: not yet on an Apple keyboard).
        122 => mac::JIS_KANA, // HANGEUL (LANG1): かな
        123 => mac::JIS_EISU, // HANJA (LANG2): 英数
        124 => 0x5D, // YEN
        125 => mac::COMMAND,
        126 => mac::RIGHT_COMMAND,
        183 => 0x69, // F13
        184 => 0x6B, // F14
        185 => 0x71, // F15
        186 => 0x6A, // F16
        187 => 0x40, // F17
        188 => 0x4F, // F18
        189 => 0x50, // F19
        190 => 0x5A, // F20
        _ => return None,
    })
}

/// The Mac key code for an Android `KeyEvent.KEYCODE_*`, for a keyboard that reports no scan code. The letters and digits
/// are positions of the US layout (the remote machine's input source decides the characters).
pub fn mac_key_code_for_key_code(key_code: i32) -> Option<u16> {
    const LETTERS: [u16; 26] = [
        0x00, 0x0B, 0x08, 0x02, 0x0E, 0x03, 0x05, 0x04, 0x22, 0x26, 0x28, 0x25, 0x2E, 0x2D, 0x1F, 0x23, 0x0C, 0x0F, 0x01, 0x11,
        0x20, 0x09, 0x0D, 0x07, 0x10, 0x06,
    ];
    const DIGITS: [u16; 10] = [0x1D, 0x12, 0x13, 0x14, 0x15, 0x17, 0x16, 0x1A, 0x1C, 0x19];
    const FUNCTION_KEYS: [u16; 12] = [0x7A, 0x78, 0x63, 0x76, 0x60, 0x61, 0x62, 0x64, 0x65, 0x6D, 0x67, 0x6F];
    Some(match key_code {
        29..=54 => LETTERS[(key_code - 29) as usize],
        7..=16 => DIGITS[(key_code - 7) as usize],
        131..=142 => FUNCTION_KEYS[(key_code - 131) as usize],
        19 => 0x7E,  // DPAD_UP
        20 => 0x7D,  // DPAD_DOWN
        21 => 0x7B,  // DPAD_LEFT
        22 => 0x7C,  // DPAD_RIGHT
        55 => 0x2B,  // COMMA
        56 => 0x2F,  // PERIOD
        57 => mac::OPTION,
        58 => mac::RIGHT_OPTION,
        59 => mac::SHIFT,
        60 => mac::RIGHT_SHIFT,
        61 => 0x30,  // TAB
        62 => 0x31,  // SPACE
        66 | 160 => 0x24, // ENTER, NUMPAD_ENTER
        67 => 0x33,  // DEL (backspace)
        68 => 0x32,  // GRAVE
        69 => 0x1B,  // MINUS
        70 => 0x18,  // EQUALS
        71 => 0x21,  // LEFT_BRACKET
        72 => 0x1E,  // RIGHT_BRACKET
        73 => 0x2A,  // BACKSLASH
        74 => 0x29,  // SEMICOLON
        75 => 0x27,  // APOSTROPHE
        76 => 0x2C,  // SLASH
        92 => 0x74,  // PAGE_UP
        93 => 0x79,  // PAGE_DOWN
        111 => 0x35, // ESCAPE
        112 => 0x75, // FORWARD_DEL
        113 => mac::CONTROL,
        114 => mac::RIGHT_CONTROL,
        115 => mac::CAPS_LOCK,
        117 => mac::COMMAND,
        118 => mac::RIGHT_COMMAND,
        122 => 0x73, // MOVE_HOME
        123 => 0x77, // MOVE_END
        124 => 0x72, // INSERT
        // The Japanese keys of a keyboard that reports no scan code.
        211 => mac::INPUT_METHOD_TOGGLE, // ZENKAKU_HANKAKU
        212 => mac::JIS_EISU,            // EISU
        213 => mac::MUHENKAN,            // MUHENKAN
        214 => mac::HENKAN,              // HENKAN
        215 => mac::KATAKANA_HIRAGANA,   // KATAKANA_HIRAGANA
        218 => mac::JIS_KANA,            // KANA
        _ => return None,
    })
}

/// `KeyEvent.META_*` bits.
const META_SHIFT_ON: i32 = 0x1;
const META_ALT_ON: i32 = 0x2;
const META_CTRL_ON: i32 = 0x1000;
const META_META_ON: i32 = 0x1_0000;
const META_CAPS_LOCK_ON: i32 = 0x10_0000;

/// The `CGEventFlags` of the modifiers in an Android `KeyEvent.getMetaState()`: Alt is Option, Meta (the Windows or Super
/// key) is Command.
pub fn modifier_flags_from_meta_state(meta_state: i32) -> u64 {
    [
        (META_SHIFT_ON, flags::SHIFT),
        (META_ALT_ON, flags::OPTION),
        (META_CTRL_ON, flags::CONTROL),
        (META_META_ON, flags::COMMAND),
        (META_CAPS_LOCK_ON, flags::CAPS_LOCK),
    ]
    .into_iter()
    .filter(|(bit, _)| meta_state & bit != 0)
    .fold(0, |sum, (_, flag)| sum | flag)
}

/// The flag a modifier key code controls.
fn modifier_mask(key_code: u16) -> Option<u64> {
    match key_code {
        mac::SHIFT | mac::RIGHT_SHIFT => Some(flags::SHIFT),
        mac::CONTROL | mac::RIGHT_CONTROL => Some(flags::CONTROL),
        mac::OPTION | mac::RIGHT_OPTION => Some(flags::OPTION),
        mac::COMMAND | mac::RIGHT_COMMAND => Some(flags::COMMAND),
        mac::CAPS_LOCK => Some(flags::CAPS_LOCK),
        _ => None,
    }
}

/// One key event from the keyboard, as Android reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyInput {
    /// `KeyEvent.getScanCode()`, 0 when the device has none.
    pub scan_code: i32,
    /// `KeyEvent.getKeyCode()`.
    pub key_code: i32,
    /// `KeyEvent.getMetaState()`.
    pub meta_state: i32,
    pub is_down: bool,
    /// An auto-repeat (`KeyEvent.getRepeatCount() > 0`): Android repeats a held key itself.
    pub is_repeat: bool,
}

/// What DeskMelt itself does with a ⌃⌥⌘ chord on the stage (the Mac client's and the iPad's reserved shortcuts):
/// ⌃⌥⌘← and ⌃⌥⌘→ switch to the previous or the next open window, ⌃⌥⌘W stops viewing the window. Everything else with
/// ⌃⌥⌘ stays with the device, as `KeyForwardingPolicy.isReserved` says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StageShortcut {
    PreviousWindow,
    NextWindow,
    StopViewing,
}

/// The Mac key codes of the keys of the stage shortcuts (`kVK_LeftArrow`, `kVK_RightArrow`, `kVK_ANSI_W`).
const KEY_LEFT_ARROW: u16 = 0x7B;
const KEY_RIGHT_ARROW: u16 = 0x7C;
const KEY_W: u16 = 0x0D;

/// `KEY_GRAVE`: the grave accent, and the 半角/全角 key of a Japanese keyboard, which reports it with
/// `KEYCODE_ZENKAKU_HANKAKU` once Android's layout for the keyboard is a Japanese one.
const SCAN_GRAVE: i32 = 41;
const KEYCODE_ZENKAKU_HANKAKU: i32 = 211;

/// The code of a key event, from its scan code or, for a device that has none, its key code. `is_jis`: the keyboard is a
/// Japanese one, so the grave accent's position is 半角/全角.
fn mac_key_code(input: &KeyInput, is_jis: bool) -> Option<u16> {
    if input.scan_code > 0 {
        if input.scan_code == SCAN_GRAVE && (is_jis || input.key_code == KEYCODE_ZENKAKU_HANKAKU) {
            return Some(mac::INPUT_METHOD_TOGGLE);
        }
        mac_key_code_for_scan_code(input.scan_code)
    } else {
        mac_key_code_for_key_code(input.key_code)
    }
}

/// Whether only a Japanese keyboard has this key: ろ (89), the katakana and hiragana keys (90, 91, 93), 変換 (92), 無変換 (94),
/// ¥ (124) and 半角/全角 itself (85, `KEYCODE_ZENKAKU_HANKAKU`). 122 and 123 (Hangul and Hanja, where an Apple JIS keyboard has its
/// かな and 英数) are on Korean keyboards too, so they say nothing.
pub fn is_japanese_key(input: &KeyInput) -> bool {
    matches!(input.scan_code, 85 | 89..=94 | 124) || input.key_code == KEYCODE_ZENKAKU_HANKAKU
}

/// The keyboard type (40 ANSI, 42 JIS) that the character of a symbol key points to (`KeyEvent.getUnicodeChar(0)`, which
/// follows the layout Android has for the keyboard), or `None` for a key and a character that say nothing. The same positions
/// type other characters on the two layouts: `^` or `=` (scan code 13), `@` or `[` (26), `[` or `]` (27), `]` or `\` (43), `:`
/// or `'` (40). ISO is not told from ANSI this way (`DMInput/HIDKeyMap.keyboardType(forHIDUsage:character:)`).
pub fn keyboard_type_for_key(scan_code: i32, unicode_char: i32) -> Option<u32> {
    let (jis, ansi) = match scan_code {
        13 => ('^', '='),
        26 => ('@', '['),
        27 => ('[', ']'),
        43 => (']', '\\'),
        40 => (':', '\''),
        _ => return None,
    };
    let character = u32::try_from(unicode_char).ok().and_then(char::from_u32)?;
    if character == jis {
        Some(42)
    } else if character == ansi {
        Some(40)
    } else {
        None
    }
}

/// Whether a wire key code is a modifier key (Shift, Control, Option, Command, Caps Lock, Fn): such a key on its own says
/// nothing where a key to find is asked for.
pub fn is_modifier_wire_code(key_code: u16) -> bool {
    modifier_mask(key_code).is_some() || key_code == mac::FUNCTION
}

/// Which stage shortcut a key event is (down, up and the repeats of it all are: the caller acts on the first press and keeps
/// the others from reaching the remote window). `base_modifiers` are modifiers held by other means (the key palette's).
pub fn stage_shortcut(input: KeyInput, base_modifiers: u64) -> Option<StageShortcut> {
    let modifiers = modifier_flags_from_meta_state(input.meta_state) | base_modifiers;
    if !HardwareKeyboard::is_reserved(modifiers) {
        return None;
    }
    match mac_key_code(&input, false)? {
        KEY_LEFT_ARROW => Some(StageShortcut::PreviousWindow),
        KEY_RIGHT_ARROW => Some(StageShortcut::NextWindow),
        KEY_W => Some(StageShortcut::StopViewing),
        _ => None,
    }
}

/// A hardware keyboard's keys as input events. Keys sent as pressed are remembered, so that releases match.
#[derive(Debug, Default)]
pub struct HardwareKeyboard {
    pressed: HashSet<u16>,
    /// What each key was sent as when it went down, by scan code (or minus the key code where there is none): a key pressed
    /// before a Japanese key told the keyboard is Japanese is still released as what it was pressed as (the grave accent,
    /// not 半角/全角).
    sent_as: HashMap<i32, u16>,
    /// The user's key remapping for the server's platform (A-44, `key_remap`): applied to a key's wire code before anything
    /// else is decided about the key.
    remapper: KeyRemapper,
    /// The window types with the device's own input method: the rules of the keys that type rest, as on the other clients
    /// (a rule of A must not make Ctrl+A another shortcut either). A key that is down as a rule's key still goes on by it.
    typing_rules_rest: bool,
    /// The modifier keys sent as down (not Caps Lock, a toggle): `release_all` lets them go too (review aab214b..ccfcede,
    /// Codex R1).
    held_modifiers: BTreeSet<u16>,
    /// The modifier keys `release_all` let go of while they were still down: their own release is not sent again.
    released_modifiers: BTreeSet<u16>,
}

impl HardwareKeyboard {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether the rules of the keys that type rest (the window types with the device's own input method, A-43 / A-44).
    pub fn set_typing_rules_rest(&mut self, rest: bool) {
        self.typing_rules_rest = rest;
    }

    /// The key remapping rules to apply from now on (the platform of the server changed, or the user changed them): what is
    /// held stays as it was sent.
    pub fn set_remap_rules(&mut self, rules: &[KeyRemapRule]) {
        self.remapper.set_rules(rules);
    }

    /// ⌃⌥⌘ combinations are reserved for DeskMelt's own shortcuts (`KeyForwardingPolicy.isReserved`).
    fn is_reserved(modifiers: u64) -> bool {
        modifiers & flags::CONTROL != 0 && modifiers & flags::OPTION != 0 && modifiers & flags::COMMAND != 0
    }

    /// The key's wire code for a caller that decides what to do with the key itself (the local input method's ownership,
    /// `local_ime_keys`), as `handle_with` finds it. `is_jis`: the keyboard is a Japanese one (`ResolvedLayout::is_jis`, decided
    /// by the caller after the key was noted as evidence), so the grave accent's position is 半角/全角.
    pub fn wire_key_code(&mut self, input: &KeyInput, is_jis: bool) -> Option<u16> {
        let identity = if input.scan_code > 0 { input.scan_code } else { -input.key_code };
        // A release (and a repeat) is what the key was sent as, whatever has been found about the keyboard since.
        match self.sent_as.get(&identity) {
            Some(&sent) if !input.is_down || input.is_repeat => Some(sent),
            _ => mac_key_code(input, is_jis),
        }
    }

    /// `handle` for a keyboard that is not known to be a Japanese one.
    pub fn handle(&mut self, input: KeyInput, base_modifiers: u64) -> Option<Vec<InputEvent>> {
        self.handle_with(input, false, |_| base_modifiers)
    }

    /// What to send for the key event, or `None` when it stays with the device (no code for it, or a reserved
    /// combination). `base_modifiers` gets the key's code and returns the modifiers held by other means (the key palette's),
    /// put on the keys; it is asked once, after the key is known to be one that is sent.
    pub fn handle_with(
        &mut self,
        input: KeyInput,
        is_jis: bool,
        base_modifiers: impl FnOnce(u16) -> u64,
    ) -> Option<Vec<InputEvent>> {
        let identity = if input.scan_code > 0 { input.scan_code } else { -input.key_code };
        // A release (and a repeat) is what the key was sent as, whatever has been found about the keyboard since.
        let key_code = match self.sent_as.get(&identity) {
            Some(&sent) if !input.is_down || input.is_repeat => sent,
            _ => mac_key_code(&input, is_jis)?,
        };
        let base_modifiers = base_modifiers(key_code);
        let modifiers = modifier_flags_from_meta_state(input.meta_state);
        // Key remapping (A-44): a key with a rule is sent as its target; modifier keys and Caps Lock are never remapped, and
        // a new press with ⌃⌥⌘ held is DeskMelt's own shortcut (reserved) whatever the rules say.
        let is_new_reserved_press = input.is_down && !input.is_repeat && Self::is_reserved(modifiers | base_modifiers);
        let is_resting = self.typing_rules_rest && crate::local_ime_keys::is_typing_key(key_code) && !self.remapper.is_tracking(identity);
        if modifier_mask(key_code).is_none() && !is_new_reserved_press && !is_resting {
            let kind = if key_code == mac::INPUT_METHOD_TOGGLE { SourceKind::Tap } else { SourceKind::Held };
            match self.remapper.apply(identity, key_code, kind, input.is_down, input.is_repeat, modifiers | base_modifiers) {
                Remapped::Pass => {}
                Remapped::Suppress => return Some(Vec::new()),
                Remapped::Send(events) => return Some(events),
            }
        }
        if let Some(mask) = modifier_mask(key_code) {
            // Caps lock reports its new state; the other modifiers are down or up as the event says.
            let sent = if key_code == mac::CAPS_LOCK {
                modifiers
            } else if input.is_down {
                modifiers | mask
            } else {
                modifiers & !mask
            };
            if input.is_repeat {
                return Some(Vec::new());
            }
            if key_code != mac::CAPS_LOCK {
                if input.is_down {
                    self.held_modifiers.insert(key_code);
                    self.released_modifiers.remove(&key_code);
                } else {
                    self.held_modifiers.remove(&key_code);
                    if self.released_modifiers.remove(&key_code) {
                        return Some(Vec::new());
                    }
                }
            }
            return Some(vec![InputEvent::FlagsChanged { key_code, modifiers: sent | base_modifiers }]);
        }
        let with_base = modifiers | base_modifiers;
        if input.is_down {
            if Self::is_reserved(with_base) && !self.pressed.contains(&key_code) {
                return None;
            }
            // 半角/全角 is one toggle per press: the server drops a repeat, so none is sent.
            if key_code == mac::INPUT_METHOD_TOGGLE && input.is_repeat {
                return Some(Vec::new());
            }
            self.pressed.insert(key_code);
            self.sent_as.insert(identity, key_code);
            Some(vec![InputEvent::Key { key_code, is_down: true, is_repeat: input.is_repeat, modifiers: with_base }])
        } else if self.pressed.remove(&key_code) {
            self.sent_as.remove(&identity);
            Some(vec![InputEvent::Key { key_code, is_down: false, is_repeat: false, modifiers: with_base }])
        } else {
            None
        }
    }

    /// Releases every key held except the modifier keys.
    pub(crate) fn release_keys(&mut self) -> Vec<InputEvent> {
        self.sent_as.clear();
        let mut events = self.remapper.release_all();
        let mut codes: Vec<u16> = self.pressed.drain().collect();
        codes.sort_unstable();
        events.extend(codes.into_iter().map(|key_code| InputEvent::Key { key_code, is_down: false, is_repeat: false, modifiers: 0 }));
        events
    }

    /// Releases everything held, e.g. when the window stops getting keys while a key is down.
    pub fn release_all(&mut self) -> Vec<InputEvent> {
        let mut events = self.release_keys();
        // The modifier keys last, each with the modifiers still down after it, but never with its own flag, as in `handle`:
        // with the other key of its pair (both Shifts) held too, the server would take the flag for this key being down.
        let held: Vec<u16> = std::mem::take(&mut self.held_modifiers).into_iter().collect();
        for (index, &key_code) in held.iter().enumerate() {
            let modifiers = held[index + 1..].iter().filter_map(|&code| modifier_mask(code)).fold(0, |all, mask| all | mask);
            let own = modifier_mask(key_code).unwrap_or(0);
            events.push(InputEvent::FlagsChanged { key_code, modifiers: modifiers & !own });
            self.released_modifiers.insert(key_code);
        }
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::key_remap::KeyChord;

    fn key(scan_code: i32, meta_state: i32, is_down: bool) -> KeyInput {
        KeyInput { scan_code, key_code: 0, meta_state, is_down, is_repeat: false }
    }

    #[test]
    fn scan_codes_are_positions_and_jis_keys_have_their_own() {
        assert_eq!(mac_key_code_for_scan_code(30), Some(0x00)); // A
        assert_eq!(mac_key_code_for_scan_code(44), Some(0x06)); // Z
        assert_eq!(mac_key_code_for_scan_code(28), Some(0x24)); // Return
        assert_eq!(mac_key_code_for_scan_code(14), Some(0x33)); // Backspace
        assert_eq!(mac_key_code_for_scan_code(89), Some(0x5E)); // ろ
        assert_eq!(mac_key_code_for_scan_code(124), Some(0x5D)); // ¥
        assert_eq!(mac_key_code_for_scan_code(94), Some(mac::MUHENKAN)); // 無変換
        assert_eq!(mac_key_code_for_scan_code(92), Some(mac::HENKAN)); // 変換
        for scan_code in [90, 91, 93] {
            assert_eq!(mac_key_code_for_scan_code(scan_code), Some(mac::KATAKANA_HIRAGANA)); // KATAKANA, HIRAGANA, KATAKANAHIRAGANA
        }
        assert_eq!(mac_key_code_for_scan_code(85), Some(mac::INPUT_METHOD_TOGGLE)); // 半角/全角
        assert_eq!(mac_key_code_for_scan_code(122), Some(mac::JIS_KANA)); // HANGEUL = HID LANG1 = an Apple JIS keyboard's かな
        assert_eq!(mac_key_code_for_scan_code(123), Some(mac::JIS_EISU)); // HANJA = HID LANG2 = its 英数
        assert_eq!(mac_key_code_for_scan_code(41), Some(0x32)); // the grave accent, until the keyboard is known to be Japanese
        assert_eq!(mac_key_code_for_scan_code(0), None);
        assert_eq!(mac_key_code_for_scan_code(9999), None);
    }

    #[test]
    fn key_codes_serve_a_keyboard_without_scan_codes() {
        assert_eq!(mac_key_code_for_key_code(29), Some(0x00)); // KEYCODE_A
        assert_eq!(mac_key_code_for_key_code(54), Some(0x06)); // KEYCODE_Z
        assert_eq!(mac_key_code_for_key_code(7), Some(0x1D)); // KEYCODE_0
        assert_eq!(mac_key_code_for_key_code(8), Some(0x12)); // KEYCODE_1
        assert_eq!(mac_key_code_for_key_code(131), Some(0x7A)); // KEYCODE_F1
        assert_eq!(mac_key_code_for_key_code(24), None); // VOLUME_UP: the system's
    }

    #[test]
    fn the_japanese_keys_of_a_keyboard_without_scan_codes_go_by_key_code() {
        let by_key_code = |key_code: i32| mac_key_code_for_key_code(key_code);
        assert_eq!(by_key_code(211), Some(mac::INPUT_METHOD_TOGGLE)); // ZENKAKU_HANKAKU
        assert_eq!(by_key_code(212), Some(mac::JIS_EISU)); // EISU
        assert_eq!(by_key_code(213), Some(mac::MUHENKAN)); // MUHENKAN
        assert_eq!(by_key_code(214), Some(mac::HENKAN)); // HENKAN
        assert_eq!(by_key_code(215), Some(mac::KATAKANA_HIRAGANA)); // KATAKANA_HIRAGANA
        assert_eq!(by_key_code(218), Some(mac::JIS_KANA)); // KANA
        assert_eq!(by_key_code(204), None); // LANGUAGE_SWITCH (the Globe key) stays with the device
    }

    fn grave(is_down: bool, key_code: i32) -> KeyInput {
        KeyInput { scan_code: SCAN_GRAVE, key_code, meta_state: 0, is_down, is_repeat: false }
    }

    fn sent_code(events: Option<Vec<InputEvent>>) -> Option<u16> {
        match events?.first()? {
            InputEvent::Key { key_code, .. } => Some(*key_code),
            _ => None,
        }
    }

    #[test]
    fn the_grave_accent_position_is_half_width_full_width_on_a_japanese_keyboard() {
        // Android's own layout for the keyboard says so: the key comes with KEYCODE_ZENKAKU_HANKAKU (the first press, too).
        let mut keyboard = HardwareKeyboard::new();
        assert_eq!(sent_code(keyboard.handle_with(grave(true, KEYCODE_ZENKAKU_HANKAKU), false, |_| 0)), Some(mac::INPUT_METHOD_TOGGLE));
        // The layout that applies says the keyboard is a Japanese one (`ResolvedLayout::is_jis`).
        let mut keyboard = HardwareKeyboard::new();
        assert_eq!(sent_code(keyboard.handle_with(grave(true, 68), true, |_| 0)), Some(mac::INPUT_METHOD_TOGGLE));
        // Another keyboard: the grave accent.
        let mut keyboard = HardwareKeyboard::new();
        assert_eq!(sent_code(keyboard.handle_with(grave(true, 68), false, |_| 0)), Some(0x32));
        // A Japanese key does not change what is asked of the keyboard: the caller decides `is_jis` (an explicit ANSI or ISO
        // setting is not turned into JIS by a Japanese key, see `keyboard_identification::resolve`).
        let mut keyboard = HardwareKeyboard::new();
        keyboard.handle_with(key(92, 0, true), false, |_| 0);
        assert_eq!(sent_code(keyboard.handle_with(grave(true, 68), false, |_| 0)), Some(0x32));
    }

    #[test]
    fn a_key_is_released_as_what_it_was_pressed_as_even_if_the_keyboard_turns_out_to_be_japanese() {
        let mut keyboard = HardwareKeyboard::new();
        // The grave accent goes down while the keyboard is not yet known to be Japanese …
        assert_eq!(sent_code(keyboard.handle_with(grave(true, 68), false, |_| 0)), Some(0x32));
        // … 変換 settles it (the caller now says `is_jis`) …
        keyboard.handle_with(key(92, 0, true), true, |_| 0);
        // … and the grave accent's repeat and release are still the grave accent.
        let repeat = KeyInput { is_repeat: true, ..grave(true, 68) };
        assert_eq!(sent_code(keyboard.handle_with(repeat, true, |_| 0)), Some(0x32));
        assert_eq!(sent_code(keyboard.handle_with(grave(false, 68), true, |_| 0)), Some(0x32));
        // The next press is 半角/全角.
        assert_eq!(sent_code(keyboard.handle_with(grave(true, 68), true, |_| 0)), Some(mac::INPUT_METHOD_TOGGLE));
    }

    #[test]
    fn the_symbol_keys_tell_the_layout_by_their_characters() {
        for (scan_code, character, expected) in [
            (13, '^', 42), (13, '=', 40), (26, '@', 42), (26, '[', 40), (27, '[', 42), (27, ']', 40),
            (43, ']', 42), (43, '\\', 40), (40, ':', 42), (40, '\'', 40),
        ] {
            assert_eq!(keyboard_type_for_key(scan_code, character as i32), Some(expected), "{scan_code} {character}");
        }
        // Nothing else says anything: other keys, no character, a character of another layout.
        assert_eq!(keyboard_type_for_key(13, 0), None);
        assert_eq!(keyboard_type_for_key(13, -1), None);
        assert_eq!(keyboard_type_for_key(13, 'ß' as i32), None);
        assert_eq!(keyboard_type_for_key(39, ';' as i32), None);
        assert_eq!(keyboard_type_for_key(30, 'a' as i32), None);
    }

    #[test]
    fn modifier_keys_are_told_by_their_wire_codes() {
        for code in [mac::SHIFT, mac::RIGHT_SHIFT, mac::CONTROL, mac::OPTION, mac::COMMAND, mac::CAPS_LOCK, mac::FUNCTION] {
            assert!(is_modifier_wire_code(code), "{code:#x}");
        }
        assert!(!is_modifier_wire_code(0x06));
    }

    #[test]
    fn half_width_full_width_is_sent_once_per_press() {
        let mut keyboard = HardwareKeyboard::new();
        let key = KeyInput { scan_code: 85, key_code: 0, meta_state: 0, is_down: true, is_repeat: false };
        assert_eq!(sent_code(keyboard.handle(key, 0)), Some(mac::INPUT_METHOD_TOGGLE));
        // The repeats of a held key are consumed and send nothing.
        assert_eq!(keyboard.handle(KeyInput { is_repeat: true, ..key }, 0), Some(Vec::new()));
        assert_eq!(sent_code(keyboard.handle(KeyInput { is_down: false, ..key }, 0)), Some(mac::INPUT_METHOD_TOGGLE));
    }

    #[test]
    fn the_modifiers_the_bar_adds_are_asked_for_the_key_that_is_sent() {
        let mut keyboard = HardwareKeyboard::new();
        let mut asked = Vec::new();
        keyboard.handle_with(key(30, 0, true), false, |key_code| {
            asked.push(key_code);
            flags::SHIFT
        });
        assert_eq!(asked, [0x00]);
        // A key without a code is not asked about.
        let mut asked_for_unknown = false;
        assert_eq!(keyboard.handle_with(key(9999, 0, true), false, |_| { asked_for_unknown = true; 0 }), None);
        assert!(!asked_for_unknown);
    }

    #[test]
    fn the_stage_shortcuts_are_control_option_command_with_left_right_and_w() {
        let chord = 0x2 | 0x1000 | 0x1_0000; // Alt, Ctrl, Meta
        let at = |scan_code: i32, meta_state: i32| stage_shortcut(KeyInput { scan_code, key_code: 0, meta_state, is_down: true, is_repeat: false }, 0);
        assert_eq!(at(105, chord), Some(StageShortcut::PreviousWindow)); // KEY_LEFT
        assert_eq!(at(106, chord), Some(StageShortcut::NextWindow)); // KEY_RIGHT
        assert_eq!(at(17, chord), Some(StageShortcut::StopViewing)); // KEY_W
        // Another key, or a chord that is not all three modifiers, is not one.
        assert_eq!(at(30, chord), None);
        assert_eq!(at(105, 0x2 | 0x1000), None);
        assert_eq!(at(17, 0x1000), None);
        // The key palette's locked modifiers count as held.
        let input = KeyInput { scan_code: 105, key_code: 0, meta_state: 0x2 | 0x1_0000, is_down: true, is_repeat: false };
        assert_eq!(stage_shortcut(input, flags::CONTROL), Some(StageShortcut::PreviousWindow));
    }

    #[test]
    fn meta_state_becomes_event_flags() {
        assert_eq!(modifier_flags_from_meta_state(0), 0);
        assert_eq!(modifier_flags_from_meta_state(0x1 | 0x1000), flags::SHIFT | flags::CONTROL);
        assert_eq!(modifier_flags_from_meta_state(0x2 | 0x1_0000), flags::OPTION | flags::COMMAND);
        assert_eq!(modifier_flags_from_meta_state(0x10_0000), flags::CAPS_LOCK);
    }

    #[test]
    fn a_key_is_sent_down_and_up_with_the_modifiers_of_the_event() {
        let mut keyboard = HardwareKeyboard::new();
        let down = keyboard.handle(key(46, 0x1000, true), 0).expect("sent"); // Ctrl + C
        assert_eq!(down, vec![InputEvent::Key { key_code: 0x08, is_down: true, is_repeat: false, modifiers: flags::CONTROL }]);
        let up = keyboard.handle(key(46, 0x1000, false), 0).expect("sent");
        assert_eq!(up, vec![InputEvent::Key { key_code: 0x08, is_down: false, is_repeat: false, modifiers: flags::CONTROL }]);
    }

    #[test]
    fn a_modifier_key_sends_its_new_state() {
        let mut keyboard = HardwareKeyboard::new();
        // Shift goes down: the event's meta state may not have it yet.
        assert_eq!(
            keyboard.handle(key(42, 0, true), 0),
            Some(vec![InputEvent::FlagsChanged { key_code: mac::SHIFT, modifiers: flags::SHIFT }])
        );
        // And up: Control still held.
        assert_eq!(
            keyboard.handle(key(42, 0x1 | 0x1000, false), 0),
            Some(vec![InputEvent::FlagsChanged { key_code: mac::SHIFT, modifiers: flags::CONTROL }])
        );
    }

    #[test]
    fn repeats_keep_their_flag_and_unknown_keys_stay_with_the_device() {
        let mut keyboard = HardwareKeyboard::new();
        keyboard.handle(key(105, 0, true), 0);
        let repeat = keyboard.handle(KeyInput { is_repeat: true, ..key(105, 0, true) }, 0).expect("sent");
        assert_eq!(repeat, vec![InputEvent::Key { key_code: 0x7B, is_down: true, is_repeat: true, modifiers: 0 }]);
        assert_eq!(keyboard.handle(key(9999, 0, true), 0), None);
        // A release of a key that was not sent is not sent either.
        assert_eq!(keyboard.handle(key(30, 0, false), 0), None);
    }

    #[test]
    fn a_reserved_chord_stays_local_but_a_held_key_is_still_released() {
        let mut keyboard = HardwareKeyboard::new();
        let chord = 0x1000 | 0x2 | 0x1_0000;
        assert_eq!(keyboard.handle(key(30, chord, true), 0), None);
        // A pressed before the chord began: its release is sent.
        keyboard.handle(key(30, 0, true), 0);
        assert!(keyboard.handle(key(30, chord, false), 0).is_some());
    }

    #[test]
    fn the_keys_of_the_bar_modifiers_are_put_on_the_keys() {
        let mut keyboard = HardwareKeyboard::new();
        let sent = keyboard.handle(key(31, 0, true), flags::COMMAND).expect("sent");
        assert_eq!(sent, vec![InputEvent::Key { key_code: 0x01, is_down: true, is_repeat: false, modifiers: flags::COMMAND }]);
    }

    #[test]
    fn release_all_lets_go_of_what_is_held() {
        let mut keyboard = HardwareKeyboard::new();
        keyboard.handle(key(30, 0, true), 0);
        keyboard.handle(key(31, 0, true), 0);
        let released = keyboard.release_all();
        assert_eq!(released.len(), 2);
        assert!(released.iter().all(|event| matches!(event, InputEvent::Key { is_down: false, .. })));
        assert!(keyboard.release_all().is_empty());
    }

    #[test]
    fn release_all_lets_go_of_the_modifier_keys_held_once() {
        let mut keyboard = HardwareKeyboard::new();
        // Left Shift (scan 42) and left Ctrl (scan 29) down, then a letter.
        keyboard.handle(key(42, 0x41, true), 0);
        keyboard.handle(key(29, 0x41 | 0x3000, true), 0);
        keyboard.handle(key(30, 0x41 | 0x3000, true), 0);
        let released = keyboard.release_all();
        assert_eq!(
            released,
            vec![
                InputEvent::Key { key_code: 0x00, is_down: false, is_repeat: false, modifiers: 0 },
                InputEvent::FlagsChanged { key_code: mac::SHIFT, modifiers: flags::CONTROL },
                InputEvent::FlagsChanged { key_code: mac::CONTROL, modifiers: 0 },
            ]
        );
        assert!(keyboard.release_all().is_empty());
        // Their own releases come later: nothing more is sent, but they stay the keyboard's.
        assert_eq!(keyboard.handle(key(42, 0x3000, false), 0), Some(Vec::new()));
        assert_eq!(keyboard.handle(key(29, 0, false), 0), Some(Vec::new()));
        // A new press and its release are sent as usual.
        assert_eq!(keyboard.handle(key(42, 0x41, true), 0), Some(vec![InputEvent::FlagsChanged { key_code: mac::SHIFT, modifiers: flags::SHIFT }]));
        assert_eq!(keyboard.handle(key(42, 0, false), 0), Some(vec![InputEvent::FlagsChanged { key_code: mac::SHIFT, modifiers: 0 }]));
        // Caps Lock is a toggle, not a held key.
        keyboard.handle(key(58, 0x10_0000, true), 0);
        assert!(keyboard.release_all().is_empty());
    }

    #[test]
    fn release_all_lets_go_of_both_keys_of_a_pair() {
        let mut keyboard = HardwareKeyboard::new();
        // Left Shift (scan 42), right Shift (scan 54) and left Ctrl (scan 29).
        keyboard.handle(key(42, 0x41, true), 0);
        keyboard.handle(key(54, 0xC1, true), 0);
        keyboard.handle(key(29, 0xC1 | 0x3000, true), 0);
        let released = keyboard.release_all();
        let codes: Vec<u16> = released.iter().map(|event| match event {
            InputEvent::FlagsChanged { key_code, modifiers } => {
                assert_eq!(dm_core::modifier_flags::is_down(*key_code, *modifiers), Some(false), "{key_code:#x}");
                *key_code
            }
            other => panic!("{other:?}"),
        }).collect();
        assert_eq!(codes, [mac::SHIFT, mac::CONTROL, mac::RIGHT_SHIFT]);
    }

    #[test]
    fn a_device_without_scan_codes_uses_the_key_code() {
        let mut keyboard = HardwareKeyboard::new();
        let input = KeyInput { scan_code: 0, key_code: 29, meta_state: 0, is_down: true, is_repeat: false };
        assert_eq!(
            keyboard.handle(input, 0),
            Some(vec![InputEvent::Key { key_code: 0x00, is_down: true, is_repeat: false, modifiers: 0 }])
        );
    }

    fn remapped_keyboard(rules: &[(u16, u16, u64)]) -> HardwareKeyboard {
        let mut keyboard = HardwareKeyboard::new();
        let rules: Vec<KeyRemapRule> =
            rules.iter().map(|&(from, to, modifiers)| KeyRemapRule { from, to: KeyChord { key_code: to, modifiers } }).collect();
        keyboard.set_remap_rules(&rules);
        keyboard
    }

    fn key_input(scan_code: i32, meta_state: i32, is_down: bool, is_repeat: bool) -> KeyInput {
        KeyInput { scan_code, key_code: 0, meta_state, is_down, is_repeat }
    }

    fn sent(events: Option<Vec<InputEvent>>) -> Vec<(u16, bool, bool, u64)> {
        events
            .unwrap_or_default()
            .into_iter()
            .map(|event| match event {
                InputEvent::Key { key_code, is_down, is_repeat, modifiers } => (key_code, is_down, is_repeat, modifiers),
                other => panic!("not a key: {other:?}"),
            })
            .collect()
    }

    #[test]
    fn a_remapped_key_is_sent_as_its_target_until_it_is_let_go() {
        // 無変換 (scan 94, wire code 0x101) becomes 英数 (0x66).
        let mut keyboard = remapped_keyboard(&[(0x101, 0x66, 0)]);
        assert_eq!(sent(keyboard.handle_with(key_input(94, 0, true, false), true, |_| 0)), vec![(0x66, true, false, 0)]);
        assert_eq!(sent(keyboard.handle_with(key_input(94, 0, true, true), true, |_| 0)), vec![(0x66, true, true, 0)]);
        assert_eq!(sent(keyboard.handle_with(key_input(94, 0, false, false), true, |_| 0)), vec![(0x66, false, false, 0)]);
        // Other keys are as before.
        assert_eq!(sent(keyboard.handle_with(key_input(30, 0, true, false), true, |_| 0)), vec![(0x00, true, false, 0)]);
    }

    #[test]
    fn a_chord_as_the_target_keeps_the_physical_modifiers_and_adds_its_own() {
        // F13-ish: the key at scan 183 (wire 0x69) becomes ⌘←.
        let mut keyboard = remapped_keyboard(&[(0x69, 0x7B, flags::COMMAND)]);
        let events = sent(keyboard.handle_with(key_input(183, 0x1, true, false), false, |_| 0));
        assert_eq!(events, vec![(0x7B, true, false, flags::SHIFT | flags::COMMAND)]);
        assert_eq!(sent(keyboard.handle_with(key_input(183, 0, false, false), false, |_| 0)), vec![(0x7B, false, false, flags::SHIFT | flags::COMMAND)]);
    }

    #[test]
    fn 半角全角_is_a_tap_source_and_the_modifier_keys_are_never_remapped() {
        let mut keyboard = remapped_keyboard(&[(mac::INPUT_METHOD_TOGGLE, 0x69, 0)]);
        // Scan 85 is 半角/全角 on any keyboard.
        let down = sent(keyboard.handle_with(key_input(85, 0, true, false), false, |_| 0));
        assert_eq!(down, vec![(0x69, true, false, 0), (0x69, false, false, 0)], "one press and release");
        assert!(sent(keyboard.handle_with(key_input(85, 0, false, false), false, |_| 0)).is_empty());
        // A rule for Shift (wire 0x38) was dropped when the rules were read, and a key down is a flags change as before.
        let mut keyboard = remapped_keyboard(&[(0x38, 0x00, 0)]);
        let events = keyboard.handle_with(key_input(42, 0x1, true, false), false, |_| 0).unwrap();
        assert!(matches!(events.as_slice(), [InputEvent::FlagsChanged { .. }]), "{events:?}");
    }

    #[test]
    fn a_new_press_with_the_reserved_modifiers_is_not_remapped() {
        let mut keyboard = remapped_keyboard(&[(0x7B, 0x00, 0)]);
        let reserved = 0x1000 | 0x2 | 0x1_0000; // Ctrl + Alt + Meta
        assert_eq!(keyboard.handle_with(key_input(105, reserved, true, false), false, |_| 0), None);
        // Without them the left arrow (scan 105) is the rule's A.
        assert_eq!(sent(keyboard.handle_with(key_input(105, 0, true, false), false, |_| 0)), vec![(0x00, true, false, 0)]);
    }

    #[test]
    fn release_all_lets_go_of_what_the_rules_hold_and_what_was_pressed() {
        let mut keyboard = remapped_keyboard(&[(0x101, 0x66, 0)]);
        keyboard.handle_with(key_input(94, 0, true, false), true, |_| 0);
        keyboard.handle_with(key_input(30, 0, true, false), true, |_| 0);
        let events = sent(Some(keyboard.release_all()));
        assert_eq!(events, vec![(0x66, false, false, 0), (0x00, false, false, 0)]);
    }
}

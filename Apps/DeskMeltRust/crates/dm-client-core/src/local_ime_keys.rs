//! Who gets a hardware key while a window types with the device's own input method (G-65, the "local input method" of the
//! Mac and Windows clients brought to Android and iPad): the device's input method (`Ime`), which composes text that
//! goes to the server as `InputEvent::Text`, or the remote window (`Remote`), which gets the key as a Mac key code.
//!
//! The rules are those of the Mac client (`LocalInputMethod.takesKeyForLocalInput`) and the Windows client
//! (`KeyRouter::local_input_takes`), and the same table is in Swift (`DMInput/LocalIMEKeyOwnership.swift`):
//! - ⌘ or ⌃ held: the remote window, as a shortcut (⌥ is not one: it types symbols and accents on the device). The
//!   exception is Space: ⌃Space and ⌘Space switch the device's input source (Gboard's language, iPadOS's input source), so
//!   the device keeps them.
//! - The input method keys (かな, 英数, 変換, 無変換, 半角/全角, カタカナひらがな) and Caps Lock are the device's input method's:
//!   it has its own use for them (Gboard switches Japanese and English with 半角/全角, converts with 変換 and 無変換).
//! - Return, Tab, Delete, Escape, the cursor and editing keys and F1…F20 are the remote window's, except while text is
//!   being composed: then the input method needs them (Return commits, the arrows choose a candidate).
//! - Every other key types, so it is the input method's.
//!
//! A release or an auto-repeat follows the owner of the press, whatever has changed since (a key held across the
//! composition's end still reaches whoever got its press).

use std::collections::HashMap;

use dm_core::keymap::{flags, mac};

use crate::keys::REMOTE_KEY_CODES;

/// Who gets a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyOwner {
    /// The device's input method (or the system).
    Ime,
    /// The remote window, as a key event.
    Remote,
}

/// The Mac key code of Space.
const KEY_SPACE: u16 = 0x31;

/// Whether `key_code` is a key of the input method (not of the remote window's editing): the kana and eisu keys of a Mac
/// keyboard, the wire codes 0x100–0x103 of a PC keyboard's 変換, 無変換, 半角/全角 and カタカナひらがな, and Caps Lock.
fn is_input_method_key(key_code: u16) -> bool {
    matches!(
        key_code,
        mac::JIS_EISU | mac::JIS_KANA | mac::HENKAN | mac::MUHENKAN | mac::INPUT_METHOD_TOGGLE | mac::KATAKANA_HIRAGANA | mac::CAPS_LOCK
    )
}

/// Whether a key types something (a letter, a digit, punctuation, Space) rather than being an input method key, Caps Lock or
/// one of the editing keys: the keys the device's input method must keep, whatever a key remapping rule says.
pub fn is_typing_key(key_code: u16) -> bool {
    !is_input_method_key(key_code) && !REMOTE_KEY_CODES.contains(&key_code)
}

/// Where the rules of the clients differ, for reasons of their systems (`LocalIMEKeyRule` in DMInput, G-75 2-4):
/// `Mobile` (iPad, iPhone, Android) keeps ⌘Space and ⌃Space for the device's input source switch; `Mac` (the Mac client)
/// sends every ⌘ or ⌃ chord; `Windows` (the Windows client) counts ⌥ (Alt) as a shortcut modifier too, because Alt types
/// nothing on Windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    Mobile,
    Mac,
    Windows,
}

impl Rule {
    fn shortcut_modifiers(self) -> u64 {
        let chord = flags::COMMAND | flags::CONTROL;
        if self == Self::Windows { chord | flags::OPTION } else { chord }
    }
}

/// Who gets the press of a key on the iPad, iPhone and Android ([`Rule::Mobile`]). `key_code`: the key's wire code (`None`:
/// the Mac has no code for it, a key the input method can still use, such as a letter of an unusual layout). `modifiers`:
/// `CGEventFlags` held with it. `is_composing`: the input method is composing text.
pub fn owner_of_press(key_code: Option<u16>, modifiers: u64, is_composing: bool) -> KeyOwner {
    owner_of_press_with(Rule::Mobile, key_code, modifiers, is_composing)
}

// parity: P-local-ime
/// Who gets the press of a key under a client's rule. `LocalIMEKeyOwner.ownerOfPress` (DMInput) is the same; both pass
/// `Packages/DeskMeltKit/Tests/Fixtures/input/local-ime-ownership.json`.
pub fn owner_of_press_with(rule: Rule, key_code: Option<u16>, modifiers: u64, is_composing: bool) -> KeyOwner {
    if modifiers & rule.shortcut_modifiers() != 0 {
        return if rule == Rule::Mobile && key_code == Some(KEY_SPACE) { KeyOwner::Ime } else { KeyOwner::Remote };
    }
    let Some(key_code) = key_code else { return KeyOwner::Ime };
    if is_input_method_key(key_code) {
        return KeyOwner::Ime;
    }
    if !is_composing && REMOTE_KEY_CODES.contains(&key_code) {
        return KeyOwner::Remote;
    }
    KeyOwner::Ime
}

/// One event of a hardware key, as the ownership is decided from it.
#[derive(Clone, Copy, Debug)]
pub struct KeyEventFacts {
    /// Tells a key from another (the scan code, or minus the key code where there is none).
    pub identity: i32,
    /// The key's wire code (`None`: the Mac has no code for it).
    pub key_code: Option<u16>,
    /// `CGEventFlags` held with it.
    pub modifiers: u64,
    pub is_down: bool,
    pub is_repeat: bool,
}

/// The owners of the keys that are down, so that a release and a repeat go where the press went.
#[derive(Debug, Default)]
pub struct KeyOwnership {
    held: HashMap<i32, KeyOwner>,
}

impl KeyOwnership {
    pub fn new() -> Self {
        Self::default()
    }

    /// Who gets the event of a key. `identity` tells a key from another (the scan code, or minus the key code where there is
    /// none). The press is decided by [`owner_of_press`]; its repeats and release go to the same owner.
    ///
    /// `forces_remote`: the key has a key remapping rule and is not a typing key (`is_typing_key`): the remote window gets it
    /// (remapped) even where the input method would have taken it (an input method key made a shortcut of its own).
    pub fn owner(&mut self, key: KeyEventFacts, is_composing: bool, forces_remote: bool) -> KeyOwner {
        let KeyEventFacts { identity, key_code, modifiers, is_down, is_repeat } = key;
        let decide = || if forces_remote { KeyOwner::Remote } else { owner_of_press(key_code, modifiers, is_composing) };
        if !is_down {
            return self.held.remove(&identity).unwrap_or_else(decide);
        }
        if let Some(owner) = self.held.get(&identity).filter(|_| is_repeat) {
            return *owner;
        }
        let owner = decide();
        self.held.insert(identity, owner);
        owner
    }

    /// Forgets the keys held (the window stops getting keys).
    pub fn release_all(&mut self) {
        self.held.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cases of `Tests/Fixtures/input/local-ime-ownership.json`, run by the Swift `LocalIMEOwnershipFixtureTests` too.
    #[test]
    fn shared_cases() {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/input/local-ime-ownership.json");
        let fixture: serde_json::Value = serde_json::from_str(text).unwrap();
        for case in fixture["typingKeys"].as_array().unwrap() {
            let key_code = case["keyCode"].as_u64().unwrap() as u16;
            assert_eq!(is_typing_key(key_code), case["isTyping"].as_bool().unwrap(), "{}", case["key"]);
        }
        let cases = fixture["cases"].as_array().unwrap();
        assert!(cases.len() > 200);
        for case in cases {
            let key_code = Some(case["keyCode"].as_u64().unwrap() as u16);
            let modifiers = case["modifiers"].as_u64().unwrap();
            let composing = case["isComposing"].as_bool().unwrap();
            for (rule, column) in [(Rule::Mobile, "mobile"), (Rule::Mac, "mac"), (Rule::Windows, "windows")] {
                let owner = match owner_of_press_with(rule, key_code, modifiers, composing) {
                    KeyOwner::Ime => "ime",
                    KeyOwner::Remote => "remote",
                };
                assert_eq!(owner, case[column].as_str().unwrap(), "{column} {} {} composing={composing}", case["key"], case["modifierNames"]);
            }
        }
    }

    const LETTER_A: Option<u16> = Some(0x00);
    const RETURN: Option<u16> = Some(0x24);
    const LEFT_ARROW: Option<u16> = Some(0x7B);
    const F5: Option<u16> = Some(0x60);

    #[test]
    fn letters_type_through_the_input_method() {
        assert_eq!(owner_of_press(LETTER_A, 0, false), KeyOwner::Ime);
        assert_eq!(owner_of_press(LETTER_A, flags::SHIFT, false), KeyOwner::Ime);
        assert_eq!(owner_of_press(Some(0x31), 0, false), KeyOwner::Ime, "Space types");
    }

    #[test]
    fn command_or_control_chords_are_shortcuts_for_the_remote_window() {
        assert_eq!(owner_of_press(LETTER_A, flags::COMMAND, false), KeyOwner::Remote);
        assert_eq!(owner_of_press(LETTER_A, flags::CONTROL, false), KeyOwner::Remote);
        assert_eq!(owner_of_press(LETTER_A, flags::COMMAND | flags::SHIFT, false), KeyOwner::Remote);
        // Even while composing: a shortcut is not text.
        assert_eq!(owner_of_press(LETTER_A, flags::COMMAND, true), KeyOwner::Remote);
        // A key the Mac has no code for is still a shortcut with ⌘.
        assert_eq!(owner_of_press(None, flags::COMMAND, false), KeyOwner::Remote);
    }

    #[test]
    fn option_chords_type_symbols_on_the_device() {
        assert_eq!(owner_of_press(LETTER_A, flags::OPTION, false), KeyOwner::Ime);
        assert_eq!(owner_of_press(LETTER_A, flags::OPTION | flags::SHIFT, false), KeyOwner::Ime);
    }

    #[test]
    fn space_with_command_or_control_switches_the_devices_input_source() {
        assert_eq!(owner_of_press(Some(0x31), flags::CONTROL, false), KeyOwner::Ime);
        assert_eq!(owner_of_press(Some(0x31), flags::COMMAND, false), KeyOwner::Ime);
        assert_eq!(owner_of_press(Some(0x31), flags::COMMAND | flags::SHIFT, false), KeyOwner::Ime);
    }

    #[test]
    fn input_method_keys_and_caps_lock_stay_with_the_device() {
        for key in [mac::JIS_EISU, mac::JIS_KANA, mac::HENKAN, mac::MUHENKAN, mac::INPUT_METHOD_TOGGLE, mac::KATAKANA_HIRAGANA, mac::CAPS_LOCK] {
            assert_eq!(owner_of_press(Some(key), 0, false), KeyOwner::Ime, "{key:#x}");
            assert_eq!(owner_of_press(Some(key), 0, true), KeyOwner::Ime, "{key:#x} while composing");
        }
    }

    #[test]
    fn editing_and_function_keys_belong_to_the_remote_window_unless_composing() {
        for key in [RETURN, LEFT_ARROW, F5, Some(0x30), Some(0x33), Some(0x35), Some(0x75), Some(0x73), Some(0x79)] {
            assert_eq!(owner_of_press(key, 0, false), KeyOwner::Remote, "{key:?}");
            assert_eq!(owner_of_press(key, 0, true), KeyOwner::Ime, "{key:?} while composing");
        }
        // With Shift the arrows still select in the remote window.
        assert_eq!(owner_of_press(LEFT_ARROW, flags::SHIFT, false), KeyOwner::Remote);
    }

    #[test]
    fn a_key_without_a_code_is_the_input_methods() {
        assert_eq!(owner_of_press(None, 0, false), KeyOwner::Ime);
    }

    #[test]
    fn a_release_and_the_repeats_follow_the_press() {
        let mut keys = KeyOwnership::new();
        // The press of Return goes to the remote window; composing starts meanwhile: the release still goes there.
        assert_eq!(keys.owner(KeyEventFacts { identity: 28, key_code: RETURN, modifiers: 0, is_down: true, is_repeat: false }, false, false), KeyOwner::Remote);
        assert_eq!(keys.owner(KeyEventFacts { identity: 28, key_code: RETURN, modifiers: 0, is_down: true, is_repeat: true }, true, false), KeyOwner::Remote);
        assert_eq!(keys.owner(KeyEventFacts { identity: 28, key_code: RETURN, modifiers: 0, is_down: false, is_repeat: false }, true, false), KeyOwner::Remote);
        // And the other way round: pressed while composing, released after the composition ended.
        assert_eq!(keys.owner(KeyEventFacts { identity: 28, key_code: RETURN, modifiers: 0, is_down: true, is_repeat: false }, true, false), KeyOwner::Ime);
        assert_eq!(keys.owner(KeyEventFacts { identity: 28, key_code: RETURN, modifiers: 0, is_down: false, is_repeat: false }, false, false), KeyOwner::Ime);
    }

    #[test]
    fn the_modifier_let_go_first_does_not_change_where_the_key_goes() {
        let mut keys = KeyOwnership::new();
        assert_eq!(keys.owner(KeyEventFacts { identity: 47, key_code: Some(0x09), modifiers: flags::COMMAND, is_down: true, is_repeat: false }, false, false), KeyOwner::Remote);
        // ⌘ is released before V: the release of V carries no ⌘ any more.
        assert_eq!(keys.owner(KeyEventFacts { identity: 47, key_code: Some(0x09), modifiers: 0, is_down: false, is_repeat: false }, false, false), KeyOwner::Remote);
    }

    #[test]
    fn a_release_without_a_press_is_decided_as_a_press_would() {
        let mut keys = KeyOwnership::new();
        assert_eq!(keys.owner(KeyEventFacts { identity: 30, key_code: LETTER_A, modifiers: 0, is_down: false, is_repeat: false }, false, false), KeyOwner::Ime);
        assert_eq!(keys.owner(KeyEventFacts { identity: 28, key_code: RETURN, modifiers: 0, is_down: false, is_repeat: false }, false, false), KeyOwner::Remote);
    }

    #[test]
    fn a_new_press_of_a_key_that_is_up_is_decided_again() {
        let mut keys = KeyOwnership::new();
        assert_eq!(keys.owner(KeyEventFacts { identity: 28, key_code: RETURN, modifiers: 0, is_down: true, is_repeat: false }, true, false), KeyOwner::Ime);
        assert_eq!(keys.owner(KeyEventFacts { identity: 28, key_code: RETURN, modifiers: 0, is_down: false, is_repeat: false }, true, false), KeyOwner::Ime);
        assert_eq!(keys.owner(KeyEventFacts { identity: 28, key_code: RETURN, modifiers: 0, is_down: true, is_repeat: false }, false, false), KeyOwner::Remote);
    }

    #[test]
    fn release_all_forgets_the_keys_held() {
        let mut keys = KeyOwnership::new();
        keys.owner(KeyEventFacts { identity: 28, key_code: RETURN, modifiers: 0, is_down: true, is_repeat: false }, false, false);
        keys.release_all();
        assert_eq!(keys.owner(KeyEventFacts { identity: 28, key_code: RETURN, modifiers: 0, is_down: false, is_repeat: false }, true, false), KeyOwner::Ime, "decided afresh while composing");
    }
}

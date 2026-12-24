//! "Identify Keyboard" (G-69): like the Keyboard Setup Assistant of macOS, the user presses the key next to a Shift key and the
//! keys tell what layout the hardware keyboard has. A port of `DMInput/KeyboardIdentification.swift`; both pass
//! `Packages/DeskMeltKit/Tests/Fixtures/keyboard-identification/{scenarios,resolve}.json`.
//!
//! 1. The key immediately to the right of the left Shift key: only an ISO keyboard has one there (`0x0A`) → ISO. Z → go on.
//! 2. The key immediately to the left of the right Shift key: `ろ` (`0x5E`) on a JIS keyboard, `/` (`0x2C`) on an ANSI one.
//!
//! The key codes are the wire codes (`kVK_*`, physical positions), so the layout the OS believes in does not matter.

use crate::hardware_keys::{is_japanese_key, is_modifier_wire_code, keyboard_type_for_key, KeyInput};
use crate::keys::KeyboardLayout;

/// `kVK_ISO_Section`: the extra key of an ISO keyboard (scan code 86, HID 0x64).
const ISO_KEY: u16 = 0x0A;
/// `kVK_ANSI_Z`.
const KEY_Z: u16 = 0x06;
/// `kVK_JIS_Underscore`: `ろ` (scan code 89, HID 0x87).
const RO_KEY: u16 = 0x5E;
/// `kVK_ANSI_Slash`.
const SLASH_KEY: u16 = 0x2C;

/// Keyboard types a client may report (`LMGetKbdType()`: 40 ANSI, 41 ISO, 42 JIS).
const KNOWN_TYPES: std::ops::RangeInclusive<u32> = 40..=42;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Waiting for the key to the right of the left Shift key.
    RightOfLeftShift,
    /// Waiting for the key to the left of the right Shift key.
    LeftOfRightShift,
    /// Done: the keyboard type (40 ANSI, 41 ISO, 42 JIS).
    Finished(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Right so far: the next key is asked for.
    Next,
    /// The keyboard type is known (40 ANSI, 41 ISO, 42 JIS).
    Identified(u32),
    /// Not the key that was asked for.
    WrongKey,
    /// Nothing happens: a modifier key on its own (people look for the Shift key first), or a key after the result.
    Ignored,
}

// parity: P-keyboard-identification
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyboardIdentification {
    step: Step,
}

impl Default for KeyboardIdentification {
    fn default() -> Self {
        Self { step: Step::RightOfLeftShift }
    }
}

impl KeyboardIdentification {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn step(&self) -> Step {
        self.step
    }

    /// The press of a key, as its wire code.
    pub fn press(&mut self, key_code: u16) -> Outcome {
        if is_modifier_wire_code(key_code) {
            return Outcome::Ignored;
        }
        match self.step {
            Step::Finished(_) => Outcome::Ignored,
            Step::RightOfLeftShift => match key_code {
                ISO_KEY => self.finish(41),
                KEY_Z => {
                    self.step = Step::LeftOfRightShift;
                    Outcome::Next
                }
                _ => Outcome::WrongKey,
            },
            Step::LeftOfRightShift => match key_code {
                RO_KEY => self.finish(42),
                SLASH_KEY => self.finish(40),
                _ => Outcome::WrongKey, // the ISO key too: the first step has passed it by
            },
        }
    }

    pub fn reset(&mut self) {
        self.step = Step::RightOfLeftShift;
    }

    fn finish(&mut self, keyboard_type: u32) -> Outcome {
        self.step = Step::Finished(keyboard_type);
        Outcome::Identified(keyboard_type)
    }
}

/// What "Identify Keyboard" found for a keyboard, as saved (`keyboardIdentifications` in the settings): its layout, or that the
/// user skipped it (then the first keys decide, as before the keyboard was asked about).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum KeyboardIdentificationResult {
    Jis,
    Ansi,
    Iso,
    Skipped,
}

impl KeyboardIdentificationResult {
    /// The keyboard type (40 ANSI, 41 ISO, 42 JIS) of the result; `None` for a keyboard that was skipped.
    pub fn keyboard_type(self) -> Option<u32> {
        match self {
            Self::Ansi => Some(40),
            Self::Iso => Some(41),
            Self::Jis => Some(42),
            Self::Skipped => None,
        }
    }

    /// The result for a keyboard type that "Identify Keyboard" found.
    pub fn from_keyboard_type(keyboard_type: u32) -> Option<Self> {
        match keyboard_type {
            40 => Some(Self::Ansi),
            41 => Some(Self::Iso),
            42 => Some(Self::Jis),
            _ => None,
        }
    }
}

/// What a keyboard has shown while it was used: a runtime state, never stored. Kept per keyboard where the platform can tell
/// the keyboards apart (Android), once on iPad.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyboardEvidence {
    /// A key only a Japanese keyboard has was pressed (never the keys of the identification screen).
    pub japanese_key_seen: bool,
    /// The layout (40 ANSI, 42 JIS) the characters of the first symbol keys point to, from the OS's idea of the keyboard.
    pub inferred_type: Option<u32>,
}

impl KeyboardEvidence {
    /// Notes a key event: only a press counts. `unicode_char` is what the key types without modifiers
    /// (`KeyEvent.getUnicodeChar(0)`, which follows the layout Android has for the keyboard), 0 when unknown.
    pub fn note(&mut self, input: &KeyInput, unicode_char: i32) {
        if !input.is_down {
            return;
        }
        if is_japanese_key(input) {
            self.japanese_key_seen = true;
        } else if let Some(keyboard_type) = keyboard_type_for_key(input.scan_code, unicode_char) {
            self.inferred_type = Some(keyboard_type);
        }
    }
}

/// The layout that applies now: the keyboard type for the server and whether the keyboard is a Japanese one (the position of the
/// grave accent is 半角/全角 then). The type sent, the key code translation and the local input method's ownership of keys all
/// ask this one decision.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ResolvedLayout {
    /// 40 ANSI, 41 ISO, 42 JIS; `None` to type with the server's own keyboard.
    pub keyboard_type: Option<u32>,
    pub is_jis: bool,
}

/// The layout that applies: the setting if the user chose one, else a key only a Japanese keyboard has, else the result of
/// "Identify Keyboard" (`identified`: 40, 41 or 42), else what the first symbol keys pointed to. A guess alone says the type,
/// not that the keyboard is a Japanese one (a Japanese input method with an ANSI keyboard would turn the grave accent into
/// 半角/全角).
pub fn resolve(layout: KeyboardLayout, identified: Option<u32>, evidence: &KeyboardEvidence) -> ResolvedLayout {
    if layout != KeyboardLayout::Automatic {
        return ResolvedLayout { keyboard_type: layout.keyboard_type(), is_jis: layout == KeyboardLayout::Jis };
    }
    if evidence.japanese_key_seen {
        return ResolvedLayout { keyboard_type: Some(42), is_jis: true };
    }
    if let Some(identified) = identified.filter(|value| KNOWN_TYPES.contains(value)) {
        return ResolvedLayout { keyboard_type: Some(identified), is_jis: identified == 42 };
    }
    if let Some(inferred) = evidence.inferred_type.filter(|value| KNOWN_TYPES.contains(value)) {
        return ResolvedLayout { keyboard_type: Some(inferred), is_jis: false };
    }
    ResolvedLayout::default()
}

/// The layout the Windows client works with (W-89 and the Windows "Identify Keyboard"): the setting if the user chose one, else
/// a key only a Japanese keyboard has (`japanese_key_seen`), else what "Identify Keyboard" found for this PC's keyboard
/// (`identified`; a keyboard that was skipped says nothing), else what Windows says (`windows_says_japanese`: `GetKeyboardType`
/// answers 7). Windows answers 4 for a USB keyboard whose driver does not say it is Japanese, so the keys and the user have the
/// last word, as on the iPad and Android (`resolve`). No guess from the first symbol keys is added: Windows' answer is
/// the fallback. The type is told in the hello and again (`HostConnection::note_keyboard_type`) when a key settles it; the
/// key translation (the grave accent is 半角/全角 on a Japanese keyboard) asks `is_jis`.
pub fn windows_layout(
    layout: KeyboardLayout,
    windows_says_japanese: bool,
    japanese_key_seen: bool,
    identified: Option<KeyboardIdentificationResult>,
) -> ResolvedLayout {
    let from_windows = if windows_says_japanese { 42 } else { 40 };
    let identified = identified.and_then(KeyboardIdentificationResult::keyboard_type).unwrap_or(from_windows);
    let evidence = KeyboardEvidence { japanese_key_seen, inferred_type: None };
    resolve(layout, Some(identified), &evidence)
}

/// The keyboard type the Windows client tells a Mac server (`windows_layout`).
pub fn windows_keyboard_type(
    layout: KeyboardLayout,
    windows_says_japanese: bool,
    japanese_key_seen: bool,
    identified: Option<KeyboardIdentificationResult>,
) -> u32 {
    windows_layout(layout, windows_says_japanese, japanese_key_seen, identified).keyboard_type.unwrap_or(40)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn the_windows_client_follows_the_setting_then_the_keys_then_windows() {
        use KeyboardLayout::{Ansi, Automatic, Iso, Jis};
        // Windows says ANSI (4), as on a PC whose USB keyboard does not say it is Japanese: a Japanese-only key settles JIS.
        assert_eq!(windows_keyboard_type(Automatic, false, false, None), 40);
        assert_eq!(windows_keyboard_type(Automatic, false, true, None), 42);
        // Windows says Japanese (7): JIS, with or without the keys.
        assert_eq!(windows_keyboard_type(Automatic, true, false, None), 42);
        assert_eq!(windows_keyboard_type(Automatic, true, true, None), 42);
        // A layout the user chose beats both.
        for (seen, windows) in [(false, false), (true, false), (false, true), (true, true)] {
            assert_eq!(windows_keyboard_type(Jis, windows, seen, None), 42);
            assert_eq!(windows_keyboard_type(Ansi, windows, seen, None), 40);
            assert_eq!(windows_keyboard_type(Iso, windows, seen, None), 41);
        }
    }

    #[test]
    fn what_identify_keyboard_found_comes_before_what_windows_says_and_after_the_keys() {
        use KeyboardIdentificationResult::{Ansi, Iso, Jis, Skipped};
        use KeyboardLayout::{Automatic, Ansi as SettingAnsi};
        // Windows says ANSI (4), the user identified a JIS keyboard: JIS from the first key, and the grave accent is 半角/全角.
        assert_eq!(windows_keyboard_type(Automatic, false, false, Some(Jis)), 42);
        assert!(windows_layout(Automatic, false, false, Some(Jis)).is_jis);
        // Windows says Japanese (7), the user identified an ANSI or ISO keyboard (a US keyboard on a Japanese PC).
        assert_eq!(windows_keyboard_type(Automatic, true, false, Some(Ansi)), 40);
        assert!(!windows_layout(Automatic, true, false, Some(Ansi)).is_jis);
        assert_eq!(windows_keyboard_type(Automatic, true, false, Some(Iso)), 41);
        // A key only a Japanese keyboard has still wins over a result that says otherwise.
        assert_eq!(windows_keyboard_type(Automatic, false, true, Some(Ansi)), 42);
        // A layout the user chose beats the result.
        assert_eq!(windows_keyboard_type(SettingAnsi, true, true, Some(Jis)), 40);
        // A keyboard that was skipped is as if nothing was identified: Windows' answer.
        assert_eq!(windows_keyboard_type(Automatic, false, false, Some(Skipped)), 40);
        assert_eq!(windows_keyboard_type(Automatic, true, false, Some(Skipped)), 42);
        assert!(windows_layout(Automatic, true, false, Some(Skipped)).is_jis);
        // Windows' own answer says the keyboard is Japanese, not the type of the first symbol keys: no guess is added to it.
        assert!(!windows_layout(Automatic, false, false, None).is_jis);
    }

    fn describe(outcome: Outcome) -> String {
        match outcome {
            Outcome::Next => "next".to_string(),
            Outcome::Identified(keyboard_type) => format!("identified:{keyboard_type}"),
            Outcome::WrongKey => "wrongKey".to_string(),
            Outcome::Ignored => "ignored".to_string(),
        }
    }

    fn layout_named(name: &str) -> KeyboardLayout {
        match name {
            "automatic" => KeyboardLayout::Automatic,
            "jis" => KeyboardLayout::Jis,
            "ansi" => KeyboardLayout::Ansi,
            "iso" => KeyboardLayout::Iso,
            other => panic!("unknown layout {other}"),
        }
    }

    #[test]
    fn the_scenarios_shared_with_swift_give_the_same_results() {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/keyboard-identification/scenarios.json");
        let fixture: Value = serde_json::from_str(text).unwrap();
        for case in fixture["cases"].as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            let mut identification = KeyboardIdentification::new();
            let got: Vec<String> = case["presses"]
                .as_array()
                .unwrap()
                .iter()
                .map(|code| describe(identification.press(code.as_u64().unwrap() as u16)))
                .collect();
            let expected: Vec<&str> = case["outcomes"].as_array().unwrap().iter().map(|value| value.as_str().unwrap()).collect();
            assert_eq!(got, expected, "{name}");
        }
    }

    #[test]
    fn the_resolutions_shared_with_swift_give_the_same_layouts() {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/keyboard-identification/resolve.json");
        let fixture: Value = serde_json::from_str(text).unwrap();
        for case in fixture["cases"].as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            let evidence = KeyboardEvidence {
                japanese_key_seen: case["japaneseKeySeen"].as_bool().unwrap(),
                inferred_type: case["inferred"].as_u64().map(|value| value as u32),
            };
            let identified = case["identified"].as_u64().map(|value| value as u32);
            let resolved = resolve(layout_named(case["setting"].as_str().unwrap()), identified, &evidence);
            assert_eq!(resolved.keyboard_type, case["keyboardType"].as_u64().map(|value| value as u32), "{name}: type");
            assert_eq!(resolved.is_jis, case["isJIS"].as_bool().unwrap(), "{name}: isJIS");
        }
    }

    #[test]
    fn reset_starts_over() {
        let mut identification = KeyboardIdentification::new();
        assert_eq!(identification.press(KEY_Z), Outcome::Next);
        assert_eq!(identification.step(), Step::LeftOfRightShift);
        identification.reset();
        assert_eq!(identification.step(), Step::RightOfLeftShift);
        assert_eq!(identification.press(ISO_KEY), Outcome::Identified(41));
        assert_eq!(identification.step(), Step::Finished(41));
        identification.reset();
        assert_eq!(identification.step(), Step::RightOfLeftShift);
    }

    fn press(scan_code: i32) -> KeyInput {
        KeyInput { scan_code, key_code: 0, meta_state: 0, is_down: true, is_repeat: false }
    }

    #[test]
    fn a_key_only_a_japanese_keyboard_has_is_remembered_as_evidence() {
        let mut evidence = KeyboardEvidence::default();
        // Hangul and Hanja (122, 123: an Apple JIS keyboard's かな and 英数) and the grave accent say nothing.
        for scan_code in [122, 123, 41, 30] {
            evidence.note(&press(scan_code), 0);
        }
        assert!(!evidence.japanese_key_seen);
        evidence.note(&press(92), 0); // 変換
        assert!(evidence.japanese_key_seen);
        assert_eq!(resolve(KeyboardLayout::Automatic, None, &evidence), ResolvedLayout { keyboard_type: Some(42), is_jis: true });
    }

    #[test]
    fn a_release_is_no_evidence() {
        let mut evidence = KeyboardEvidence::default();
        evidence.note(&KeyInput { is_down: false, ..press(92) }, 0);
        evidence.note(&KeyInput { is_down: false, ..press(13) }, '^' as i32);
        assert_eq!(evidence, KeyboardEvidence::default());
    }

    #[test]
    fn the_character_of_a_symbol_key_points_to_the_layout_but_does_not_make_a_japanese_keyboard() {
        let mut evidence = KeyboardEvidence::default();
        evidence.note(&press(26), '[' as i32); // the key of "@" on a JIS keyboard, typing "[": ANSI
        assert_eq!(resolve(KeyboardLayout::Automatic, None, &evidence), ResolvedLayout { keyboard_type: Some(40), is_jis: false });
        evidence.note(&press(26), '@' as i32);
        assert_eq!(resolve(KeyboardLayout::Automatic, None, &evidence), ResolvedLayout { keyboard_type: Some(42), is_jis: false });
        // A key that is the same everywhere, or a character that is neither, says nothing and keeps what was known.
        evidence.note(&press(30), 'a' as i32);
        evidence.note(&press(13), 'ß' as i32);
        assert_eq!(evidence.inferred_type, Some(42));
    }

    #[test]
    fn identifying_the_keyboard_again_beats_what_the_keys_showed_before() {
        let mut evidence = KeyboardEvidence::default();
        evidence.note(&press(89), 0); // ろ: a JIS keyboard was used
        assert_eq!(resolve(KeyboardLayout::Automatic, Some(40), &evidence).keyboard_type, Some(42));
        evidence = KeyboardEvidence::default(); // identified again, as ANSI: the evidence is dropped
        assert_eq!(resolve(KeyboardLayout::Automatic, Some(40), &evidence), ResolvedLayout { keyboard_type: Some(40), is_jis: false });
    }

    #[test]
    fn a_saved_jis_result_is_jis_without_any_key_pressed() {
        // After a restart nothing was seen yet, and the first key may be 半角/全角 (the grave accent's position).
        let resolved = resolve(KeyboardLayout::Automatic, Some(42), &KeyboardEvidence::default());
        assert!(resolved.is_jis);
        let grave = KeyInput { scan_code: 41, key_code: 68, meta_state: 0, is_down: true, is_repeat: false };
        let mut keyboard = crate::hardware_keys::HardwareKeyboard::new();
        let sent = keyboard.wire_key_code(&grave, resolved.is_jis);
        assert_eq!(sent, Some(dm_core::keymap::mac::INPUT_METHOD_TOGGLE));
    }

    #[test]
    fn the_keys_of_the_screen_are_the_ones_the_scan_codes_give() {
        use crate::hardware_keys::mac_key_code_for_scan_code;
        // Scan codes 86 (the ISO key), 44 (Z), 89 (ろ) and 53 (slash): the positions the screen asks for.
        assert_eq!(mac_key_code_for_scan_code(86), Some(ISO_KEY));
        assert_eq!(mac_key_code_for_scan_code(44), Some(KEY_Z));
        assert_eq!(mac_key_code_for_scan_code(89), Some(RO_KEY));
        assert_eq!(mac_key_code_for_scan_code(53), Some(SLASH_KEY));
    }
}

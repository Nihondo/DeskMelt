//! The hardware keyboards of the device (A-47): what each one has shown while it was used (`KeyboardEvidence`, per keyboard,
//! never stored) and "Identify Keyboard", whose steps live in `dm_client_core::keyboard_identification` and whose screen is
//! Kotlin's `KeyboardIdentificationDialog`. A keyboard is told from another by the descriptor of its `InputDevice`; a key
//! from no device (`adb shell input keyevent`) has the empty descriptor.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use dm_client_core::hardware_keys::{HardwareKeyboard, KeyInput};
use dm_client_core::keyboard_identification::{
    KeyboardEvidence, KeyboardIdentification, KeyboardIdentificationResult, Outcome, Step,
};

/// What "Identify Keyboard" found for a keyboard, or that it was skipped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum KeyboardIdentified {
    Jis,
    Ansi,
    Iso,
    Skipped,
}

impl From<KeyboardIdentificationResult> for KeyboardIdentified {
    fn from(result: KeyboardIdentificationResult) -> Self {
        match result {
            KeyboardIdentificationResult::Jis => Self::Jis,
            KeyboardIdentificationResult::Ansi => Self::Ansi,
            KeyboardIdentificationResult::Iso => Self::Iso,
            KeyboardIdentificationResult::Skipped => Self::Skipped,
        }
    }
}

impl From<KeyboardIdentified> for KeyboardIdentificationResult {
    fn from(result: KeyboardIdentified) -> Self {
        match result {
            KeyboardIdentified::Jis => Self::Jis,
            KeyboardIdentified::Ansi => Self::Ansi,
            KeyboardIdentified::Iso => Self::Iso,
            KeyboardIdentified::Skipped => Self::Skipped,
        }
    }
}

/// The keyboards that are attached and what each showed. Shared by every connection (the keyboard is the device's, not a
/// server's), so it sits in the `SettingsStore`.
#[derive(Debug, Default)]
pub(crate) struct KeyboardRuntime {
    evidence: HashMap<String, KeyboardEvidence>,
    /// The descriptors of the attached keyboards that "Identify Keyboard" can be asked about, as Kotlin last listed them.
    connected: Vec<String>,
    /// The keyboard whose key was pressed last: the one a new connection's hello speaks for.
    active: Option<String>,
}

impl KeyboardRuntime {
    /// A key of keyboard `descriptor`: the press may be evidence of its layout.
    pub(crate) fn note_key(&mut self, descriptor: &str, input: &KeyInput, unicode_char: i32) {
        self.evidence.entry(descriptor.to_string()).or_default().note(input, unicode_char);
        if input.is_down && self.active.as_deref() != Some(descriptor) {
            self.active = Some(descriptor.to_string());
        }
    }

    pub(crate) fn evidence(&self, descriptor: &str) -> KeyboardEvidence {
        self.evidence.get(descriptor).copied().unwrap_or_default()
    }

    /// The keyboards that are attached now. What a keyboard that is gone showed is forgotten with it (the keyboard that comes
    /// back may be another one), except for the keys of no device, which are no keyboard that can be unplugged.
    pub(crate) fn set_connected(&mut self, descriptors: Vec<String>) {
        self.evidence.retain(|descriptor, _| descriptor.is_empty() || descriptors.contains(descriptor));
        if self.active.as_ref().is_some_and(|active| !active.is_empty() && !descriptors.contains(active)) {
            self.active = None;
        }
        self.connected = descriptors;
    }

    /// Forgets what keyboard `descriptor` showed: it was identified, or it is gone.
    pub(crate) fn forget(&mut self, descriptor: &str) {
        self.evidence.remove(descriptor);
        if self.active.as_deref() == Some(descriptor) && !descriptor.is_empty() {
            self.active = None;
        }
    }

    /// The keyboard a hello speaks for: the one used last, else the only one attached, else none (the empty descriptor).
    pub(crate) fn hello_descriptor(&self) -> String {
        if let Some(active) = &self.active {
            return active.clone();
        }
        match self.connected.as_slice() {
            [only] => only.clone(),
            _ => String::new(),
        }
    }
}

/// The wire code of a key by its scan code (or key code where the device has no scan code), as the screen of "Identify
/// Keyboard" asks for: it does not touch what the keyboards showed, so pressing ろ there proves nothing about the keyboard.
fn wire_key_code(scan_code: i32, key_code: i32) -> Option<u16> {
    let input = KeyInput { scan_code, key_code, meta_state: 0, is_down: true, is_repeat: false };
    HardwareKeyboard::new().wire_key_code(&input, false)
}

/// Where "Identify Keyboard" has got to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum IdentifyStep {
    /// The key to the right of the left Shift key is asked for.
    RightOfLeftShift,
    /// The key to the left of the right Shift key is asked for.
    LeftOfRightShift,
    /// The keyboard type is known (40 ANSI, 41 ISO, 42 JIS).
    Finished { keyboard_type: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum IdentifyOutcome {
    Next,
    Identified { keyboard_type: u32 },
    WrongKey,
    /// A modifier key on its own, or a key after the result: nothing to say.
    Ignored,
}

/// The steps of "Identify Keyboard" for the screen.
#[derive(uniffi::Object)]
pub struct KeyboardIdentifier {
    state: Mutex<KeyboardIdentification>,
}

#[uniffi::export]
impl KeyboardIdentifier {
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> {
        Arc::new(Self { state: Mutex::new(KeyboardIdentification::new()) })
    }

    /// A key press of the keyboard being identified, by its scan code and key code. A key the Mac has no code for is not the key
    /// that is asked for.
    pub fn press(&self, scan_code: i32, key_code: i32) -> IdentifyOutcome {
        let Some(code) = wire_key_code(scan_code, key_code) else { return IdentifyOutcome::WrongKey };
        match self.state.lock().expect("identification").press(code) {
            Outcome::Next => IdentifyOutcome::Next,
            Outcome::Identified(keyboard_type) => IdentifyOutcome::Identified { keyboard_type },
            Outcome::WrongKey => IdentifyOutcome::WrongKey,
            Outcome::Ignored => IdentifyOutcome::Ignored,
        }
    }

    pub fn step(&self) -> IdentifyStep {
        match self.state.lock().expect("identification").step() {
            Step::RightOfLeftShift => IdentifyStep::RightOfLeftShift,
            Step::LeftOfRightShift => IdentifyStep::LeftOfRightShift,
            Step::Finished(keyboard_type) => IdentifyStep::Finished { keyboard_type },
        }
    }

    /// Starts over.
    pub fn reset(&self) {
        self.state.lock().expect("identification").reset();
    }
}

/// The result for a keyboard type that was found, for the settings store.
#[uniffi::export]
pub fn keyboard_identified_for_type(keyboard_type: u32) -> Option<KeyboardIdentified> {
    KeyboardIdentificationResult::from_keyboard_type(keyboard_type).map(Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(scan_code: i32, is_down: bool) -> KeyInput {
        KeyInput { scan_code, key_code: 0, meta_state: 0, is_down, is_repeat: false }
    }

    #[test]
    fn the_evidence_of_a_keyboard_is_its_own() {
        let mut runtime = KeyboardRuntime::default();
        runtime.note_key("A", &press(92, true), 0); // 変換 on keyboard A
        runtime.note_key("B", &press(26, true), '[' as i32); // a symbol key typing "[" on keyboard B
        assert!(runtime.evidence("A").japanese_key_seen);
        assert!(!runtime.evidence("B").japanese_key_seen);
        assert_eq!(runtime.evidence("B").inferred_type, Some(40));
        assert_eq!(runtime.evidence("A").inferred_type, None);
        assert_eq!(runtime.evidence("C"), KeyboardEvidence::default());
    }

    #[test]
    fn a_keyboard_that_is_gone_is_forgotten_with_what_it_showed() {
        let mut runtime = KeyboardRuntime::default();
        runtime.set_connected(vec!["A".into(), "B".into()]);
        runtime.note_key("A", &press(92, true), 0);
        runtime.note_key("B", &press(30, true), 'a' as i32);
        runtime.set_connected(vec!["B".into()]);
        assert_eq!(runtime.evidence("A"), KeyboardEvidence::default());
        assert_eq!(runtime.hello_descriptor(), "B"); // B was used last and is still there
        // A comes back (or another keyboard with the same descriptor): it starts without evidence.
        runtime.set_connected(vec!["A".into(), "B".into()]);
        assert!(!runtime.evidence("A").japanese_key_seen);
    }

    #[test]
    fn the_hello_speaks_for_the_keyboard_used_last_else_the_only_one_attached() {
        let mut runtime = KeyboardRuntime::default();
        assert_eq!(runtime.hello_descriptor(), "");
        runtime.set_connected(vec!["A".into()]);
        assert_eq!(runtime.hello_descriptor(), "A");
        runtime.set_connected(vec!["A".into(), "B".into()]);
        assert_eq!(runtime.hello_descriptor(), "", "two keyboards, none used: no one to speak for");
        runtime.note_key("B", &press(30, true), 0);
        assert_eq!(runtime.hello_descriptor(), "B");
        // A release does not make a keyboard the active one.
        runtime.note_key("A", &press(30, false), 0);
        assert_eq!(runtime.hello_descriptor(), "B");
    }

    #[test]
    fn the_keys_of_no_device_are_not_forgotten_when_the_keyboards_change() {
        let mut runtime = KeyboardRuntime::default();
        runtime.note_key("", &press(92, true), 0);
        runtime.set_connected(vec!["A".into()]);
        assert!(runtime.evidence("").japanese_key_seen);
        assert_eq!(runtime.hello_descriptor(), "");
    }

    #[test]
    fn forgetting_a_keyboard_drops_its_evidence_and_its_place_as_the_active_one() {
        let mut runtime = KeyboardRuntime::default();
        runtime.set_connected(vec!["A".into(), "B".into()]);
        runtime.note_key("A", &press(92, true), 0);
        runtime.forget("A");
        assert_eq!(runtime.evidence("A"), KeyboardEvidence::default());
        assert_eq!(runtime.hello_descriptor(), "");
    }

    #[test]
    fn the_screen_asks_for_the_keys_next_to_the_shift_keys_by_scan_code() {
        let identifier = KeyboardIdentifier::new();
        assert_eq!(identifier.press(42, 0), IdentifyOutcome::Ignored); // left Shift
        assert_eq!(identifier.press(44, 0), IdentifyOutcome::Next); // Z
        assert_eq!(identifier.step(), IdentifyStep::LeftOfRightShift);
        assert_eq!(identifier.press(30, 0), IdentifyOutcome::WrongKey); // A
        assert_eq!(identifier.press(0, 0), IdentifyOutcome::WrongKey); // a key with no code at all
        assert_eq!(identifier.press(89, 0), IdentifyOutcome::Identified { keyboard_type: 42 }); // ろ
        assert_eq!(identifier.step(), IdentifyStep::Finished { keyboard_type: 42 });
        identifier.reset();
        assert_eq!(identifier.press(86, 0), IdentifyOutcome::Identified { keyboard_type: 41 }); // the ISO key
    }

    #[test]
    fn a_keyboard_type_found_has_a_result() {
        assert_eq!(keyboard_identified_for_type(40), Some(KeyboardIdentified::Ansi));
        assert_eq!(keyboard_identified_for_type(41), Some(KeyboardIdentified::Iso));
        assert_eq!(keyboard_identified_for_type(42), Some(KeyboardIdentified::Jis));
        assert_eq!(keyboard_identified_for_type(43), None);
    }
}

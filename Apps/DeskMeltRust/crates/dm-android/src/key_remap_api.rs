//! What the key remapping screen (A-44) asks of the settings store: the rules of each platform with the names of their keys,
//! adding and removing a rule, the wire code of a key the user pressed, and the keys the screen offers as targets for the
//! keys a physical keyboard has no way to press (英数, かな, 変換 …).

use std::sync::Arc;

use dm_client_core::hardware_keys::{HardwareKeyboard, KeyInput};
use dm_client_core::key_remap::{chord_name, is_remappable, key_name, KeyChord, KeyRemapRule, RULE_MODIFIERS};
use dm_core::keymap::{flags, mac};
use dm_protocol::ServerPlatform;

use crate::settings::SettingsStore;

/// The servers a set of rules is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum RemapPlatform {
    MacServer,
    WindowsServer,
}

impl From<RemapPlatform> for ServerPlatform {
    fn from(platform: RemapPlatform) -> Self {
        match platform {
            RemapPlatform::MacServer => ServerPlatform::MacOs,
            RemapPlatform::WindowsServer => ServerPlatform::Windows,
        }
    }
}

/// The modifier bits of `RemapRuleView::to_modifiers` and of the arguments below.
pub const MODIFIER_SHIFT: u32 = 1;
pub const MODIFIER_CONTROL: u32 = 2;
pub const MODIFIER_OPTION: u32 = 4;
pub const MODIFIER_COMMAND: u32 = 8;

const MODIFIER_BITS: [(u32, u64); 4] =
    [(MODIFIER_SHIFT, flags::SHIFT), (MODIFIER_CONTROL, flags::CONTROL), (MODIFIER_OPTION, flags::OPTION), (MODIFIER_COMMAND, flags::COMMAND)];

fn flags_of(bits: u32) -> u64 {
    MODIFIER_BITS.iter().filter(|(bit, _)| bits & bit != 0).fold(0, |sum, (_, flag)| sum | flag) & RULE_MODIFIERS
}

fn bits_of(modifiers: u64) -> u32 {
    MODIFIER_BITS.iter().filter(|(_, flag)| modifiers & flag != 0).fold(0, |sum, (bit, _)| sum | bit)
}

/// One rule as the screen lists it.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct RemapRuleView {
    pub from_code: u16,
    pub from_name: String,
    pub to_code: u16,
    /// `MODIFIER_*` bits.
    pub to_modifiers: u32,
    /// The target with its modifiers (⌃⌥⇧⌘ and the key).
    pub to_name: String,
}

/// A key the screen offers as a target.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct RemapChoice {
    pub code: u16,
    pub name: String,
}

#[uniffi::export]
impl SettingsStore {
    /// The rules for the servers of a platform, with the names of their keys.
    pub fn key_remap_rules(&self, platform: RemapPlatform) -> Vec<RemapRuleView> {
        let rules: Vec<KeyRemapRule> = self.key_remap().rules(platform.into());
        rules
            .into_iter()
            .map(|rule| RemapRuleView {
                from_code: rule.from,
                from_name: key_name(rule.from),
                to_code: rule.to.key_code,
                to_modifiers: bits_of(rule.to.modifiers),
                to_name: chord_name(rule.to),
            })
            .collect()
    }

    /// Makes `from_code` be sent as `to_code` with the modifiers (`MODIFIER_*` bits), replacing the key's rule. False for a rule
    /// that cannot work (a modifier key, Caps Lock or the Fn key, or a key sent as itself).
    pub fn key_remap_add(&self, platform: RemapPlatform, from_code: u16, to_code: u16, to_modifiers: u32) -> bool {
        let to = KeyChord { key_code: to_code, modifiers: flags_of(to_modifiers) };
        self.key_remap().add(platform.into(), KeyRemapRule { from: from_code, to })
    }

    /// Removes the key's rule. False when it had none.
    pub fn key_remap_remove(&self, platform: RemapPlatform, from_code: u16) -> bool {
        self.key_remap().remove(platform.into(), from_code)
    }

    /// The name of a wire key code.
    pub fn key_remap_name(&self, code: u16) -> String {
        key_name(code)
    }

    /// The name of a key with modifiers (`MODIFIER_*` bits).
    pub fn key_remap_chord_name(&self, code: u16, modifiers: u32) -> String {
        chord_name(KeyChord { key_code: code, modifiers: flags_of(modifiers) })
    }

    /// The wire code of a key the user pressed to register it (the keyboard layout setting counts), or none for a key that
    /// cannot be remapped (a modifier key, Caps Lock) or has no code.
    pub fn key_remap_captured_key(&self, scan_code: i32, key_code: i32) -> Option<u16> {
        let input = KeyInput { scan_code, key_code, meta_state: 0, is_down: true, is_repeat: false };
        let code = HardwareKeyboard::new().wire_key_code(&input, self.current_layout().is_jis)?;
        is_remappable(code).then_some(code)
    }

    /// The keys offered as targets: the JIS keys and F13…F20, which a physical keyboard may not have.
    pub fn key_remap_choices(&self) -> Vec<RemapChoice> {
        let codes = [
            mac::JIS_EISU, mac::JIS_KANA, mac::HENKAN, mac::MUHENKAN, mac::INPUT_METHOD_TOGGLE, mac::KATAKANA_HIRAGANA,
            0x69, 0x6B, 0x71, 0x6A, 0x40, 0x4F, 0x50, 0x5A,
        ];
        codes.into_iter().map(|code| RemapChoice { code, name: key_name(code) }).collect()
    }
}

/// So that the unused-constant lint sees the bits used by the app through the generated bindings' own copies.
#[allow(dead_code)]
fn _modifier_bits_are_public(_: Arc<SettingsStore>) -> [u32; 4] {
    [MODIFIER_SHIFT, MODIFIER_CONTROL, MODIFIER_OPTION, MODIFIER_COMMAND]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(name: &str) -> Arc<SettingsStore> {
        let path = std::env::temp_dir().join(format!("deskmelt-remap-api-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        SettingsStore::new(path.to_string_lossy().into_owned())
    }

    #[test]
    fn a_rule_is_listed_with_the_names_of_its_keys() {
        let store = store("list");
        assert!(store.key_remap_add(RemapPlatform::WindowsServer, 104, 256, 0));
        assert!(store.key_remap_add(RemapPlatform::MacServer, 105, 123, MODIFIER_CONTROL | MODIFIER_OPTION | MODIFIER_COMMAND));
        let windows = store.key_remap_rules(RemapPlatform::WindowsServer);
        assert_eq!(windows, vec![RemapRuleView { from_code: 104, from_name: "かな".into(), to_code: 256, to_modifiers: 0, to_name: "変換".into() }]);
        let mac = store.key_remap_rules(RemapPlatform::MacServer);
        assert_eq!((mac[0].from_name.as_str(), mac[0].to_name.as_str()), ("F13", "⌃⌥⌘←"));
        assert_eq!(mac[0].to_modifiers, 14);
        assert!(!store.key_remap_add(RemapPlatform::MacServer, 57, 0, 0), "Caps Lock cannot be remapped");
        assert!(store.key_remap_remove(RemapPlatform::WindowsServer, 104));
        assert!(store.key_remap_rules(RemapPlatform::WindowsServer).is_empty());
    }

    #[test]
    fn a_pressed_key_gives_its_wire_code_and_a_modifier_key_gives_none() {
        let store = store("capture");
        assert_eq!(store.key_remap_captured_key(94, 0), Some(0x101), "無変換");
        assert_eq!(store.key_remap_captured_key(30, 0), Some(0x00), "A");
        assert_eq!(store.key_remap_captured_key(85, 0), Some(0x102), "半角/全角 (scan 85)");
        assert_eq!(store.key_remap_captured_key(41, 211), Some(0x102), "半角/全角 of a Japanese layout");
        assert_eq!(store.key_remap_captured_key(41, 68), Some(0x32), "the grave accent until the keyboard is known to be Japanese");
        assert_eq!(store.key_remap_captured_key(42, 59), None, "Shift");
        assert_eq!(store.key_remap_captured_key(58, 115), None, "Caps Lock");
    }

    #[test]
    fn the_target_choices_are_the_jis_keys_and_f13_to_f20() {
        let choices = store("choices").key_remap_choices();
        let names: Vec<&str> = choices.iter().map(|choice| choice.name.as_str()).collect();
        assert_eq!(names, ["英数", "かな", "変換", "無変換", "半角/全角", "カタカナひらがな", "F13", "F14", "F15", "F16", "F17", "F18", "F19", "F20"]);
    }
}

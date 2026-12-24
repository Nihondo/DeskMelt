//! What the key picker of a game controller profile's editor shows when it opens (W-125, the Windows client): the kind of
//! key, the modifiers and key of a combination, the modifier, mouse action or text, and the label. Made from the key a
//! control already has, so that the picker opens on it. The same rule as Swift's `DMInput/KeyPalettePickerSelection`
//! Android's picker uses it too, through `dm-android` `palette_edit::spec_from_key` and `palette_picker_kind` (A-62). Tested
//! against Swift with `Tests/Fixtures/input/key-palette-picker-selection.json`.

use dm_core::keymap::flags;

use crate::gamepad_keys::{PadBinding, PadModifier, PadMouseAction};
use crate::key_palette::{OFFERED_CHARACTERS, PaletteKey, special_keys};

/// The kinds of key the picker offers, in the order of its menu (`KeyPalettePickerSelection.Kind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Combination,
    Special,
    Modifier,
    Mouse,
    Text,
}

impl Kind {
    pub const ALL: [Kind; 5] = [Kind::Combination, Kind::Special, Kind::Modifier, Kind::Mouse, Kind::Text];

    /// The English name, which the app translates (the Apple catalog's key).
    pub fn english_name(self) -> &'static str {
        match self {
            Kind::Combination => "Combination",
            Kind::Special => "Special Key",
            Kind::Modifier => "Modifier",
            Kind::Mouse => "Mouse",
            Kind::Text => "Text",
        }
    }
}

/// The key of a combination: a character of `OFFERED_CHARACTERS` or a special key (its key code).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Character(char),
    Special(u16),
}

impl Target {
    /// Every key a combination can use, in the order of the picker's menu: the characters, then the special keys.
    pub fn all() -> Vec<Target> {
        OFFERED_CHARACTERS.chars().map(Target::Character).chain(special_keys().into_iter().map(|(code, _)| Target::Special(code))).collect()
    }
}

// parity: P-key-palette-picker-selection
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyPalettePickerSelection {
    pub kind: Kind,
    /// The modifiers of a combination (`gamepad_keys` masks: ⌃ ⌥ ⇧ ⌘).
    pub modifiers: u64,
    pub target: Target,
    /// The special key the Special kind's menu shows (the Mac and iPad pick it straight from a list).
    pub special: u16,
    pub modifier: PadModifier,
    pub mouse: PadMouseAction,
    pub text: String,
    pub title: String,
    /// The key the picker opened on, which its menus mark; `None` when it opened empty.
    pub current: Option<PaletteKey>,
}

impl KeyPalettePickerSelection {
    /// The picker of a new key: ⌃C as a combination.
    pub fn empty() -> Self {
        Self {
            kind: Kind::Combination,
            modifiers: PadModifier::Control.mask(),
            target: Target::Character('c'),
            special: special_keys()[0].0,
            modifier: PadModifier::Control,
            mouse: PadMouseAction::LeftClick,
            text: String::new(),
            title: String::new(),
            current: None,
        }
    }

    /// Opens on `key`: a special key without modifiers in the special keys' list, one with modifiers and a character's
    /// key as a combination (Shift stays a modifier), a modifier, a mouse action or text in their own kind. A key the
    /// picker does not offer, or none, opens as `empty`.
    pub fn new(key: Option<&PaletteKey>) -> Self {
        let mut selection = Self::empty();
        let Some(key) = key else { return selection };
        match &key.kind {
            PadBinding::Key { key_code, modifiers } => {
                let modifiers = modifiers & Self::modifier_masks();
                if special_keys().iter().any(|(code, _)| code == key_code) {
                    selection.kind = if modifiers == 0 { Kind::Special } else { Kind::Combination };
                    selection.target = Target::Special(*key_code);
                    selection.special = *key_code;
                } else if let Some(character) = offered_character(*key_code) {
                    selection.kind = Kind::Combination;
                    selection.target = Target::Character(character);
                } else {
                    return selection;
                }
                selection.modifiers = modifiers;
            }
            PadBinding::Modifier(modifier) => {
                selection.kind = Kind::Modifier;
                selection.modifier = *modifier;
            }
            PadBinding::Mouse(action) => {
                selection.kind = Kind::Mouse;
                selection.mouse = *action;
            }
            PadBinding::Text(text) => {
                selection.kind = Kind::Text;
                selection.text = text.clone();
            }
        }
        selection.title = key.title.clone().unwrap_or_default();
        selection.current = Some(key.clone());
        selection
    }

    /// Whether `key` is the key the picker opened on (its kind, whatever its label).
    pub fn is_current(&self, key: &PaletteKey) -> bool {
        self.current.as_ref().is_some_and(|current| current.kind == key.kind)
    }

    /// The key the picker makes of its kind's choice, with the label; `None` for empty text or a character with no key.
    pub fn key(&self) -> Option<PaletteKey> {
        let mut key = match self.kind {
            Kind::Combination => match self.target {
                Target::Character(character) => PaletteKey::combination(self.modifiers, character)?,
                Target::Special(code) => PaletteKey::special_with(code, self.modifiers),
            },
            Kind::Special => PaletteKey::special(self.special),
            Kind::Modifier => PaletteKey::modifier(self.modifier),
            Kind::Mouse => PaletteKey::mouse(self.mouse),
            Kind::Text => {
                if self.text.is_empty() {
                    return None;
                }
                PaletteKey::text(&self.text)
            }
        };
        let title = self.title.trim();
        key.title = (!title.is_empty()).then(|| title.to_string());
        Some(key)
    }

    fn modifier_masks() -> u64 {
        flags::CONTROL | flags::OPTION | flags::SHIFT | flags::COMMAND
    }
}

/// The offered character typed by `key_code` without Shift.
fn offered_character(key_code: u16) -> Option<char> {
    OFFERED_CHARACTERS.chars().find(|&character| crate::gamepad_keys::ansi_key(character) == Some((key_code, false)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamepad_keys::GamepadProfile;

    const RETURN: u16 = 0x24;
    const RIGHT: u16 = 0x7C;

    /// The selection as the fixture writes it (`KeyPalettePickerSelectionFixtureTests`).
    fn fixture_json(selection: &KeyPalettePickerSelection) -> serde_json::Value {
        let kind = match selection.kind {
            Kind::Combination => "combination",
            Kind::Special => "special",
            Kind::Modifier => "modifier",
            Kind::Mouse => "mouse",
            Kind::Text => "text",
        };
        let target = match selection.target {
            Target::Character(character) => serde_json::json!({ "character": character.to_string() }),
            Target::Special(code) => serde_json::json!({ "special": code }),
        };
        let modifiers: Vec<&str> = PadModifier::ALL
            .iter()
            .filter(|modifier| selection.modifiers & modifier.mask() != 0)
            .map(|modifier| crate::key_palette_json::modifier_file_name(*modifier))
            .collect();
        serde_json::json!({
            "kind": kind, "modifiers": modifiers, "target": target, "text": selection.text, "title": selection.title,
            "opensOnKey": selection.current.is_some(),
        })
    }

    /// P-key-palette-picker-selection (A-62): `Tests/Fixtures/input/key-palette-picker-selection.json`, written by Swift's
    /// `KeyPalettePickerSelectionFixtureTests`. Every key opens the picker as on the Mac and the iPad.
    #[test]
    fn the_picker_opens_on_each_key_of_the_shared_table_as_swift_does() {
        let table: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../Packages/DeskMeltKit/Tests/Fixtures/input/key-palette-picker-selection.json"
        ))
        .unwrap();
        assert_eq!(fixture_json(&KeyPalettePickerSelection::new(None)), table["empty"]);
        let cases = table["cases"].as_array().unwrap();
        assert!(cases.len() > 40, "{}", cases.len());
        for case in cases {
            let key = crate::key_palette_json::key_from_value(case["key"].clone()).unwrap_or_else(|| panic!("{}", case["key"]));
            assert_eq!(fixture_json(&KeyPalettePickerSelection::new(Some(&key))), case["selection"], "{}", case["key"]);
        }
    }

    #[test]
    fn no_key_opens_on_control_c() {
        let selection = KeyPalettePickerSelection::new(None);
        assert_eq!(selection, KeyPalettePickerSelection::empty());
        assert_eq!(selection.kind, Kind::Combination);
        assert_eq!(selection.modifiers, flags::CONTROL);
        assert_eq!(selection.target, Target::Character('c'));
        assert_eq!(selection.key(), PaletteKey::combination(flags::CONTROL, 'c'));
    }

    #[test]
    fn a_character_key_opens_as_a_combination_with_its_modifiers() {
        let key = PaletteKey::combination(flags::CONTROL | flags::SHIFT, 'z').unwrap();
        let selection = KeyPalettePickerSelection::new(Some(&key));
        assert_eq!(selection.kind, Kind::Combination);
        assert_eq!(selection.modifiers, flags::CONTROL | flags::SHIFT);
        assert_eq!(selection.target, Target::Character('z'));
        assert!(selection.is_current(&key));
        assert_eq!(selection.key(), Some(key));
        // A character that needs Shift comes back as its key with Shift.
        let tilde = PaletteKey::combination(0, '~').unwrap();
        let selection = KeyPalettePickerSelection::new(Some(&tilde));
        assert_eq!(selection.target, Target::Character('`'));
        assert_eq!(selection.modifiers, flags::SHIFT);
    }

    #[test]
    fn a_special_key_opens_in_its_list_or_as_a_combination_with_modifiers() {
        let plain = KeyPalettePickerSelection::new(Some(&PaletteKey::special(RETURN)));
        assert_eq!(plain.kind, Kind::Special);
        assert_eq!(plain.special, RETURN);
        assert_eq!(plain.modifiers, 0);
        assert_eq!(plain.key(), Some(PaletteKey::special(RETURN)));
        let chord = KeyPalettePickerSelection::new(Some(&PaletteKey::special_with(RIGHT, flags::CONTROL)));
        assert_eq!(chord.kind, Kind::Combination);
        assert_eq!(chord.target, Target::Special(RIGHT));
        assert_eq!(chord.modifiers, flags::CONTROL);
        assert_eq!(chord.key(), Some(PaletteKey::special_with(RIGHT, flags::CONTROL)));
    }

    #[test]
    fn modifier_mouse_and_text_open_in_their_kind_with_the_label() {
        let shift = PaletteKey::modifier(PadModifier::Shift);
        let selection = KeyPalettePickerSelection::new(Some(&shift));
        assert_eq!(selection.kind, Kind::Modifier);
        assert!(selection.is_current(&shift));
        assert!(!selection.is_current(&PaletteKey::modifier(PadModifier::Option)));
        let right_click = KeyPalettePickerSelection::new(Some(&PaletteKey::mouse(PadMouseAction::RightClick)));
        assert_eq!(right_click.kind, Kind::Mouse);
        assert_eq!(right_click.mouse, PadMouseAction::RightClick);
        let mut pipe = PaletteKey::text("|");
        pipe.title = Some("Pipe".into());
        let text = KeyPalettePickerSelection::new(Some(&pipe));
        assert_eq!(text.kind, Kind::Text);
        assert_eq!(text.text, "|");
        assert_eq!(text.title, "Pipe");
        // The label survives a choice made in the picker.
        assert_eq!(text.key(), Some(pipe));
    }

    #[test]
    fn a_key_the_picker_does_not_offer_opens_empty() {
        let unknown = PaletteKey::new(PadBinding::Key { key_code: 0x0A, modifiers: 0 });
        assert_eq!(KeyPalettePickerSelection::new(Some(&unknown)), KeyPalettePickerSelection::empty());
    }

    #[test]
    fn empty_text_makes_no_key() {
        let mut selection = KeyPalettePickerSelection::empty();
        selection.kind = Kind::Text;
        assert_eq!(selection.key(), None);
        selection.text = "ok".into();
        assert_eq!(selection.key(), Some(PaletteKey::text("ok")));
    }

    #[test]
    fn every_built_in_binding_opens_on_itself() {
        for profile in GamepadProfile::built_ins() {
            for control in profile.bindings.keys() {
                let key = profile.key(*control).unwrap();
                let selection = KeyPalettePickerSelection::new(Some(&key));
                assert_ne!(selection, KeyPalettePickerSelection::empty(), "{}: {}", profile.name, key.cap_title());
                assert!(selection.is_current(&key));
                assert_eq!(selection.key(), Some(key));
            }
        }
    }

    #[test]
    fn every_target_is_offered_once() {
        let targets = Target::all();
        assert_eq!(targets.len(), OFFERED_CHARACTERS.chars().count() + special_keys().len());
        for (index, target) in targets.iter().enumerate() {
            assert!(!targets[index + 1..].contains(target), "{target:?}");
        }
    }
}

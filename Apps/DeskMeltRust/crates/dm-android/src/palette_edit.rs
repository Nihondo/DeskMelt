//! What the key palette's editor (A-18b) shows and changes, as plain records for Kotlin: the presets with their keys, the
//! kinds of key to add and what each app remembers. Names that are English here (a key's or a mouse action's) are
//! translated by the app, one by one, like the iPad's `KeyPaletteText`.

use dm_client_core::gamepad_keys::{GamepadProfile, PadBinding, PadControl, PadModifier, PadMouseAction};
use dm_client_core::key_palette::{KeyPalettePreset, OFFERED_CHARACTERS, PaletteKey, special_keys};
use dm_client_core::key_palette_picker_selection::{KeyPalettePickerSelection, Kind, Target};
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PalettePresetInfo {
    /// A UUID; stays the same when the preset is renamed.
    pub id: String,
    /// The user's own name; a built-in preset's English name, which the app translates.
    pub name: String,
    pub is_built_in: bool,
    /// The caps of its keys (a mouse action's cap is its English name, which the app translates).
    pub caps: Vec<String>,
    pub key_count: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PaletteKeyInfo {
    /// What its cap shows (a mouse action's English name).
    pub cap: String,
    /// The title the user gave it, when there is one.
    pub title: Option<String>,
    /// The parts it is read out as (`Control`, `C`): English names, translated by the app. Empty when `title` is set.
    pub spoken_parts: Vec<String>,
    /// The key as the picker describes it, so that the picker opens on it; none for a key the picker cannot make.
    pub spec: Option<PaletteKeySpec>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PaletteAssignmentInfo {
    pub app_key: String,
    pub app_name: String,
    /// The preset's name, as in `PalettePresetInfo` (the standard one when its own is gone).
    pub preset_name: String,
    pub is_preset_built_in: bool,
    pub is_floating: bool,
    /// The touch mode chosen for the app: trackpad (true) or touch (false); none when it follows the default.
    pub touch_is_trackpad: Option<bool>,
    /// The game controller profile the app has of its own, with its name as in `GamepadProfileInfo`.
    pub gamepad_profile_name: Option<String>,
    pub is_gamepad_profile_built_in: bool,
    /// The on-screen game pad is shown over the app's windows (the iPad's summary says so, review of 88e8c73..c31532d R22).
    pub shows_virtual_gamepad: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct GamepadProfileInfo {
    /// A UUID; stays the same when the profile is renamed.
    pub id: String,
    /// The user's own name; a built-in profile's English name, which the app translates.
    pub name: String,
    pub is_built_in: bool,
}

/// One control of a pad in a profile.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct GamepadControlInfo {
    /// What `palette_bind_gamepad_control` takes.
    pub id: String,
    /// The English name, which the app translates (`GamepadControl.englishName`).
    pub name: String,
    /// The key it is bound to, if any.
    pub binding: Option<PaletteKeyInfo>,
}

/// One choice of the key picker.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PaletteKeyOption {
    /// What `PaletteKeySpec.target` takes for it.
    pub id: String,
    pub cap: String,
    /// The English name, translated by the app.
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PaletteKeyOptions {
    pub modifiers: Vec<PaletteKeyOption>,
    pub specials: Vec<PaletteKeyOption>,
    pub mouse: Vec<PaletteKeyOption>,
    /// The characters a combination can use (one each).
    pub characters: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum PaletteKeyKind {
    /// Modifiers and a character (`target` is the character).
    Combination,
    /// Modifiers and a key that is not a character (`target` is a special option's id).
    Special,
    Modifier,
    Mouse,
    Text,
}

/// A key to add.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PaletteKeySpec {
    pub kind: PaletteKeyKind,
    /// The character, the special key's id, the modifier's id, the mouse action's id, or the text.
    pub target: String,
    /// The ids of the modifiers of a combination or special key (`control`, `option`, `shift`, `command`).
    pub modifiers: Vec<String>,
    /// What the cap shows instead of its symbols.
    pub title: Option<String>,
}

const MOUSE: [(PadMouseAction, &str); 7] = [
    (PadMouseAction::LeftClick, "leftClick"),
    (PadMouseAction::RightClick, "rightClick"),
    (PadMouseAction::MiddleClick, "middleClick"),
    (PadMouseAction::WheelUp, "wheelUp"),
    (PadMouseAction::WheelDown, "wheelDown"),
    (PadMouseAction::WheelLeft, "wheelLeft"),
    (PadMouseAction::WheelRight, "wheelRight"),
];

fn modifier_id(modifier: PadModifier) -> String {
    modifier.english_name().to_lowercase()
}

pub fn parse_id(id: &str) -> Option<Uuid> {
    Uuid::parse_str(id).ok()
}

pub fn preset_info(preset: &KeyPalettePreset) -> PalettePresetInfo {
    PalettePresetInfo {
        id: preset.id.to_string(),
        name: preset.name.clone(),
        is_built_in: preset.is_built_in,
        caps: preset.keys.iter().map(PaletteKey::cap_title).collect(),
        key_count: preset.keys.len() as u32,
    }
}

pub fn profile_info(profile: &GamepadProfile) -> GamepadProfileInfo {
    GamepadProfileInfo { id: profile.id.to_string(), name: profile.name.clone(), is_built_in: profile.is_built_in }
}

/// Every control of the pad, in the order of `PadControl::ALL`, with what the profile binds it to.
pub fn control_infos(profile: &GamepadProfile) -> Vec<GamepadControlInfo> {
    PadControl::ALL
        .iter()
        .map(|control| GamepadControlInfo {
            id: control.id().to_string(),
            name: control.english_name().to_string(),
            binding: profile.key(*control).map(|key| key_info(&key)),
        })
        .collect()
}

pub fn key_info(key: &PaletteKey) -> PaletteKeyInfo {
    let title = key.title.clone().filter(|title| !title.is_empty());
    PaletteKeyInfo {
        cap: key.cap_title(),
        spoken_parts: if title.is_some() { Vec::new() } else { key.spoken_parts() },
        title,
        spec: spec_from_key(key),
    }
}

pub fn key_options() -> PaletteKeyOptions {
    PaletteKeyOptions {
        modifiers: PadModifier::ALL
            .iter()
            .map(|modifier| PaletteKeyOption { id: modifier_id(*modifier), cap: modifier.symbol().into(), name: modifier.english_name().into() })
            .collect(),
        specials: special_keys()
            .into_iter()
            .map(|(code, name)| PaletteKeyOption { id: code.to_string(), cap: PaletteKey::special(code).cap_title(), name })
            .collect(),
        mouse: MOUSE
            .iter()
            .map(|(action, id)| PaletteKeyOption { id: (*id).into(), cap: action.english_name().into(), name: action.english_name().into() })
            .collect(),
        characters: OFFERED_CHARACTERS.chars().map(|character| character.to_string()).collect(),
    }
}

fn modifier_mask(ids: &[String]) -> u64 {
    PadModifier::ALL.iter().filter(|modifier| ids.contains(&modifier_id(**modifier))).fold(0, |mask, modifier| mask | modifier.mask())
}

/// The spec of a key, the reverse of [`key_from_spec`], so that the picker opens on the key a control has: a key that is a
/// special key is `Special` (with its modifiers), one of an offered character `Combination` (Shift stays a modifier), or
/// `None` for a key the picker does not offer. What the picker offers is decided once, by `KeyPalettePickerSelection`
/// (P-key-palette-picker-selection, A-62); this only writes it as a spec.
pub fn spec_from_key(key: &PaletteKey) -> Option<PaletteKeySpec> {
    let selection = KeyPalettePickerSelection::new(Some(key));
    selection.current.as_ref()?;
    let ids = || PadModifier::ALL.iter().filter(|modifier| selection.modifiers & modifier.mask() != 0).map(|modifier| modifier_id(*modifier)).collect();
    let (kind, target, modifiers) = match selection.kind {
        Kind::Combination | Kind::Special => match selection.target {
            Target::Special(code) => (PaletteKeyKind::Special, code.to_string(), ids()),
            Target::Character(character) => (PaletteKeyKind::Combination, character.to_string(), ids()),
        },
        Kind::Modifier => (PaletteKeyKind::Modifier, modifier_id(selection.modifier), Vec::new()),
        Kind::Mouse => (PaletteKeyKind::Mouse, MOUSE.iter().find(|(known, _)| *known == selection.mouse)?.1.to_string(), Vec::new()),
        Kind::Text => (PaletteKeyKind::Text, selection.text.clone(), Vec::new()),
    };
    Some(PaletteKeySpec { kind, target, modifiers, title: Some(selection.title).filter(|title| !title.is_empty()) })
}

/// The kind of key the picker opens in for `spec` (`KeyPalettePickerSelection.kind`): a special key with modifiers opens
/// as a combination. A spec that names nothing opens as a combination, the picker's default.
#[uniffi::export]
pub fn palette_picker_kind(spec: PaletteKeySpec) -> PaletteKeyKind {
    let kind = key_from_spec(&spec).map_or(Kind::Combination, |key| KeyPalettePickerSelection::new(Some(&key)).kind);
    match kind {
        Kind::Combination => PaletteKeyKind::Combination,
        Kind::Special => PaletteKeyKind::Special,
        Kind::Modifier => PaletteKeyKind::Modifier,
        Kind::Mouse => PaletteKeyKind::Mouse,
        Kind::Text => PaletteKeyKind::Text,
    }
}

/// The key a spec describes, or `None` when it names nothing (an unknown id, a character with no key, empty text).
pub fn key_from_spec(spec: &PaletteKeySpec) -> Option<PaletteKey> {
    let mut key = match spec.kind {
        PaletteKeyKind::Combination => {
            let mut characters = spec.target.chars();
            let (Some(character), None) = (characters.next(), characters.next()) else { return None };
            PaletteKey::combination(modifier_mask(&spec.modifiers), character)?
        }
        PaletteKeyKind::Special => {
            let code: u16 = spec.target.parse().ok()?;
            special_keys().iter().any(|(known, _)| *known == code).then_some(())?;
            PaletteKey::special_with(code, modifier_mask(&spec.modifiers))
        }
        PaletteKeyKind::Modifier => PaletteKey::modifier(*PadModifier::ALL.iter().find(|modifier| modifier_id(**modifier) == spec.target)?),
        PaletteKeyKind::Mouse => PaletteKey::mouse(MOUSE.iter().find(|(_, id)| *id == spec.target)?.0),
        PaletteKeyKind::Text => {
            if spec.target.is_empty() {
                return None;
            }
            PaletteKey::text(&spec.target)
        }
    };
    key.title = spec.title.as_ref().map(|title| title.trim()).filter(|title| !title.is_empty()).map(str::to_string);
    debug_assert!(matches!(key.kind, PadBinding::Key { .. } | PadBinding::Modifier(_) | PadBinding::Text(_) | PadBinding::Mouse(_)));
    Some(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(kind: PaletteKeyKind, target: &str, modifiers: &[&str], title: Option<&str>) -> PaletteKeySpec {
        PaletteKeySpec { kind, target: target.into(), modifiers: modifiers.iter().map(|id| id.to_string()).collect(), title: title.map(str::to_string) }
    }

    #[test]
    fn a_combination_is_modifiers_and_a_character() {
        let key = key_from_spec(&spec(PaletteKeyKind::Combination, "c", &["control", "shift"], None)).unwrap();
        assert_eq!(key.cap_title(), "⌃⇧C");
        assert_eq!(key_info(&key).spoken_parts, ["Control", "Shift", "C"]);
        // A character that needs Shift on a US keyboard adds it; one with no key at all makes no key.
        assert_eq!(key_from_spec(&spec(PaletteKeyKind::Combination, "~", &["control"], None)).unwrap().cap_title(), "⌃⇧`");
        assert!(key_from_spec(&spec(PaletteKeyKind::Combination, "あ", &[], None)).is_none());
        assert!(key_from_spec(&spec(PaletteKeyKind::Combination, "cd", &[], None)).is_none());
    }

    #[test]
    fn a_special_key_takes_modifiers_and_only_known_codes() {
        let key = key_from_spec(&spec(PaletteKeyKind::Special, "48", &["shift"], None)).unwrap();
        assert_eq!(key.cap_title(), "⇧⇥");
        assert!(key_from_spec(&spec(PaletteKeyKind::Special, "9999", &[], None)).is_none());
        assert!(key_from_spec(&spec(PaletteKeyKind::Special, "tab", &[], None)).is_none());
    }

    #[test]
    fn modifier_mouse_and_text_keys_come_from_their_ids() {
        assert_eq!(key_from_spec(&spec(PaletteKeyKind::Modifier, "option", &[], None)).unwrap().cap_title(), "⌥");
        assert!(key_from_spec(&spec(PaletteKeyKind::Modifier, "hyper", &[], None)).is_none());
        assert_eq!(key_from_spec(&spec(PaletteKeyKind::Mouse, "wheelDown", &[], None)).unwrap().cap_title(), "Scroll Down");
        assert!(key_from_spec(&spec(PaletteKeyKind::Mouse, "teleport", &[], None)).is_none());
        assert_eq!(key_from_spec(&spec(PaletteKeyKind::Text, "|", &[], None)).unwrap().cap_title(), "|");
        assert!(key_from_spec(&spec(PaletteKeyKind::Text, "", &[], None)).is_none());
    }

    #[test]
    fn a_title_replaces_the_symbols_and_blank_ones_are_ignored() {
        let key = key_from_spec(&spec(PaletteKeyKind::Combination, "c", &["control"], Some("  Copy  "))).unwrap();
        assert_eq!(key_info(&key).cap, "Copy");
        assert_eq!(key_info(&key).title.as_deref(), Some("Copy"));
        assert!(key_info(&key).spoken_parts.is_empty());
        let plain = key_from_spec(&spec(PaletteKeyKind::Combination, "c", &["control"], Some("   "))).unwrap();
        assert_eq!(plain.title, None);
    }

    #[test]
    fn a_key_gives_back_the_spec_it_was_made_from() {
        let specs = [
            spec(PaletteKeyKind::Combination, "c", &["control", "shift"], None),
            spec(PaletteKeyKind::Combination, "z", &[], Some("Jump")),
            spec(PaletteKeyKind::Special, "36", &[], None),
            spec(PaletteKeyKind::Special, "124", &["control"], None),
            spec(PaletteKeyKind::Modifier, "shift", &[], None),
            spec(PaletteKeyKind::Mouse, "rightClick", &[], None),
            spec(PaletteKeyKind::Text, "|", &[], None),
        ];
        for original in specs {
            let key = key_from_spec(&original).unwrap();
            assert_eq!(spec_from_key(&key), Some(original.clone()));
            assert_eq!(key_info(&key).spec, Some(original));
        }
        // A character that needs Shift comes back as its key with Shift; a key the picker does not offer gives none.
        let tilde = key_from_spec(&spec(PaletteKeyKind::Combination, "~", &["control"], None)).unwrap();
        assert_eq!(spec_from_key(&tilde), Some(spec(PaletteKeyKind::Combination, "`", &["control", "shift"], None)));
        assert_eq!(spec_from_key(&PaletteKey::special(0x0A)), None);
        // The picker opens a special key with modifiers as a combination (A-62: decided by KeyPalettePickerSelection).
        assert_eq!(palette_picker_kind(spec(PaletteKeyKind::Special, "36", &[], None)), PaletteKeyKind::Special);
        assert_eq!(palette_picker_kind(spec(PaletteKeyKind::Special, "124", &["control"], None)), PaletteKeyKind::Combination);
        assert_eq!(palette_picker_kind(spec(PaletteKeyKind::Mouse, "rightClick", &[], None)), PaletteKeyKind::Mouse);
        assert_eq!(palette_picker_kind(spec(PaletteKeyKind::Special, "10", &[], None)), PaletteKeyKind::Combination);
        // Every binding of the built-in profiles opens the picker on itself.
        for profile in [GamepadProfile::arrow_keys(), GamepadProfile::wasd()] {
            for binding in profile.bindings.values() {
                let key = PaletteKey::new(binding.clone());
                assert_eq!(key_from_spec(&spec_from_key(&key).unwrap()).map(|made| made.kind), Some(key.kind));
            }
        }
    }

    #[test]
    fn the_options_list_every_kind_the_picker_offers() {
        let options = key_options();
        assert_eq!(options.modifiers.iter().map(|o| o.id.as_str()).collect::<Vec<_>>(), ["control", "option", "shift", "command"]);
        assert_eq!(options.specials.len(), 26);
        assert_eq!(options.mouse.len(), 7);
        assert_eq!(options.characters.len(), OFFERED_CHARACTERS.chars().count());
        assert!(options.specials.iter().all(|option| key_from_spec(&spec(PaletteKeyKind::Special, &option.id, &[], None)).is_some()));
        assert!(options.mouse.iter().all(|option| key_from_spec(&spec(PaletteKeyKind::Mouse, &option.id, &[], None)).is_some()));
        assert!(options.characters.iter().all(|c| key_from_spec(&spec(PaletteKeyKind::Combination, c, &[], None)).is_some()));
    }

    #[test]
    fn a_preset_is_summed_up_by_its_caps() {
        let info = preset_info(&KeyPalettePreset::standard());
        assert!(info.is_built_in);
        assert_eq!(info.key_count, 10);
        assert_eq!(info.caps[..3], ["esc", "⇥", "⌃"]);
        assert_eq!(parse_id(&info.id), Some(KeyPalettePreset::STANDARD_ID));
    }

    #[test]
    fn a_profile_lists_every_control_with_its_binding() {
        let infos = control_infos(&GamepadProfile::arrow_keys());
        assert_eq!(infos.len(), 24);
        assert_eq!(infos[0].id, "a");
        assert_eq!(infos[0].name, "A");
        assert_eq!(infos[0].binding.as_ref().map(|key| key.cap.as_str()), Some("Z"));
        let unbound = infos.iter().find(|info| info.id == "rightStickUp").unwrap();
        assert_eq!(unbound.binding, None);
        assert_eq!(infos.iter().find(|info| info.id == "back").unwrap().name, "View");
        let info = profile_info(&GamepadProfile::wasd());
        assert!(info.is_built_in);
        assert_eq!(parse_id(&info.id), Some(GamepadProfile::WASD_ID));
    }
}

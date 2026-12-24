//! The key palette library as a file (`key_palette.json`, A-18a): the user's presets and what each remote app uses.
//! The shape is this client's own (the iPad keeps the same library in its defaults, but nothing is shared between
//! devices): readable, with every field optional so that a file written by an older build still reads.

use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::gamepad_keys::{GamepadProfile, PadBinding, PadControl, PadModifier, PadMouseAction};
use crate::key_palette::{FloatingPlacement, KeyPaletteAssignment, KeyPaletteLibrary, KeyPalettePreset, PaletteKey};

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum KindFile {
    #[serde(rename_all = "camelCase")]
    Key { key_code: u16, #[serde(default)] modifiers: u64 },
    Modifier { name: String },
    Text { text: String },
    Mouse { action: String },
}

#[derive(Serialize, Deserialize)]
struct KeyFile {
    kind: KindFile,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    title: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct PresetFile {
    id: Uuid,
    name: String,
    #[serde(default)]
    keys: Vec<KeyFile>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AssignmentFile {
    #[serde(rename = "presetID")]
    preset_id: Uuid,
    #[serde(default)]
    app_name: String,
    #[serde(default)]
    is_floating: bool,
    #[serde(default, rename = "gamepadProfileID", skip_serializing_if = "Option::is_none")]
    gamepad_profile_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    shows_virtual_gamepad: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    sends_controller_directly: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    touch_mode: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct ProfileFile {
    id: Uuid,
    name: String,
    /// By `PadControl::id`.
    #[serde(default)]
    bindings: std::collections::BTreeMap<String, KindFile>,
    /// The bound keys' own titles, by `PadControl::id` (absent from a file written before 2026-12-12).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    titles: std::collections::BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LibraryFile {
    #[serde(default)]
    custom: Vec<PresetFile>,
    #[serde(default)]
    custom_gamepad_profiles: Vec<ProfileFile>,
    #[serde(default)]
    assignments: std::collections::BTreeMap<String, AssignmentFile>,
    #[serde(default = "default_floating_position")]
    floating_position: [f64; 2],
    #[serde(default)]
    is_floating_collapsed: bool,
}

fn default_floating_position() -> [f64; 2] {
    [FloatingPlacement::DEFAULT_POSITION.0, FloatingPlacement::DEFAULT_POSITION.1]
}

fn modifier_name(modifier: PadModifier) -> &'static str {
    match modifier {
        PadModifier::Control => "control",
        PadModifier::Option => "option",
        PadModifier::Shift => "shift",
        PadModifier::Command => "command",
    }
}

fn modifier_named(name: &str) -> Option<PadModifier> {
    PadModifier::ALL.into_iter().find(|modifier| modifier_name(*modifier) == name)
}

const MOUSE_ACTIONS: [(PadMouseAction, &str); 7] = [
    (PadMouseAction::LeftClick, "leftClick"),
    (PadMouseAction::RightClick, "rightClick"),
    (PadMouseAction::MiddleClick, "middleClick"),
    (PadMouseAction::WheelUp, "wheelUp"),
    (PadMouseAction::WheelDown, "wheelDown"),
    (PadMouseAction::WheelLeft, "wheelLeft"),
    (PadMouseAction::WheelRight, "wheelRight"),
];

fn kind_file(binding: &PadBinding) -> KindFile {
    match binding {
        PadBinding::Key { key_code, modifiers } => KindFile::Key { key_code: *key_code, modifiers: *modifiers },
        PadBinding::Modifier(modifier) => KindFile::Modifier { name: modifier_name(*modifier).into() },
        PadBinding::Text(text) => KindFile::Text { text: text.clone() },
        PadBinding::Mouse(action) => {
            let name = MOUSE_ACTIONS.iter().find(|(known, _)| known == action).map_or("leftClick", |(_, name)| name);
            KindFile::Mouse { action: name.into() }
        }
    }
}

/// `None` for a modifier or mouse action this build does not know (the key is dropped, the rest of the row stays).
fn binding(kind: KindFile) -> Option<PadBinding> {
    Some(match kind {
        KindFile::Key { key_code, modifiers } => PadBinding::Key { key_code, modifiers },
        KindFile::Modifier { name } => PadBinding::Modifier(modifier_named(&name)?),
        KindFile::Text { text } => PadBinding::Text(text),
        KindFile::Mouse { action } => PadBinding::Mouse(MOUSE_ACTIONS.iter().find(|(_, name)| *name == action)?.0),
    })
}

/// A key in this file's form (`kind` with its `type`, and `title`), as the fixtures shared with Swift write it; `None` for
/// one this build does not know.
#[cfg(test)]
pub(crate) fn key_from_value(value: serde_json::Value) -> Option<PaletteKey> {
    let file: KeyFile = serde_json::from_value(value).ok()?;
    let mut key = PaletteKey::new(binding(file.kind)?);
    key.title = file.title;
    Some(key)
}

/// The modifier's name in this file and in the fixtures (`control`, `option`, `shift`, `command`).
#[cfg(test)]
pub(crate) fn modifier_file_name(modifier: PadModifier) -> &'static str {
    modifier_name(modifier)
}

impl KeyPaletteLibrary {
    pub fn to_json(&self) -> String {
        let file = LibraryFile {
            custom: self
                .custom
                .iter()
                .map(|preset| PresetFile {
                    id: preset.id,
                    name: preset.name.clone(),
                    keys: preset.keys.iter().map(|key| KeyFile { kind: kind_file(&key.kind), title: key.title.clone() }).collect(),
                })
                .collect(),
            assignments: self
                .assignments
                .iter()
                .map(|(app, assignment)| {
                    (
                        app.clone(),
                        AssignmentFile {
                            preset_id: assignment.preset_id,
                            app_name: assignment.app_name.clone(),
                            is_floating: assignment.is_floating,
                            gamepad_profile_id: assignment.gamepad_profile_id,
                            shows_virtual_gamepad: assignment.shows_virtual_gamepad,
                            sends_controller_directly: assignment.sends_controller_directly,
                            touch_mode: assignment.touch_mode.clone(),
                        },
                    )
                })
                .collect(),
            custom_gamepad_profiles: self
                .custom_gamepad_profiles
                .iter()
                .map(|profile| ProfileFile {
                    id: profile.id,
                    name: profile.name.clone(),
                    bindings: profile.bindings.iter().map(|(control, binding)| (control.id().to_string(), kind_file(binding))).collect(),
                    titles: profile
                        .titles
                        .iter()
                        .filter(|(control, _)| profile.bindings.contains_key(control))
                        .map(|(control, title)| (control.id().to_string(), title.clone()))
                        .collect(),
                })
                .collect(),
            floating_position: [self.floating_position.0, self.floating_position.1],
            is_floating_collapsed: self.is_floating_collapsed,
        };
        serde_json::to_string_pretty(&file).expect("the library serializes")
    }

    /// An error when the text is not a library at all; what a newer or older build wrote around it is tolerated.
    pub fn from_json(text: &str) -> Result<Self, serde_json::Error> {
        let file: LibraryFile = serde_json::from_str(text)?;
        let mut library = Self::default();
        library.set_floating_position((file.floating_position[0], file.floating_position[1]));
        library.is_floating_collapsed = file.is_floating_collapsed;
        Ok(Self {
            floating_position: library.floating_position,
            is_floating_collapsed: library.is_floating_collapsed,
            custom_gamepad_profiles: file
                .custom_gamepad_profiles
                .into_iter()
                .map(|profile| {
                    // A control or a key this build does not know is dropped; the rest of the profile stays.
                    let bindings: std::collections::HashMap<PadControl, PadBinding> = profile
                        .bindings
                        .into_iter()
                        .filter_map(|(control, kind)| Some((PadControl::from_id(&control)?, binding(kind)?)))
                        .collect();
                    let titles = profile
                        .titles
                        .into_iter()
                        .filter_map(|(control, title)| Some((PadControl::from_id(&control)?, title)))
                        .filter(|(control, title)| bindings.contains_key(control) && !title.is_empty())
                        .collect();
                    GamepadProfile { id: profile.id, name: profile.name, bindings, titles, is_built_in: false }
                })
                .collect(),
            custom: file
                .custom
                .into_iter()
                .map(|preset| KeyPalettePreset {
                    id: preset.id,
                    name: preset.name,
                    keys: preset
                        .keys
                        .into_iter()
                        .filter_map(|key| Some(PaletteKey { kind: binding(key.kind)?, title: key.title }))
                        .collect(),
                    is_built_in: false,
                })
                .collect(),
            assignments: file
                .assignments
                .into_iter()
                .map(|(app, assignment)| {
                    (
                        app,
                        KeyPaletteAssignment {
                            preset_id: assignment.preset_id,
                            app_name: assignment.app_name,
                            is_floating: assignment.is_floating,
                            gamepad_profile_id: assignment.gamepad_profile_id,
                            shows_virtual_gamepad: assignment.shows_virtual_gamepad,
                            sends_controller_directly: assignment.sends_controller_directly,
                            touch_mode: assignment.touch_mode,
                        },
                    )
                })
                .collect(),
        })
    }

    /// Writes the file through a temporary one, so that a crash never leaves half a file.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let temporary = path.with_extension("json.tmp");
        std::fs::write(&temporary, self.to_json())?;
        std::fs::rename(&temporary, path)
    }

    /// The saved library; an empty one when there is no file. A file that cannot be read is not lost: it is moved to
    /// `<name>.unreadable` (replacing an older one) and the library starts empty.
    pub fn load(path: &Path) -> Self {
        let Ok(text) = std::fs::read_to_string(path) else { return Self::default() };
        match Self::from_json(&text) {
            Ok(library) => library,
            Err(_) => {
                let _ = std::fs::rename(path, path.with_extension("json.unreadable"));
                Self::default()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library() -> KeyPaletteLibrary {
        let mut library = KeyPaletteLibrary::default();
        let mut keys = vec![
            PaletteKey::special_with(0x35, 0),
            PaletteKey::modifier(PadModifier::Command),
            PaletteKey::text("|"),
            PaletteKey::mouse(PadMouseAction::WheelDown),
            PaletteKey::combination(dm_core::keymap::flags::CONTROL, 'c').unwrap(),
        ];
        keys[0].title = Some("Esc!".into());
        let preset = KeyPalettePreset::custom("Mine", keys);
        let id = preset.id;
        library.custom.push(preset);
        library.assign(id, "com.apple.Terminal", "Terminal");
        library.set_floating(true, "com.apple.Terminal", "Terminal");
        library.assign(KeyPalettePreset::CODE_EDITOR_ID, "name:Notepad", "Notepad");
        library.assignments.get_mut("name:Notepad").unwrap().touch_mode = Some("trackpad".into());
        library.set_floating_position((0.2, 0.3));
        library.is_floating_collapsed = true;
        let profile = library.duplicate_gamepad_profile(GamepadProfile::NOVEL_GAME_ID, "Pad").unwrap().id;
        library.bind_gamepad_control(profile, PadControl::A, Some(PaletteKey::new(PadBinding::Modifier(PadModifier::Option))));
        library.bind_gamepad_control(profile, PadControl::LeftTrigger, Some(PaletteKey::new(PadBinding::Mouse(PadMouseAction::WheelDown))));
        library.assign_gamepad_profile(profile, "com.apple.Terminal", "Terminal");
        library.set_sends_controller_directly(true, "name:Notepad", "Notepad");
        library
    }

    /// A binding as an entry of `Tests/Fixtures/client/built-in-presets.json` (the Swift `BuiltInPresetsTableTests.entry`).
    fn table_entry(binding: &PadBinding, title: Option<&str>) -> serde_json::Value {
        let mut entry = match binding {
            PadBinding::Key { key_code, modifiers } => serde_json::json!({"key": key_code, "modifiers": modifiers}),
            PadBinding::Modifier(modifier) => serde_json::json!({"modifier": modifier_name(*modifier)}),
            PadBinding::Text(text) => serde_json::json!({"text": text}),
            PadBinding::Mouse(action) => {
                serde_json::json!({"mouse": MOUSE_ACTIONS.iter().find(|(known, _)| known == action).unwrap().1})
            }
        };
        if let Some(title) = title {
            entry["title"] = title.into();
        }
        entry
    }

    /// The built-in presets and profiles are the Swift ones (P-built-in-presets): the table is written by the Swift
    /// `BuiltInPresetsTableTests` with `DM_UPDATE_FIXTURES=1`.
    #[test]
    fn the_built_in_presets_and_profiles_are_the_apple_ones() {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/client/built-in-presets.json");
        let table: serde_json::Value = serde_json::from_str(text).unwrap();
        let presets: Vec<_> = KeyPalettePreset::built_ins().iter().map(|preset| serde_json::json!({
            "id": preset.id.to_string().to_uppercase(),
            "name": preset.name,
            "keys": preset.keys.iter().map(|key| table_entry(&key.kind, key.title.as_deref())).collect::<Vec<_>>(),
        })).collect();
        assert_eq!(serde_json::Value::Array(presets), table["keyPalettePresets"]);
        let profiles: Vec<_> = GamepadProfile::built_ins().iter().map(|profile| serde_json::json!({
            "id": profile.id.to_string().to_uppercase(),
            "name": profile.name,
            "bindings": profile.bindings.iter()
                .map(|(control, binding)| (control.id().to_string(), table_entry(binding, None)))
                .collect::<serde_json::Map<_, _>>(),
        })).collect();
        assert_eq!(serde_json::Value::Array(profiles), table["gamepadProfiles"]);
    }

    fn folder(name: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("dm-key-palette-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn a_library_comes_back_from_its_json() {
        let library = library();
        assert_eq!(KeyPaletteLibrary::from_json(&library.to_json()).unwrap(), library);
    }

    #[test]
    fn a_file_is_saved_and_loaded_without_a_leftover() {
        let directory = folder("saved");
        let path = directory.join("nested").join("key_palette.json");
        assert_eq!(KeyPaletteLibrary::load(&path), KeyPaletteLibrary::default(), "no file yet");
        let library = library();
        library.save(&path).unwrap();
        assert!(!path.with_extension("json.tmp").exists());
        assert_eq!(KeyPaletteLibrary::load(&path), library);
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn a_file_with_fields_missing_or_unknown_still_reads() {
        let text = r#"{
            "custom":[{"id":"6d9c8a1e-0000-4000-8000-0000000000aa","name":"Old","keys":[
                {"kind":{"type":"key","keyCode":53}},
                {"kind":{"type":"modifier","name":"hyper"}},
                {"kind":{"type":"mouse","action":"teleport"}},
                {"kind":{"type":"text","text":"~"},"title":"tilde"}],"aFutureKey":1}],
            "assignments":{"app.one":{"presetID":"6d9c8a1e-0000-4000-8000-0000000000aa"}},
            "aFutureKey":true}"#;
        let library = KeyPaletteLibrary::from_json(text).unwrap();
        let keys = &library.custom[0].keys;
        assert_eq!(keys.len(), 2, "keys of a kind this build does not know are dropped");
        assert_eq!(keys[1].cap_title(), "tilde");
        let assignment = &library.assignments["app.one"];
        assert!(!assignment.is_floating && assignment.gamepad_profile_id.is_none() && assignment.touch_mode.is_none());
        assert_eq!(assignment.app_name, "");
        assert!(library.custom_gamepad_profiles.is_empty(), "a file from before the controller profiles has none");
        assert!(!assignment.sends_controller_directly);
        assert_eq!(library.floating_position, (0.5, 0.9), "a file from before the bar floated has the default place");
        assert!(!library.is_floating_collapsed);
    }

    #[test]
    fn the_on_screen_pad_choice_survives_a_round_trip_and_an_older_file_does_not_show_it() {
        let text = r#"{"assignments":{"app.one":{"presetID":"6d9c8a1e-0000-4000-8000-000000000001","showsVirtualGamepad":true},
                           "app.two":{"presetID":"6d9c8a1e-0000-4000-8000-000000000001"}}}"#;
        let library = KeyPaletteLibrary::from_json(text).unwrap();
        assert!(library.shows_virtual_gamepad("app.one") && !library.shows_virtual_gamepad("app.two"));
        let again = KeyPaletteLibrary::from_json(&library.to_json()).unwrap();
        assert!(again.shows_virtual_gamepad("app.one") && !again.shows_virtual_gamepad("app.two"));
        assert!(library.to_json().contains("showsVirtualGamepad"));
    }

    #[test]
    fn a_profiles_titles_survive_the_file_and_an_older_file_has_none() {
        let mut library = KeyPaletteLibrary::default();
        let id = library.duplicate_gamepad_profile(GamepadProfile::WASD_ID, "Mine").unwrap().id;
        let mut key = PaletteKey::new(PadBinding::key(36));
        key.title = Some("Go".into());
        assert!(library.bind_gamepad_control(id, PadControl::A, Some(key.clone())));
        let text = library.to_json();
        assert!(text.contains("\"titles\""));
        let again = KeyPaletteLibrary::from_json(&text).unwrap();
        assert_eq!(again.gamepad_profile(id).unwrap().key(PadControl::A), Some(key));
        assert_eq!(again.gamepad_profile(id).unwrap().key(PadControl::B).unwrap().title, None);
        // A file written before the titles were kept reads as before; a title of an unbound control is dropped.
        let old = r#"{"customGamepadProfiles":[{"id":"6d9c8a1e-0000-4000-8000-0000000000bb","name":"P",
            "bindings":{"a":{"type":"key","keyCode":36}}}]}"#;
        let profile = KeyPaletteLibrary::from_json(old).unwrap().custom_gamepad_profiles.remove(0);
        assert_eq!(profile.key(PadControl::A), Some(PaletteKey::new(PadBinding::key(36))));
        let stray = r#"{"customGamepadProfiles":[{"id":"6d9c8a1e-0000-4000-8000-0000000000bb","name":"P",
            "bindings":{"a":{"type":"key","keyCode":36}},"titles":{"a":"Go","b":"Back","pedal":"P"}}]}"#;
        let profile = KeyPaletteLibrary::from_json(stray).unwrap().custom_gamepad_profiles.remove(0);
        assert_eq!(profile.titles.len(), 1);
        assert_eq!(profile.key(PadControl::A).unwrap().title.as_deref(), Some("Go"));
    }

    #[test]
    fn a_profile_drops_what_this_build_does_not_know() {
        let text = r#"{"customGamepadProfiles":[{"id":"6d9c8a1e-0000-4000-8000-0000000000bb","name":"P","bindings":{
                "a":{"type":"key","keyCode":36},"leftShoulder":{"type":"modifier","name":"hyper"},"pedal":{"type":"text","text":"x"}}}],
            "assignments":{"app.one":{"presetID":"6d9c8a1e-0000-4000-8000-000000000001","sendsControllerDirectly":true},
                           "app.two":{"presetID":"6d9c8a1e-0000-4000-8000-000000000001","sendsControllerDirectly":false}}}"#;
        let library = KeyPaletteLibrary::from_json(text).unwrap();
        let profile = &library.custom_gamepad_profiles[0];
        assert_eq!(profile.bindings.len(), 1);
        assert_eq!(profile.bindings[&PadControl::A], PadBinding::key(36));
        assert!(library.assignments["app.one"].sends_controller_directly);
        assert!(!library.assignments["app.two"].sends_controller_directly, "a file written by an earlier build has `false`");
    }

    #[test]
    fn a_floating_position_outside_the_screen_in_a_file_is_held_inside_it() {
        let library = KeyPaletteLibrary::from_json(r#"{"floatingPosition":[3.0,-1.0]}"#).unwrap();
        assert_eq!(library.floating_position, (1.0, 0.0));
    }

    #[test]
    fn a_file_that_cannot_be_read_is_set_aside_and_the_library_starts_empty() {
        let directory = folder("broken");
        let path = directory.join("key_palette.json");
        std::fs::write(&path, "{ not json").unwrap();
        assert_eq!(KeyPaletteLibrary::load(&path), KeyPaletteLibrary::default());
        assert!(!path.exists());
        assert_eq!(std::fs::read_to_string(path.with_extension("json.unreadable")).unwrap(), "{ not json");
        std::fs::remove_dir_all(&directory).unwrap();
    }
}

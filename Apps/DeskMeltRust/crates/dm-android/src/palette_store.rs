//! The key palette library of this device (A-18a): which preset each remote app uses, and the user's own presets, kept in
//! `key_palette.json` next to `settings.json`. One store serves every connection, so that an app has the same bar on every
//! server.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use dm_client_core::gamepad_keys::{GamepadProfile, PadControl};
use dm_client_core::key_palette::{KeyPaletteAssignment, KeyPaletteLibrary, KeyPalettePreset, PaletteKey, TOUCH_MODE_ONE_FINGER, TOUCH_MODE_TRACKPAD};
use uuid::Uuid;

pub struct PaletteStore {
    /// `None`: kept in memory only (tests, a session without a settings store).
    path: Option<PathBuf>,
    library: Mutex<KeyPaletteLibrary>,
}

impl PaletteStore {
    /// `directory` is the app's private files folder; the file is `key_palette.json` in it.
    pub fn open(directory: &Path) -> Self {
        let path = directory.join("key_palette.json");
        let library = KeyPaletteLibrary::load(&path);
        Self { path: Some(path), library: Mutex::new(library) }
    }

    pub fn in_memory() -> Self {
        Self { path: None, library: Mutex::default() }
    }

    /// The preset the app uses (the standard one when none is remembered).
    pub fn preset_for_app(&self, app: &str) -> KeyPalettePreset {
        self.library.lock().expect("palette library").preset_for_app(app)
    }

    /// Changes the library and writes the file (a failed write leaves the change in memory until the app is closed).
    fn edit<R>(&self, change: impl FnOnce(&mut KeyPaletteLibrary) -> R) -> R {
        let mut library = self.library.lock().expect("palette library");
        let result = change(&mut library);
        if let Some(path) = &self.path {
            let _ = library.save(path);
        }
        result
    }

    /// Gives the app the preset after the one it has, round the built-in and the user's presets, and remembers it.
    pub fn choose_next(&self, app: &str, app_name: &str) -> KeyPalettePreset {
        self.edit(|library| {
            let presets = library.presets();
            let current = library.preset_for_app(app).id;
            let index = presets.iter().position(|preset| preset.id == current).map_or(0, |index| (index + 1) % presets.len());
            let next = presets[index].clone();
            library.assign(next.id, app, app_name);
            next
        })
    }

    /// Gives the app a preset. False for an unknown preset (nothing changes).
    pub fn choose(&self, app: &str, app_name: &str, preset_id: Uuid) -> bool {
        self.edit(|library| {
            if library.preset(preset_id).is_none() {
                return false;
            }
            library.assign(preset_id, app, app_name);
            true
        })
    }

    /// Whether the app's bar floats over the window.
    pub fn is_floating(&self, app: &str) -> bool {
        self.library.lock().expect("palette library").is_floating(app)
    }

    pub fn set_floating(&self, app: &str, app_name: &str, is_floating: bool) {
        self.edit(|library| library.set_floating(is_floating, app, app_name));
    }

    /// Where the floating bar was left (fractions of its area) and whether it is folded.
    pub fn floating_layout(&self) -> ((f64, f64), bool) {
        let library = self.library.lock().expect("palette library");
        (library.floating_position, library.is_floating_collapsed)
    }

    pub fn set_floating_position(&self, position: (f64, f64)) {
        self.edit(|library| library.set_floating_position(position));
    }

    pub fn set_floating_collapsed(&self, is_collapsed: bool) {
        self.edit(|library| library.is_floating_collapsed = is_collapsed);
    }

    /// The built-in presets, then the user's.
    pub fn presets(&self) -> Vec<KeyPalettePreset> {
        self.library.lock().expect("palette library").presets()
    }

    pub fn preset(&self, id: Uuid) -> Option<KeyPalettePreset> {
        self.library.lock().expect("palette library").preset(id)
    }

    /// A copy of a preset for the user to change, placed after the user's other presets.
    pub fn duplicate(&self, id: Uuid, name: &str) -> Option<KeyPalettePreset> {
        self.edit(|library| library.duplicate(id, name))
    }

    pub fn delete(&self, id: Uuid) {
        self.edit(|library| library.delete(id));
    }

    /// Changes one of the user's presets (a built-in preset or an unknown one stays as it is). Whether it changed.
    fn change_preset(&self, id: Uuid, change: impl FnOnce(&mut KeyPalettePreset) -> bool) -> bool {
        self.edit(|library| {
            let Some(mut preset) = library.preset(id).filter(|preset| !preset.is_built_in) else { return false };
            change(&mut preset) && library.update(preset)
        })
    }

    pub fn rename(&self, id: Uuid, name: &str) -> bool {
        self.change_preset(id, |preset| {
            preset.name = name.into();
            true
        })
    }

    pub fn add_key(&self, id: Uuid, key: PaletteKey) -> bool {
        self.change_preset(id, |preset| {
            preset.keys.push(key);
            true
        })
    }

    /// Puts `key` (with its title) in the place of the key at `index`.
    pub fn replace_key(&self, id: Uuid, index: usize, key: PaletteKey) -> bool {
        self.change_preset(id, |preset| match preset.keys.get_mut(index) {
            Some(existing) => {
                *existing = key;
                true
            }
            None => false,
        })
    }

    pub fn remove_key(&self, id: Uuid, index: usize) -> bool {
        self.change_preset(id, |preset| {
            if index >= preset.keys.len() {
                return false;
            }
            preset.keys.remove(index);
            true
        })
    }

    /// Takes the key at `from` and puts it at `to` (its place after the move).
    pub fn move_key(&self, id: Uuid, from: usize, to: usize) -> bool {
        self.change_preset(id, |preset| {
            if from >= preset.keys.len() || to >= preset.keys.len() || from == to {
                return false;
            }
            let key = preset.keys.remove(from);
            preset.keys.insert(to, key);
            true
        })
    }

    // MARK: Touch mode

    /// The touch mode chosen for the app: trackpad (true) or touch (false); none when the app follows the default.
    pub fn touch_override(&self, app: &str) -> Option<bool> {
        self.library.lock().expect("palette library").touch_mode(app).map(|mode| mode == TOUCH_MODE_TRACKPAD)
    }

    /// Chooses the touch mode of the app; none removes the choice (the app follows the default again).
    pub fn set_touch_override(&self, app: &str, app_name: &str, is_trackpad: Option<bool>) {
        let mode = is_trackpad.map(|is_trackpad| if is_trackpad { TOUCH_MODE_TRACKPAD } else { TOUCH_MODE_ONE_FINGER });
        self.edit(|library| library.set_touch_mode(mode, app, app_name));
    }

    // MARK: Game controller profiles

    /// The built-in profiles, then the user's.
    pub fn gamepad_profiles(&self) -> Vec<GamepadProfile> {
        self.library.lock().expect("palette library").gamepad_profiles()
    }

    pub fn gamepad_profile(&self, id: Uuid) -> Option<GamepadProfile> {
        self.library.lock().expect("palette library").gamepad_profile(id)
    }

    /// The profile the app uses (the default one when none is remembered).
    pub fn gamepad_profile_for_app(&self, app: &str) -> GamepadProfile {
        self.library.lock().expect("palette library").gamepad_profile_for_app(app)
    }

    /// Gives the app a profile. False for an unknown profile (nothing changes).
    pub fn choose_gamepad_profile(&self, app: &str, app_name: &str, id: Uuid) -> bool {
        self.edit(|library| {
            if library.gamepad_profile(id).is_none() {
                return false;
            }
            library.assign_gamepad_profile(id, app, app_name);
            true
        })
    }

    /// Whether the on-screen game pad is shown over the app's windows.
    pub fn shows_virtual_gamepad(&self, app: &str) -> bool {
        self.library.lock().expect("palette library").shows_virtual_gamepad(app)
    }

    pub fn set_shows_virtual_gamepad(&self, app: &str, app_name: &str, is_shown: bool) {
        self.edit(|library| library.set_shows_virtual_gamepad(is_shown, app, app_name));
    }

    /// Whether the app gets the pad as the server's virtual controller (true) or as keys (false, until it is chosen).
    pub fn sends_controller_directly(&self, app: &str) -> bool {
        self.library.lock().expect("palette library").sends_controller_directly(app)
    }

    pub fn set_sends_controller_directly(&self, app: &str, app_name: &str, is_direct: bool) {
        self.edit(|library| library.set_sends_controller_directly(is_direct, app, app_name));
    }

    pub fn duplicate_gamepad_profile(&self, id: Uuid, name: &str) -> Option<GamepadProfile> {
        self.edit(|library| library.duplicate_gamepad_profile(id, name))
    }

    pub fn delete_gamepad_profile(&self, id: Uuid) {
        self.edit(|library| library.delete_gamepad_profile(id));
    }

    /// Renames one of the user's profiles. False for a built-in or unknown one.
    pub fn rename_gamepad_profile(&self, id: Uuid, name: &str) -> bool {
        self.edit(|library| {
            let Some(mut profile) = library.gamepad_profile(id).filter(|profile| !profile.is_built_in) else { return false };
            profile.name = name.into();
            library.update_gamepad_profile(profile)
        })
    }

    /// Binds a control of one of the user's profiles to a key (with its title), or to nothing. False for a built-in or
    /// unknown profile.
    pub fn bind_gamepad_control(&self, id: Uuid, control: PadControl, key: Option<PaletteKey>) -> bool {
        self.edit(|library| library.bind_gamepad_control(id, control, key))
    }

    /// What each remote app remembers, by the app's name.
    pub fn assignments(&self) -> Vec<(String, KeyPaletteAssignment)> {
        let library = self.library.lock().expect("palette library");
        let mut entries: Vec<(String, KeyPaletteAssignment)> =
            library.assignments.iter().map(|(app, assignment)| (app.clone(), assignment.clone())).collect();
        entries.sort_by(|a, b| a.1.app_name.to_lowercase().cmp(&b.1.app_name.to_lowercase()).then_with(|| a.0.cmp(&b.0)));
        entries
    }

    pub fn remove_assignment(&self, app: &str) {
        self.edit(|library| library.remove_assignment(app));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dm_client_core::gamepad_keys::PadBinding;

    fn folder(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("deskmelt-palette-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn an_app_without_a_choice_has_the_standard_preset() {
        let store = PaletteStore::in_memory();
        assert_eq!(store.preset_for_app("com.apple.Terminal").id, KeyPalettePreset::STANDARD_ID);
    }

    #[test]
    fn choosing_goes_round_the_presets_and_each_app_keeps_its_own() {
        let store = PaletteStore::in_memory();
        assert_eq!(store.choose_next("app.one", "One").id, KeyPalettePreset::TERMINAL_ID);
        assert_eq!(store.choose_next("app.one", "One").id, KeyPalettePreset::NOVEL_GAME_ID);
        assert_eq!(store.preset_for_app("app.one").id, KeyPalettePreset::NOVEL_GAME_ID);
        assert_eq!(store.preset_for_app("app.two").id, KeyPalettePreset::STANDARD_ID);
        store.choose_next("app.one", "One");
        assert_eq!(store.choose_next("app.one", "One").id, KeyPalettePreset::STANDARD_ID, "round again");
    }

    #[test]
    fn a_choice_is_kept_after_the_app_starts_again() {
        let directory = folder("kept");
        let store = PaletteStore::open(&directory);
        store.choose_next("app.one", "One");
        store.choose_next("app.one", "One");
        let again = PaletteStore::open(&directory);
        assert_eq!(again.preset_for_app("app.one").id, KeyPalettePreset::NOVEL_GAME_ID);
        assert_eq!(again.preset_for_app("app.other").id, KeyPalettePreset::STANDARD_ID);
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn a_library_with_a_preset_of_the_users_is_chosen_after_the_built_in_ones() {
        let directory = folder("custom");
        let mut library = KeyPaletteLibrary::default();
        let own = library.duplicate(KeyPalettePreset::TERMINAL_ID, "Mine").unwrap();
        library.assign(KeyPalettePreset::CODE_EDITOR_ID, "app.one", "One");
        library.save(&directory.join("key_palette.json")).unwrap();
        let store = PaletteStore::open(&directory);
        assert_eq!(store.choose_next("app.one", "One").id, own.id);
        assert_eq!(store.choose_next("app.one", "One").id, KeyPalettePreset::STANDARD_ID);
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn a_users_preset_can_be_renamed_extended_reordered_and_shortened() {
        let store = PaletteStore::in_memory();
        let id = store.duplicate(KeyPalettePreset::STANDARD_ID, "Mine").unwrap().id;
        let first = store.preset(id).unwrap().keys[0].clone();
        let count = store.preset(id).unwrap().keys.len();
        assert!(store.rename(id, "Renamed"));
        assert!(store.add_key(id, PaletteKey::text("|")));
        assert_eq!(store.preset(id).unwrap().keys.len(), count + 1);
        assert_eq!(store.preset(id).unwrap().name, "Renamed");
        assert!(store.move_key(id, 0, 2));
        assert_eq!(store.preset(id).unwrap().keys[2], first);
        assert!(store.remove_key(id, 2));
        assert_eq!(store.preset(id).unwrap().keys.len(), count);
        assert!(!store.remove_key(id, 99));
        assert!(!store.move_key(id, 0, 99) && !store.move_key(id, 3, 3));
        let mut titled = PaletteKey::text("ls\n");
        titled.title = Some("ls".into());
        let second = store.preset(id).unwrap().keys[1].clone();
        assert!(store.replace_key(id, 0, titled.clone()));
        assert_eq!(store.preset(id).unwrap().keys[0], titled);
        assert_eq!(store.preset(id).unwrap().keys[1], second, "the other keys stay");
        assert_eq!(store.preset(id).unwrap().keys.len(), count);
        assert!(!store.replace_key(id, 99, PaletteKey::text("x")));
    }

    #[test]
    fn a_built_in_preset_cannot_be_changed_but_can_be_copied() {
        let store = PaletteStore::in_memory();
        assert!(!store.rename(KeyPalettePreset::STANDARD_ID, "Hacked"));
        assert!(!store.add_key(KeyPalettePreset::STANDARD_ID, PaletteKey::text("x")));
        assert!(!store.remove_key(KeyPalettePreset::STANDARD_ID, 0));
        assert!(!store.replace_key(KeyPalettePreset::STANDARD_ID, 0, PaletteKey::text("x")));
        assert_eq!(store.preset(KeyPalettePreset::STANDARD_ID).unwrap().name, "Standard");
        assert!(store.duplicate(KeyPalettePreset::TERMINAL_ID, "Mine").is_some());
        assert_eq!(store.presets().len(), 5);
    }

    #[test]
    fn deleting_a_preset_returns_the_app_to_the_standard_one_and_the_edits_are_kept() {
        let directory = folder("edits");
        let store = PaletteStore::open(&directory);
        let id = store.duplicate(KeyPalettePreset::TERMINAL_ID, "Mine").unwrap().id;
        store.rename(id, "Kept");
        assert_eq!(store.choose_next("app.one", "One").id, KeyPalettePreset::TERMINAL_ID);
        store.choose_next("app.one", "One");
        store.choose_next("app.one", "One");
        store.choose_next("app.one", "One");
        assert_eq!(store.preset_for_app("app.one").id, id);
        assert_eq!(PaletteStore::open(&directory).preset(id).unwrap().name, "Kept");
        store.delete(id);
        assert_eq!(store.preset_for_app("app.one").id, KeyPalettePreset::STANDARD_ID);
        assert!(store.assignments().is_empty(), "an app with nothing else remembered is forgotten");
        assert!(PaletteStore::open(&directory).preset(id).is_none());
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn the_assignments_are_listed_by_app_name_and_can_be_removed() {
        let store = PaletteStore::in_memory();
        store.choose_next("com.b", "bravo");
        store.choose_next("com.a", "Alpha");
        store.choose_next("com.c", "Charlie");
        assert_eq!(store.assignments().iter().map(|(_, a)| a.app_name.as_str()).collect::<Vec<_>>(), ["Alpha", "bravo", "Charlie"]);
        store.remove_assignment("com.b");
        assert_eq!(store.assignments().len(), 2);
        assert_eq!(store.preset_for_app("com.b").id, KeyPalettePreset::STANDARD_ID);
    }

    #[test]
    fn a_chosen_preset_is_remembered_and_an_unknown_one_is_refused() {
        let store = PaletteStore::in_memory();
        assert!(store.choose("app.one", "One", KeyPalettePreset::CODE_EDITOR_ID));
        assert_eq!(store.preset_for_app("app.one").id, KeyPalettePreset::CODE_EDITOR_ID);
        assert!(!store.choose("app.one", "One", Uuid::new_v4()));
        assert_eq!(store.preset_for_app("app.one").id, KeyPalettePreset::CODE_EDITOR_ID);
    }

    #[test]
    fn floating_is_per_app_and_the_bars_place_and_fold_are_the_devices() {
        let directory = folder("floating");
        let store = PaletteStore::open(&directory);
        assert!(!store.is_floating("app.one"));
        assert_eq!(store.floating_layout(), ((0.5, 0.9), false));
        store.set_floating("app.one", "One", true);
        store.set_floating_position((0.1, 0.2));
        store.set_floating_collapsed(true);
        assert!(store.is_floating("app.one") && !store.is_floating("app.two"));
        let again = PaletteStore::open(&directory);
        assert!(again.is_floating("app.one"));
        assert_eq!(again.floating_layout(), ((0.1, 0.2), true));
        again.set_floating("app.one", "One", false);
        assert!(!again.is_floating("app.one"));
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn an_app_uses_the_profile_chosen_for_it_and_the_choice_is_kept() {
        let directory = folder("profiles");
        let store = PaletteStore::open(&directory);
        assert_eq!(store.gamepad_profile_for_app("app.one").id, GamepadProfile::ARROW_KEYS_ID);
        assert!(store.choose_gamepad_profile("app.one", "One", GamepadProfile::WASD_ID));
        assert!(!store.choose_gamepad_profile("app.one", "One", Uuid::new_v4()));
        assert_eq!(PaletteStore::open(&directory).gamepad_profile_for_app("app.one").id, GamepadProfile::WASD_ID);
        assert_eq!(store.gamepad_profile_for_app("app.two").id, GamepadProfile::ARROW_KEYS_ID);
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn a_users_profile_is_edited_in_the_store_and_a_built_in_one_is_not() {
        let store = PaletteStore::in_memory();
        let id = store.duplicate_gamepad_profile(GamepadProfile::ARROW_KEYS_ID, "Mine").unwrap().id;
        assert!(store.rename_gamepad_profile(id, "Renamed"));
        assert_eq!(store.gamepad_profile(id).unwrap().name, "Renamed");
        assert!(store.bind_gamepad_control(id, PadControl::A, Some(PaletteKey::new(PadBinding::key(0x24)))));
        assert_eq!(store.gamepad_profile(id).unwrap().bindings[&PadControl::A], PadBinding::key(0x24));
        assert!(!store.rename_gamepad_profile(GamepadProfile::WASD_ID, "Hacked"));
        assert!(!store.bind_gamepad_control(GamepadProfile::WASD_ID, PadControl::A, None));
        assert_eq!(store.gamepad_profiles().len(), 4);
        store.choose_gamepad_profile("app.one", "One", id);
        store.delete_gamepad_profile(id);
        assert_eq!(store.gamepad_profile_for_app("app.one").id, GamepadProfile::ARROW_KEYS_ID);
    }

    #[test]
    fn the_pad_goes_as_keys_until_a_controller_is_chosen() {
        let store = PaletteStore::in_memory();
        assert!(!store.sends_controller_directly("app.one"));
        store.set_sends_controller_directly("app.one", "One", true);
        assert!(store.sends_controller_directly("app.one"));
        assert!(!store.sends_controller_directly("app.two"));
        store.set_sends_controller_directly("app.one", "One", false);
        assert!(!store.sends_controller_directly("app.one"));
    }

    #[test]
    fn a_touch_mode_is_chosen_per_app_kept_and_removed() {
        let directory = folder("touch");
        let store = PaletteStore::open(&directory);
        assert_eq!(store.touch_override("app.one"), None);
        store.set_touch_override("app.one", "One", Some(true));
        store.set_touch_override("app.two", "Two", Some(false));
        let again = PaletteStore::open(&directory);
        assert_eq!(again.touch_override("app.one"), Some(true));
        assert_eq!(again.touch_override("app.two"), Some(false));
        assert_eq!(again.touch_override("app.three"), None);
        again.set_touch_override("app.one", "One", None);
        assert_eq!(again.touch_override("app.one"), None);
        std::fs::remove_dir_all(&directory).unwrap();
    }
}

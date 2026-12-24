//! `DMInput/KeyPalette.swift` and `Apps/DeskMeltiOS/KeyPaletteController.swift`: the row of keys a software keyboard lacks
//! (Escape, Tab, Control, the arrows, shortcuts), as a model. A key is a [`PadBinding`] (the game controller's profiles
//! bind the same kinds), a preset a named row of them, and [`ModifierLatch`] the state of the modifier keys: a tap makes
//! one apply to the next key, a second tap soon after holds it down.

use std::collections::BTreeMap;

use dm_core::keymap::flags;
use dm_protocol::{InputEvent, NormalizedPoint};
use uuid::Uuid;

use crate::gamepad_keys::{GamepadProfile, PadBinding, PadControl, PadModifier, PadMouseAction, ansi_key};

const ESCAPE: u16 = 0x35;
const TAB: u16 = 0x30;
const RETURN: u16 = 0x24;
const SPACE: u16 = 0x31;
const LEFT: u16 = 0x7B;
const RIGHT: u16 = 0x7C;
const DOWN: u16 = 0x7D;
const UP: u16 = 0x7E;
const HOME: u16 = 0x73;
const END: u16 = 0x77;
const PAGE_UP: u16 = 0x74;
const PAGE_DOWN: u16 = 0x79;
const DELETE: u16 = 0x33;
const FORWARD_DELETE: u16 = 0x75;
const FUNCTION_KEYS: [u16; 12] = [0x7A, 0x78, 0x63, 0x76, 0x60, 0x61, 0x62, 0x64, 0x65, 0x6D, 0x67, 0x6F];

/// The characters the editor offers as keys (`ANSIKeyCharacters.offeredCharacters`): letters, digits and punctuation of a US
/// keyboard.
pub const OFFERED_CHARACTERS: &str = r"abcdefghijklmnopqrstuvwxyz0123456789-=[]\;',./`";

/// The keys that are not characters, with their English names (`KeyPaletteSpecialKey`), in the order the editor lists them.
pub fn special_keys() -> Vec<(u16, String)> {
    let mut keys: Vec<(u16, String)> = [
        (ESCAPE, "Escape"),
        (TAB, "Tab"),
        (RETURN, "Return"),
        (DELETE, "Delete"),
        (FORWARD_DELETE, "Forward Delete"),
        (SPACE, "Space"),
        (LEFT, "Left Arrow"),
        (RIGHT, "Right Arrow"),
        (UP, "Up Arrow"),
        (DOWN, "Down Arrow"),
        (HOME, "Home"),
        (END, "End"),
        (PAGE_UP, "Page Up"),
        (PAGE_DOWN, "Page Down"),
    ]
    .into_iter()
    .map(|(code, name)| (code, name.to_string()))
    .collect();
    keys.extend(FUNCTION_KEYS.iter().enumerate().map(|(index, &code)| (code, format!("F{}", index + 1))));
    keys
}

/// What the cap of a key that is not a character shows (`KeyPaletteSpecialKey.cap`).
fn special_cap(key_code: u16) -> Option<String> {
    Some(
        match key_code {
            ESCAPE => "esc",
            TAB => "⇥",
            RETURN => "↩",
            DELETE => "⌫",
            FORWARD_DELETE => "⌦",
            SPACE => "␣",
            LEFT => "←",
            RIGHT => "→",
            UP => "↑",
            DOWN => "↓",
            HOME => "↖",
            END => "↘",
            PAGE_UP => "⇞",
            PAGE_DOWN => "⇟",
            _ => {
                let index = FUNCTION_KEYS.iter().position(|&code| code == key_code)?;
                return Some(format!("F{}", index + 1));
            }
        }
        .to_string(),
    )
}

/// The key cap for a key code: a special key, a letter (in capitals), or `#code`.
fn cap_for_key_code(key_code: u16) -> String {
    if let Some(cap) = special_cap(key_code) {
        return cap;
    }
    OFFERED_CHARACTERS
        .chars()
        .find(|&character| ansi_key(character) == Some((key_code, false)))
        .map(|character| character.to_uppercase().to_string())
        .unwrap_or_else(|| format!("#{key_code}"))
}

/// One key of the bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaletteKey {
    pub kind: PadBinding,
    /// What the cap shows instead of the generated title, when set.
    pub title: Option<String>,
}

impl PaletteKey {
    pub fn new(kind: PadBinding) -> Self {
        Self { kind, title: None }
    }

    pub fn special(key_code: u16) -> Self {
        Self::new(PadBinding::key(key_code))
    }

    pub fn special_with(key_code: u16, modifiers: u64) -> Self {
        Self::new(PadBinding::Key { key_code, modifiers })
    }

    pub fn modifier(modifier: PadModifier) -> Self {
        Self::new(PadBinding::Modifier(modifier))
    }

    pub fn text(text: &str) -> Self {
        Self::new(PadBinding::Text(text.to_string()))
    }

    pub fn mouse(action: PadMouseAction) -> Self {
        Self::new(PadBinding::Mouse(action))
    }

    /// The key of a character with modifiers (⌃ and "c" is ⌃C), or `None` when the character has no key.
    pub fn combination(modifiers: u64, character: char) -> Option<Self> {
        let (key_code, needs_shift) = ansi_key(character)?;
        Some(Self::special_with(key_code, modifiers | if needs_shift { flags::SHIFT } else { 0 }))
    }

    /// What the cap shows: the title when there is one, else the modifiers and the key (`⌃C`, `esc`, `⇧⇥`). A mouse
    /// action has its English name here (the app translates it).
    pub fn cap_title(&self) -> String {
        if let Some(title) = self.title.as_ref().filter(|title| !title.is_empty()) {
            return title.clone();
        }
        match &self.kind {
            PadBinding::Modifier(modifier) => modifier.symbol().to_string(),
            PadBinding::Text(text) => text.clone(),
            PadBinding::Mouse(action) => action.english_name().to_string(),
            PadBinding::Key { key_code, modifiers } => {
                let symbols: String =
                    PadModifier::ALL.iter().filter(|modifier| modifiers & modifier.mask() != 0).map(|modifier| modifier.symbol()).collect();
                format!("{symbols}{}", cap_for_key_code(*key_code))
            }
        }
    }

    /// What a screen reader or a list says: the title when there is one, else the parts in words (`Control Option C`,
    /// `Escape`, `Scroll Up`). The parts are English names, which the app translates one by one.
    pub fn spoken_parts(&self) -> Vec<String> {
        match &self.kind {
            PadBinding::Modifier(modifier) => vec![modifier.english_name().to_string()],
            PadBinding::Text(text) => vec![text.clone()],
            PadBinding::Mouse(action) => vec![action.english_name().to_string()],
            PadBinding::Key { key_code, modifiers } => {
                let mut parts: Vec<String> = PadModifier::ALL
                    .iter()
                    .filter(|modifier| modifiers & modifier.mask() != 0)
                    .map(|modifier| modifier.english_name().to_string())
                    .collect();
                parts.push(
                    special_keys().into_iter().find(|(code, _)| code == key_code).map_or_else(|| cap_for_key_code(*key_code), |(_, name)| name),
                );
                parts
            }
        }
    }

    /// Whether keeping it pressed repeats it (moving and deleting; the wheel).
    pub fn repeats(&self) -> bool {
        match &self.kind {
            PadBinding::Key { key_code, .. } => {
                matches!(*key_code, LEFT | RIGHT | UP | DOWN | DELETE | FORWARD_DELETE | PAGE_UP | PAGE_DOWN | SPACE)
            }
            PadBinding::Mouse(action) => action.repeats(),
            PadBinding::Modifier(_) | PadBinding::Text(_) => false,
        }
    }
}

/// A named row of keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyPalettePreset {
    pub id: Uuid,
    /// For a built-in preset, its English name, which the app translates.
    pub name: String,
    pub keys: Vec<PaletteKey>,
    pub is_built_in: bool,
}

impl KeyPalettePreset {
    // Fixed identities (the iPad's `KeyPalettePreset.standardID` and the others), so that what is assigned to an app
    // survives updates of the built-in rows.
    pub const STANDARD_ID: Uuid = Uuid::from_u128(0x6D9C8A1E_0000_4000_8000_000000000001);
    pub const TERMINAL_ID: Uuid = Uuid::from_u128(0x6D9C8A1E_0000_4000_8000_000000000002);
    pub const NOVEL_GAME_ID: Uuid = Uuid::from_u128(0x6D9C8A1E_0000_4000_8000_000000000003);
    pub const CODE_EDITOR_ID: Uuid = Uuid::from_u128(0x6D9C8A1E_0000_4000_8000_000000000004);

    fn built_in(id: Uuid, name: &str, keys: Vec<PaletteKey>) -> Self {
        Self { id, name: name.into(), keys, is_built_in: true }
    }

    /// A preset of the user's, with an identity of its own.
    pub fn custom(name: &str, keys: Vec<PaletteKey>) -> Self {
        Self { id: Uuid::new_v4(), name: name.into(), keys, is_built_in: false }
    }

    fn arrows() -> Vec<PaletteKey> {
        [LEFT, UP, DOWN, RIGHT].into_iter().map(PaletteKey::special).collect()
    }

    pub fn standard() -> Self {
        let mut keys = vec![PaletteKey::special(ESCAPE), PaletteKey::special(TAB)];
        keys.extend([PadModifier::Control, PadModifier::Option, PadModifier::Command, PadModifier::Shift].map(PaletteKey::modifier));
        keys.extend(Self::arrows());
        Self::built_in(Self::STANDARD_ID, "Standard", keys)
    }

    pub fn terminal() -> Self {
        let mut keys = vec![PaletteKey::special(ESCAPE), PaletteKey::special(TAB)];
        keys.extend([PadModifier::Control, PadModifier::Option, PadModifier::Shift].map(PaletteKey::modifier));
        keys.extend("cdzlrae".chars().filter_map(|character| PaletteKey::combination(flags::CONTROL, character)));
        keys.extend(["|", "~", "/", "-"].map(PaletteKey::text));
        keys.extend(Self::arrows());
        keys.extend([HOME, END, PAGE_UP, PAGE_DOWN].map(PaletteKey::special));
        Self::built_in(Self::TERMINAL_ID, "Terminal", keys)
    }

    pub fn novel_game() -> Self {
        let mut keys = vec![
            PaletteKey::special(RETURN),
            PaletteKey::special(SPACE),
            PaletteKey::modifier(PadModifier::Control),
            PaletteKey::special(ESCAPE),
            // The wheel up opens the backlog, a right click the menu, in most of them.
            PaletteKey::mouse(PadMouseAction::WheelUp),
            PaletteKey::mouse(PadMouseAction::WheelDown),
            PaletteKey::mouse(PadMouseAction::RightClick),
        ];
        keys.extend(Self::arrows());
        keys.extend([PAGE_UP, PAGE_DOWN].map(PaletteKey::special));
        keys.extend(FUNCTION_KEYS[..5].iter().map(|&code| PaletteKey::special(code)));
        Self::built_in(Self::NOVEL_GAME_ID, "Novel Game", keys)
    }

    pub fn code_editor() -> Self {
        let mut keys = vec![
            PaletteKey::special(ESCAPE),
            PaletteKey::special(TAB),
            PaletteKey::special_with(TAB, flags::SHIFT),
        ];
        keys.extend(
            [(flags::COMMAND, 's'), (flags::COMMAND, 'f'), (flags::COMMAND, 'z'), (flags::COMMAND | flags::SHIFT, 'z'), (flags::COMMAND, '/')]
                .into_iter()
                .filter_map(|(modifiers, character)| PaletteKey::combination(modifiers, character)),
        );
        keys.extend([PadModifier::Control, PadModifier::Option, PadModifier::Command, PadModifier::Shift].map(PaletteKey::modifier));
        keys.extend(Self::arrows());
        keys.extend([HOME, END].map(PaletteKey::special));
        Self::built_in(Self::CODE_EDITOR_ID, "Code Editor", keys)
    }

    // parity: P-built-in-presets
    pub fn built_ins() -> [Self; 4] {
        [Self::standard(), Self::terminal(), Self::novel_game(), Self::code_editor()]
    }
}

/// The stored names of the two touch modes (`TouchMode.storedValue`).
pub const TOUCH_MODE_ONE_FINGER: &str = "oneFingerScroll";
pub const TOUCH_MODE_TRACKPAD: &str = "trackpad";

/// Where the floating key palette sits over the window (`FloatingKeyPalettePlacement`): its center, kept as fractions of the
/// area it floats in so that it stays put when the area changes size (a rotation, the toolbar hidden), and always wholly on
/// screen and above what the software keyboard covers. Lengths are in any one unit (dp).
pub struct FloatingPlacement;

impl FloatingPlacement {
    /// Space kept between the bar and the edges.
    pub const MARGIN: f64 = 8.0;
    /// Low in the middle, where a thumb reaches and novel games rarely draw anything that needs a tap.
    pub const DEFAULT_POSITION: (f64, f64) = (0.5, 0.9);

    /// The center of a bar of `size` at `position` (fractions of `area`), inside the part of `area` that is not covered from
    /// the bottom up to `visible_height`.
    pub fn center(position: (f64, f64), size: (f64, f64), area: (f64, f64), visible_height: f64) -> (f64, f64) {
        let height = visible_height.clamp(0.0, area.1.max(0.0));
        (Self::clamp(position.0 * area.0, size.0, area.0), Self::clamp(position.1 * area.1, size.1, height))
    }

    /// The position (fractions of `area`) of a bar centered at `center`.
    pub fn position(center: (f64, f64), area: (f64, f64)) -> (f64, f64) {
        if area.0 <= 0.0 || area.1 <= 0.0 {
            return Self::DEFAULT_POSITION;
        }
        ((center.0 / area.0).clamp(0.0, 1.0), (center.1 / area.1).clamp(0.0, 1.0))
    }

    /// `value` moved so that a length centered on it stays inside `0...extent` with the margin; a length that does not fit
    /// starts at the margin.
    fn clamp(value: f64, length: f64, extent: f64) -> f64 {
        let lower = Self::MARGIN + length / 2.0;
        let upper = extent - Self::MARGIN - length / 2.0;
        if upper >= lower { value.clamp(lower, upper) } else { lower }
    }
}

/// What the library remembers for one remote app (`KeyPaletteAssignment`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyPaletteAssignment {
    pub preset_id: Uuid,
    /// To list the app by.
    pub app_name: String,
    /// Whether the app's bar floats over the window.
    pub is_floating: bool,
    /// The game controller profile of the app; `None` uses the default one.
    pub gamepad_profile_id: Option<Uuid>,
    /// Whether the on-screen game pad is shown over the app's windows (the iPad, iPhone and Android).
    pub shows_virtual_gamepad: bool,
    /// Whether the app gets the pad as the server's virtual game controller instead of the profile's keys (never until it
    /// is chosen: games that read keys work with every server). Used only with servers that have one.
    pub sends_controller_directly: bool,
    /// The app's own touch mode (`TouchMode`'s stored name); `None` follows the client's setting.
    pub touch_mode: Option<String>,
}

impl KeyPaletteAssignment {
    fn new(preset_id: Uuid, app_name: &str) -> Self {
        Self {
            preset_id,
            app_name: app_name.into(),
            is_floating: false,
            gamepad_profile_id: None,
            shows_virtual_gamepad: false,
            sends_controller_directly: false,
            touch_mode: None,
        }
    }

    /// Whether the app remembers anything besides its preset.
    fn remembers_more_than_preset(&self) -> bool {
        self.is_floating
            || self.gamepad_profile_id.is_some()
            || self.shows_virtual_gamepad
            || self.sends_controller_directly
            || self.touch_mode.is_some()
    }
}

/// The presets (built-in and the user's) and which one each remote app uses (`KeyPaletteLibrary`). An app is the same on
/// every server: Mac apps by bundle ID, Windows apps by what the server gives as their identity, the entire screen as one.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyPaletteLibrary {
    pub custom: Vec<KeyPalettePreset>,
    pub assignments: BTreeMap<String, KeyPaletteAssignment>,
    /// The user's game controller profiles.
    pub custom_gamepad_profiles: Vec<GamepadProfile>,
    /// Where the floating bar was left, as fractions of the area it floats in (`FloatingPlacement`); one for the device.
    pub floating_position: (f64, f64),
    /// Whether the floating bar is folded into one round button.
    pub is_floating_collapsed: bool,
}

impl Default for KeyPaletteLibrary {
    fn default() -> Self {
        Self {
            custom: Vec::new(),
            assignments: BTreeMap::new(),
            custom_gamepad_profiles: Vec::new(),
            floating_position: FloatingPlacement::DEFAULT_POSITION,
            is_floating_collapsed: false,
        }
    }
}

impl GamepadProfile {
    /// What the control is bound to, with its title, as the editor shows it.
    pub fn key(&self, control: PadControl) -> Option<PaletteKey> {
        let kind = self.bindings.get(&control)?.clone();
        Some(PaletteKey { kind, title: self.titles.get(&control).cloned() })
    }
}

impl KeyPaletteLibrary {
    pub const DISPLAY_APP_KEY: &'static str = "display";

    /// The key an app's preset is remembered by.
    pub fn app_key(bundle_id: Option<&str>, app_name: &str, is_display: bool) -> String {
        if is_display {
            return Self::DISPLAY_APP_KEY.into();
        }
        match bundle_id.filter(|bundle| !bundle.is_empty()) {
            Some(bundle) => bundle.into(),
            None => format!("name:{app_name}"),
        }
    }

    /// The built-in presets, then the user's.
    pub fn presets(&self) -> Vec<KeyPalettePreset> {
        let mut presets: Vec<KeyPalettePreset> = KeyPalettePreset::built_ins().into();
        presets.extend(self.custom.iter().cloned());
        presets
    }

    pub fn preset(&self, id: Uuid) -> Option<KeyPalettePreset> {
        self.presets().into_iter().find(|preset| preset.id == id)
    }

    /// The preset of the app, or the standard one when none is assigned or the assigned one is gone.
    pub fn preset_for_app(&self, app: &str) -> KeyPalettePreset {
        self.assignments.get(app).and_then(|assignment| self.preset(assignment.preset_id)).unwrap_or_else(KeyPalettePreset::standard)
    }

    fn change(&mut self, app: &str, app_name: &str, apply: impl FnOnce(&mut KeyPaletteAssignment)) {
        let assignment = self
            .assignments
            .entry(app.to_string())
            .or_insert_with(|| KeyPaletteAssignment::new(KeyPalettePreset::STANDARD_ID, app_name));
        assignment.app_name = app_name.into();
        apply(assignment);
    }

    pub fn assign(&mut self, preset_id: Uuid, app: &str, app_name: &str) {
        self.change(app, app_name, |assignment| assignment.preset_id = preset_id);
    }

    /// Whether the app's bar floats over the window (none does until it is chosen).
    pub fn is_floating(&self, app: &str) -> bool {
        self.assignments.get(app).is_some_and(|assignment| assignment.is_floating)
    }

    /// Remembers whether the app's bar floats; an app with no preset of its own keeps the standard one.
    pub fn set_floating(&mut self, is_floating: bool, app: &str, app_name: &str) {
        self.change(app, app_name, |assignment| assignment.is_floating = is_floating);
    }

    pub fn remove_assignment(&mut self, app: &str) {
        self.assignments.remove(app);
    }

    /// Where the floating bar is left: a position kept inside 0…1 (anything else is not a place on the screen).
    pub fn set_floating_position(&mut self, position: (f64, f64)) {
        if position.0.is_finite() && position.1.is_finite() {
            self.floating_position = (position.0.clamp(0.0, 1.0), position.1.clamp(0.0, 1.0));
        }
    }

    /// A copy of a preset, the user's to change, placed after the user's other presets.
    pub fn duplicate(&mut self, id: Uuid, name: &str) -> Option<KeyPalettePreset> {
        let source = self.preset(id)?;
        let copy = KeyPalettePreset::custom(name, source.keys);
        self.custom.push(copy.clone());
        Some(copy)
    }

    /// Replaces one of the user's presets; a built-in preset does not change. Whether it was replaced.
    pub fn update(&mut self, preset: KeyPalettePreset) -> bool {
        if preset.is_built_in {
            return false;
        }
        match self.custom.iter_mut().find(|existing| existing.id == preset.id) {
            Some(existing) => {
                *existing = preset;
                true
            }
            None => false,
        }
    }

    /// Removes one of the user's presets and what was assigned to it: those apps use the standard row again, and an app
    /// that remembers nothing else is forgotten.
    pub fn delete(&mut self, id: Uuid) {
        self.custom.retain(|preset| preset.id != id);
        self.assignments.retain(|_, assignment| {
            if assignment.preset_id != id {
                return true;
            }
            assignment.preset_id = KeyPalettePreset::STANDARD_ID;
            assignment.remembers_more_than_preset()
        });
    }

    // MARK: Touch mode

    /// The touch mode the user chose for the app (`TouchMode.storedValue`: `oneFingerScroll` or `trackpad`), `None` when the
    /// app follows the client's default. A name this build does not know, or the removed `direct`, reads as the former.
    pub fn touch_mode(&self, app: &str) -> Option<&'static str> {
        match self.assignments.get(app)?.touch_mode.as_deref()? {
            "trackpad" => Some(TOUCH_MODE_TRACKPAD),
            _ => Some(TOUCH_MODE_ONE_FINGER),
        }
    }

    /// `None` removes only the override, keeping what else the app remembers.
    pub fn set_touch_mode(&mut self, mode: Option<&str>, app: &str, app_name: &str) {
        self.change(app, app_name, |assignment| assignment.touch_mode = mode.map(str::to_string));
    }

    // MARK: Game controller profiles

    /// The built-in profiles, then the user's.
    pub fn gamepad_profiles(&self) -> Vec<GamepadProfile> {
        let mut profiles: Vec<GamepadProfile> = GamepadProfile::built_ins().into();
        profiles.extend(self.custom_gamepad_profiles.iter().cloned());
        profiles
    }

    pub fn gamepad_profile(&self, id: Uuid) -> Option<GamepadProfile> {
        self.gamepad_profiles().into_iter().find(|profile| profile.id == id)
    }

    /// The profile of the app, or the default one (arrows with Z and X) when none is assigned or the assigned one is gone.
    pub fn gamepad_profile_for_app(&self, app: &str) -> GamepadProfile {
        self.assignments
            .get(app)
            .and_then(|assignment| assignment.gamepad_profile_id)
            .and_then(|id| self.gamepad_profile(id))
            .unwrap_or_else(GamepadProfile::arrow_keys)
    }

    /// Gives the app a profile; the default one is remembered as nothing.
    pub fn assign_gamepad_profile(&mut self, profile_id: Uuid, app: &str, app_name: &str) {
        let id = (profile_id != GamepadProfile::ARROW_KEYS_ID).then_some(profile_id);
        self.change(app, app_name, |assignment| assignment.gamepad_profile_id = id);
    }

    /// Whether the on-screen game pad is shown over the app's windows (never until it is chosen).
    pub fn shows_virtual_gamepad(&self, app: &str) -> bool {
        self.assignments.get(app).is_some_and(|assignment| assignment.shows_virtual_gamepad)
    }

    pub fn set_shows_virtual_gamepad(&mut self, is_shown: bool, app: &str, app_name: &str) {
        self.change(app, app_name, |assignment| assignment.shows_virtual_gamepad = is_shown);
    }

    /// Whether the app gets the pad as a game controller instead of keys (never until it is chosen).
    pub fn sends_controller_directly(&self, app: &str) -> bool {
        self.assignments.get(app).is_some_and(|assignment| assignment.sends_controller_directly)
    }

    pub fn set_sends_controller_directly(&mut self, is_direct: bool, app: &str, app_name: &str) {
        self.change(app, app_name, |assignment| assignment.sends_controller_directly = is_direct);
    }

    /// A copy of a profile, the user's to change, placed after the user's other profiles.
    pub fn duplicate_gamepad_profile(&mut self, id: Uuid, name: &str) -> Option<GamepadProfile> {
        let source = self.gamepad_profile(id)?;
        let mut copy = GamepadProfile::custom(name, source.bindings);
        copy.titles = source.titles;
        self.custom_gamepad_profiles.push(copy.clone());
        Some(copy)
    }

    /// Replaces one of the user's profiles; a built-in profile does not change. Whether it was replaced.
    pub fn update_gamepad_profile(&mut self, profile: GamepadProfile) -> bool {
        if profile.is_built_in {
            return false;
        }
        match self.custom_gamepad_profiles.iter_mut().find(|existing| existing.id == profile.id) {
            Some(existing) => {
                *existing = profile;
                true
            }
            None => false,
        }
    }

    /// Removes one of the user's profiles; the apps that used it use the default one again.
    pub fn delete_gamepad_profile(&mut self, id: Uuid) {
        self.custom_gamepad_profiles.retain(|profile| profile.id != id);
        for assignment in self.assignments.values_mut() {
            if assignment.gamepad_profile_id == Some(id) {
                assignment.gamepad_profile_id = None;
            }
        }
    }

    /// Binds a control of one of the user's profiles to a key (or to nothing). False for a built-in or unknown profile.
    pub fn bind_gamepad_control(&mut self, id: Uuid, control: PadControl, key: Option<PaletteKey>) -> bool {
        let Some(profile) = self.custom_gamepad_profiles.iter_mut().find(|profile| profile.id == id) else { return false };
        profile.titles.remove(&control);
        match key {
            Some(key) => {
                if let Some(title) = key.title.filter(|title| !title.is_empty()) {
                    profile.titles.insert(control, title);
                }
                profile.bindings.insert(control, key.kind);
            }
            None => {
                profile.bindings.remove(&control);
            }
        }
        true
    }
}

/// The state of a modifier of the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LatchState {
    Off,
    /// Applies to the next key.
    Once,
    /// Held down on the remote machine until tapped again.
    Locked,
}

/// The modifiers of the bar: a tap makes a modifier apply to the next key (`Once`); a second tap within
/// [`DOUBLE_TAP_INTERVAL`](Self::DOUBLE_TAP_INTERVAL) keeps it down (`Locked`) until it is tapped again. A locked modifier
/// is held on the remote machine (`FlagsChanged`), so it also works for what reads the held key itself (holding Control to
/// skip in a game, Shift-clicking); every modifier that applies is also put on the keys sent, which is how both servers
/// read them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModifierLatch {
    states: [Option<LatchState>; 4],
    last_taps: [Option<f64>; 4],
}

impl ModifierLatch {
    /// Seconds.
    pub const DOUBLE_TAP_INTERVAL: f64 = 0.35;

    fn index(modifier: PadModifier) -> usize {
        PadModifier::ALL.iter().position(|&candidate| candidate == modifier).unwrap_or(0)
    }

    pub fn state(&self, modifier: PadModifier) -> LatchState {
        self.states[Self::index(modifier)].unwrap_or(LatchState::Off)
    }

    fn set(&mut self, modifier: PadModifier, state: LatchState) {
        self.states[Self::index(modifier)] = Some(state);
    }

    /// The flags of the modifiers that are locked (held on the remote machine).
    pub fn locked_flags(&self) -> u64 {
        PadModifier::ALL.iter().filter(|&&modifier| self.state(modifier) == LatchState::Locked).fold(0, |sum, modifier| sum | modifier.mask())
    }

    /// The flags of every modifier that applies to the next key.
    pub fn active_flags(&self) -> u64 {
        PadModifier::ALL.iter().filter(|&&modifier| self.state(modifier) != LatchState::Off).fold(0, |sum, modifier| sum | modifier.mask())
    }

    /// Whether a modifier other than Shift applies, so that a typed character is a shortcut rather than text.
    pub fn makes_shortcuts(&self) -> bool {
        self.active_flags() & (flags::CONTROL | flags::OPTION | flags::COMMAND) != 0
    }

    /// The modifier was tapped at `time` (seconds, any clock that only goes forward); returns what to send.
    pub fn tap(&mut self, modifier: PadModifier, time: f64) -> Vec<InputEvent> {
        let last = self.last_taps[Self::index(modifier)].replace(time);
        match self.state(modifier) {
            LatchState::Off => {
                self.set(modifier, LatchState::Once);
                Vec::new()
            }
            LatchState::Once => {
                if last.is_some_and(|last| time - last <= Self::DOUBLE_TAP_INTERVAL) {
                    self.set(modifier, LatchState::Locked);
                    vec![InputEvent::FlagsChanged { key_code: modifier.key_code(), modifiers: self.locked_flags() }]
                } else {
                    self.set(modifier, LatchState::Off);
                    Vec::new()
                }
            }
            LatchState::Locked => {
                self.set(modifier, LatchState::Off);
                vec![InputEvent::FlagsChanged { key_code: modifier.key_code(), modifiers: self.locked_flags() }]
            }
        }
    }

    /// Keeps the modifier down (a double tap the view recognized as one gesture rather than two taps).
    pub fn lock(&mut self, modifier: PadModifier) -> Vec<InputEvent> {
        self.last_taps[Self::index(modifier)] = None;
        if self.state(modifier) == LatchState::Locked {
            return Vec::new();
        }
        self.set(modifier, LatchState::Locked);
        vec![InputEvent::FlagsChanged { key_code: modifier.key_code(), modifiers: self.locked_flags() }]
    }

    /// The modifiers of a key about to be sent, with every modifier that applies; the ones that applied once are spent.
    pub fn apply(&mut self, modifiers: u64) -> u64 {
        let flags = modifiers | self.active_flags();
        for modifier in PadModifier::ALL {
            if self.state(modifier) == LatchState::Once {
                self.set(modifier, LatchState::Off);
            }
        }
        flags
    }

    /// Lets go of everything: the locked modifiers are released on the remote machine (returned), the others are cleared.
    pub fn release_all(&mut self) -> Vec<InputEvent> {
        let mut events = Vec::new();
        for modifier in PadModifier::ALL {
            let was_locked = self.state(modifier) == LatchState::Locked;
            self.set(modifier, LatchState::Off);
            if was_locked {
                events.push(InputEvent::FlagsChanged { key_code: modifier.key_code(), modifiers: self.locked_flags() });
            }
        }
        self.last_taps = [None; 4];
        events
    }
}

/// The bar's behaviour: what a press of a key sends, with the modifiers' state (`KeyPaletteController.press`).
#[derive(Debug, Default)]
pub struct KeyPalette {
    pub latch: ModifierLatch,
}

impl KeyPalette {
    pub fn new() -> Self {
        Self::default()
    }

    /// A key of the bar was pressed at `time` (seconds). `pointer` is where clicks and wheel notches act: where the pointer
    /// last was, else the window's middle.
    pub fn press(&mut self, key: &PaletteKey, time: f64, pointer: Option<NormalizedPoint>) -> Vec<InputEvent> {
        match &key.kind {
            PadBinding::Modifier(modifier) => self.latch.tap(*modifier, time),
            PadBinding::Key { key_code, modifiers } => key_events(*key_code, self.latch.apply(*modifiers)),
            PadBinding::Text(text) => {
                // Text is typed as it is; a modifier that was to apply once does not wait for a later key.
                self.latch.apply(0);
                vec![InputEvent::Text { value: text.clone() }]
            }
            PadBinding::Mouse(action) => {
                let position = pointer.unwrap_or(NormalizedPoint { x: 0.5, y: 0.5 });
                action.events(position, self.latch.apply(0))
            }
        }
    }

    /// A character typed on the software keyboard while a modifier other than Shift applies is sent as that shortcut (⌃ then
    /// "c" is ⌃C). `None` when it is ordinary text.
    pub fn typed(&mut self, text: &str) -> Option<Vec<InputEvent>> {
        let mut characters = text.chars();
        let (Some(character), None) = (characters.next(), characters.next()) else { return None };
        if !self.latch.makes_shortcuts() {
            return None;
        }
        let (key_code, needs_shift) = ansi_key(character)?;
        Some(key_events(key_code, self.latch.apply(if needs_shift { flags::SHIFT } else { 0 })))
    }
}

fn key_events(key_code: u16, modifiers: u64) -> Vec<InputEvent> {
    vec![
        InputEvent::Key { key_code, is_down: true, is_repeat: false, modifiers },
        InputEvent::Key { key_code, is_down: false, is_repeat: false, modifiers },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;


    fn library_with_two_presets() -> (KeyPaletteLibrary, Uuid, Uuid) {
        let mut library = KeyPaletteLibrary::default();
        let first = library.duplicate(KeyPalettePreset::STANDARD_ID, "A").unwrap().id;
        let second = library.duplicate(KeyPalettePreset::TERMINAL_ID, "B").unwrap().id;
        (library, first, second)
    }

    #[test]
    fn built_in_presets_have_fixed_distinct_identities() {
        let ids: Vec<Uuid> = KeyPalettePreset::built_ins().iter().map(|preset| preset.id).collect();
        assert_eq!(
            ids,
            [
                KeyPalettePreset::STANDARD_ID,
                KeyPalettePreset::TERMINAL_ID,
                KeyPalettePreset::NOVEL_GAME_ID,
                KeyPalettePreset::CODE_EDITOR_ID
            ]
        );
        assert!(KeyPalettePreset::built_ins().iter().all(|preset| preset.is_built_in));
        assert_eq!(KeyPalettePreset::STANDARD_ID.to_string(), "6d9c8a1e-0000-4000-8000-000000000001");
    }

    #[test]
    fn an_app_key_is_the_bundle_id_else_the_name_and_the_screen_is_one() {
        assert_eq!(KeyPaletteLibrary::app_key(Some("com.apple.Terminal"), "Terminal", false), "com.apple.Terminal");
        assert_eq!(KeyPaletteLibrary::app_key(Some(""), "Notepad", false), "name:Notepad");
        assert_eq!(KeyPaletteLibrary::app_key(None, "Notepad", false), "name:Notepad");
        assert_eq!(KeyPaletteLibrary::app_key(Some("com.apple.Terminal"), "Terminal", true), "display");
    }

    #[test]
    fn an_app_without_an_assignment_uses_the_standard_preset() {
        let library = KeyPaletteLibrary::default();
        assert_eq!(library.preset_for_app("com.apple.Terminal").id, KeyPalettePreset::STANDARD_ID);
        assert_eq!(library.preset_for_app("").id, KeyPalettePreset::STANDARD_ID);
    }

    #[test]
    fn an_assigned_preset_is_remembered_per_app() {
        let (mut library, first, second) = library_with_two_presets();
        library.assign(first, "app.one", "One");
        library.assign(second, "app.two", "Two");
        library.assign(KeyPalettePreset::CODE_EDITOR_ID, "app.three", "Three");
        assert_eq!(library.preset_for_app("app.one").id, first);
        assert_eq!(library.preset_for_app("app.two").id, second);
        assert_eq!(library.preset_for_app("app.three").id, KeyPalettePreset::CODE_EDITOR_ID);
        assert_eq!(library.assignments["app.two"].app_name, "Two");
    }

    #[test]
    fn a_preset_that_is_gone_falls_back_to_the_standard_one() {
        let (mut library, first, _) = library_with_two_presets();
        library.assign(first, "app.one", "One");
        library.custom.clear();
        assert_eq!(library.preset_for_app("app.one").id, KeyPalettePreset::STANDARD_ID);
    }

    #[test]
    fn a_duplicate_is_the_users_own_copy_placed_last() {
        let (mut library, first, second) = library_with_two_presets();
        let copy = library.duplicate(KeyPalettePreset::TERMINAL_ID, "Mine").unwrap();
        assert!(!copy.is_built_in);
        assert_ne!(copy.id, KeyPalettePreset::TERMINAL_ID);
        assert_eq!(copy.keys, KeyPalettePreset::terminal().keys);
        assert_eq!(library.custom.iter().map(|preset| preset.id).collect::<Vec<_>>(), [first, second, copy.id]);
        assert!(library.duplicate(Uuid::new_v4(), "Nothing").is_none());
    }

    #[test]
    fn only_the_users_presets_can_be_updated() {
        let (mut library, first, _) = library_with_two_presets();
        let mut changed = library.preset(first).unwrap();
        changed.name = "Renamed".into();
        changed.keys.truncate(1);
        assert!(library.update(changed));
        assert_eq!(library.preset(first).unwrap().name, "Renamed");
        assert_eq!(library.preset(first).unwrap().keys.len(), 1);

        let mut built_in = KeyPalettePreset::standard();
        built_in.name = "Hacked".into();
        assert!(!library.update(built_in));
        assert_eq!(library.preset(KeyPalettePreset::STANDARD_ID).unwrap().name, "Standard");
        let mut stranger = KeyPalettePreset::custom("Stranger", Vec::new());
        stranger.name = "Other".into();
        assert!(!library.update(stranger));
    }

    #[test]
    fn deleting_a_preset_returns_its_apps_to_the_standard_one_and_forgets_those_with_nothing_else() {
        let (mut library, first, second) = library_with_two_presets();
        library.assign(first, "app.plain", "Plain");
        library.assign(first, "app.floating", "Floating");
        library.set_floating(true, "app.floating", "Floating");
        library.assign(second, "app.other", "Other");
        library.delete(first);
        assert!(library.preset(first).is_none());
        assert!(!library.assignments.contains_key("app.plain"));
        assert_eq!(library.assignments["app.floating"].preset_id, KeyPalettePreset::STANDARD_ID);
        assert!(library.is_floating("app.floating"));
        assert_eq!(library.assignments["app.other"].preset_id, second);
    }

    #[test]
    fn a_touch_mode_override_keeps_an_app_when_its_preset_is_deleted() {
        let (mut library, first, _) = library_with_two_presets();
        library.assign(first, "app.touch", "Touch");
        library.assignments.get_mut("app.touch").unwrap().touch_mode = Some("trackpad".into());
        library.delete(first);
        assert_eq!(library.assignments["app.touch"].touch_mode.as_deref(), Some("trackpad"));
    }

    #[test]
    fn floating_is_off_until_chosen_and_keeps_the_standard_preset() {
        let mut library = KeyPaletteLibrary::default();
        assert!(!library.is_floating("app.one"));
        library.set_floating(true, "app.one", "One");
        assert!(library.is_floating("app.one"));
        assert_eq!(library.preset_for_app("app.one").id, KeyPalettePreset::STANDARD_ID);
        library.remove_assignment("app.one");
        assert!(!library.is_floating("app.one"));
    }


    #[test]
    fn special_keys_are_listed_with_their_names_and_function_keys_follow() {
        let keys = special_keys();
        assert_eq!(keys.len(), 26);
        assert_eq!(keys[0], (ESCAPE, "Escape".to_string()));
        assert_eq!(keys[14], (FUNCTION_KEYS[0], "F1".to_string()));
        assert_eq!(keys[25], (FUNCTION_KEYS[11], "F12".to_string()));
        // Every one has a cap that is not a bare key code.
        assert!(keys.iter().all(|(code, _)| !cap_for_key_code(*code).starts_with('#')));
    }

    #[test]
    fn a_key_is_spoken_as_its_modifiers_and_its_name() {
        assert_eq!(PaletteKey::special(ESCAPE).spoken_parts(), ["Escape"]);
        assert_eq!(PaletteKey::combination(flags::CONTROL | flags::SHIFT, 'c').unwrap().spoken_parts(), ["Control", "Shift", "C"]);
        assert_eq!(PaletteKey::combination(flags::COMMAND, 'z').unwrap().spoken_parts(), ["Command", "Z"]);
        assert_eq!(PaletteKey::special_with(TAB, flags::SHIFT).spoken_parts(), ["Shift", "Tab"]);
        assert_eq!(PaletteKey::modifier(PadModifier::Option).spoken_parts(), ["Option"]);
        assert_eq!(PaletteKey::mouse(PadMouseAction::WheelUp).spoken_parts(), ["Scroll Up"]);
        assert_eq!(PaletteKey::text("|").spoken_parts(), ["|"]);
    }


    #[test]
    fn the_floating_bar_is_kept_wholly_on_screen_inside_the_margin() {
        let area = (800.0, 400.0);
        let size = (300.0, 50.0);
        // Where it was left, when that fits.
        assert_eq!(FloatingPlacement::center((0.5, 0.5), size, area, 400.0), (400.0, 200.0));
        // Pushed off the left and the top edges: at the margin.
        assert_eq!(FloatingPlacement::center((0.0, 0.0), size, area, 400.0), (8.0 + 150.0, 8.0 + 25.0));
        // Off the right edge.
        assert_eq!(FloatingPlacement::center((1.0, 0.5), size, area, 400.0).0, 800.0 - 8.0 - 150.0);
        // Above what the keyboard covers: the visible height, not the area's.
        assert_eq!(FloatingPlacement::center((0.5, 0.9), size, area, 200.0).1, 200.0 - 8.0 - 25.0);
        // A bar wider than the area starts at the margin.
        assert_eq!(FloatingPlacement::center((0.5, 0.5), (900.0, 50.0), area, 400.0).0, 8.0 + 450.0);
        // A visible height beyond the area, or below zero, is held to it.
        assert_eq!(FloatingPlacement::center((0.5, 1.0), size, area, 9999.0).1, 400.0 - 8.0 - 25.0);
        assert_eq!(FloatingPlacement::center((0.5, 0.5), size, area, -5.0).1, 8.0 + 25.0);
    }

    #[test]
    fn a_center_goes_back_to_a_position_in_the_area() {
        assert_eq!(FloatingPlacement::position((400.0, 200.0), (800.0, 400.0)), (0.5, 0.5));
        assert_eq!(FloatingPlacement::position((-10.0, 900.0), (800.0, 400.0)), (0.0, 1.0));
        assert_eq!(FloatingPlacement::position((1.0, 1.0), (0.0, 0.0)), FloatingPlacement::DEFAULT_POSITION);
    }

    #[test]
    fn the_floating_position_starts_low_in_the_middle_and_stays_inside_the_screen() {
        let mut library = KeyPaletteLibrary::default();
        assert_eq!(library.floating_position, (0.5, 0.9));
        assert!(!library.is_floating_collapsed);
        library.set_floating_position((0.25, 0.75));
        assert_eq!(library.floating_position, (0.25, 0.75));
        library.set_floating_position((7.0, -3.0));
        assert_eq!(library.floating_position, (1.0, 0.0));
        library.set_floating_position((f64::NAN, 0.5));
        assert_eq!(library.floating_position, (1.0, 0.0), "not a place: ignored");
    }


    #[test]
    fn the_built_in_gamepad_profiles_have_fixed_identities_and_the_default_is_arrows_and_z_x() {
        let profiles = KeyPaletteLibrary::default().gamepad_profiles();
        assert_eq!(
            profiles.iter().map(|profile| profile.id).collect::<Vec<_>>(),
            [GamepadProfile::ARROW_KEYS_ID, GamepadProfile::WASD_ID, GamepadProfile::NOVEL_GAME_ID]
        );
        assert!(profiles.iter().all(|profile| profile.is_built_in));
        assert_eq!(GamepadProfile::ARROW_KEYS_ID.to_string(), "6d9c8a1e-0000-4000-8000-000000000101");
        assert_eq!(KeyPaletteLibrary::default().gamepad_profile_for_app("app.one").id, GamepadProfile::ARROW_KEYS_ID);
    }

    #[test]
    fn a_profile_is_remembered_per_app_and_the_default_is_remembered_as_nothing() {
        let mut library = KeyPaletteLibrary::default();
        library.assign_gamepad_profile(GamepadProfile::WASD_ID, "app.one", "One");
        assert_eq!(library.gamepad_profile_for_app("app.one").id, GamepadProfile::WASD_ID);
        assert_eq!(library.gamepad_profile_for_app("app.two").id, GamepadProfile::ARROW_KEYS_ID);
        library.assign_gamepad_profile(GamepadProfile::ARROW_KEYS_ID, "app.one", "One");
        assert_eq!(library.assignments["app.one"].gamepad_profile_id, None);
        // A profile that is gone falls back to the default one.
        library.assignments.get_mut("app.one").unwrap().gamepad_profile_id = Some(Uuid::new_v4());
        assert_eq!(library.gamepad_profile_for_app("app.one").id, GamepadProfile::ARROW_KEYS_ID);
    }

    #[test]
    fn a_users_profile_can_be_copied_bound_and_deleted_and_a_built_in_one_cannot_be_changed() {
        let mut library = KeyPaletteLibrary::default();
        let id = library.duplicate_gamepad_profile(GamepadProfile::WASD_ID, "Mine").unwrap().id;
        assert!(!library.gamepad_profile(id).unwrap().is_built_in);
        assert_eq!(library.gamepad_profile(id).unwrap().bindings, GamepadProfile::wasd().bindings);
        let mut titled = PaletteKey::new(PadBinding::key(0x24));
        titled.title = Some("Go".into());
        assert!(library.bind_gamepad_control(id, PadControl::A, Some(titled.clone())));
        assert_eq!(library.gamepad_profile(id).unwrap().key(PadControl::A), Some(titled));
        // A copy keeps the titles; binding again without one clears it.
        let copy = library.duplicate_gamepad_profile(id, "Copy").unwrap();
        assert_eq!(copy.titles[&PadControl::A], "Go");
        assert!(library.bind_gamepad_control(id, PadControl::A, Some(PaletteKey::new(PadBinding::key(0x24)))));
        assert_eq!(library.gamepad_profile(id).unwrap().key(PadControl::A).unwrap().title, None);
        assert!(library.bind_gamepad_control(id, PadControl::A, None));
        assert!(!library.gamepad_profile(id).unwrap().bindings.contains_key(&PadControl::A));
        assert!(!library.bind_gamepad_control(GamepadProfile::WASD_ID, PadControl::A, None), "built-in");
        assert!(!library.bind_gamepad_control(Uuid::new_v4(), PadControl::A, None), "unknown");
        let mut renamed = library.gamepad_profile(id).unwrap();
        renamed.name = "Renamed".into();
        assert!(library.update_gamepad_profile(renamed));
        assert!(!library.update_gamepad_profile(GamepadProfile::wasd()));
        assert!(library.duplicate_gamepad_profile(Uuid::new_v4(), "Nothing").is_none());
        library.assign_gamepad_profile(id, "app.one", "One");
        library.delete_gamepad_profile(id);
        assert!(library.gamepad_profile(id).is_none());
        assert_eq!(library.gamepad_profile_for_app("app.one").id, GamepadProfile::ARROW_KEYS_ID);
        assert_eq!(library.assignments["app.one"].gamepad_profile_id, None);
    }

    #[test]
    fn the_pad_goes_as_keys_until_the_user_chooses_a_controller_and_the_choice_keeps_the_app() {
        let mut library = KeyPaletteLibrary::default();
        assert!(!library.sends_controller_directly("app.one"));
        library.set_sends_controller_directly(true, "app.one", "One");
        assert!(library.sends_controller_directly("app.one"));
        // The on-screen pad is remembered like the others, and an app that only shows it is kept (it is more than its preset).
        assert!(!library.shows_virtual_gamepad("app.one"));
        library.set_shows_virtual_gamepad(true, "app.one", "One");
        assert!(library.shows_virtual_gamepad("app.one"));
        library.set_shows_virtual_gamepad(false, "app.one", "One");
        assert!(!library.shows_virtual_gamepad("app.one"));
        library.set_sends_controller_directly(false, "app.one", "One");
        assert!(!library.sends_controller_directly("app.one"));
        // An app that remembers only this is kept when its preset goes: a choice is not nothing.
        let custom = library.duplicate(KeyPalettePreset::STANDARD_ID, "Mine").unwrap().id;
        library.assign(custom, "app.two", "Two");
        library.set_sends_controller_directly(true, "app.two", "Two");
        library.delete(custom);
        assert!(library.sends_controller_directly("app.two"));
        // An app that chose keys (the default) and nothing else is forgotten with its preset.
        library.assign(custom, "app.three", "Three");
        library.delete(custom);
        assert!(!library.assignments.contains_key("app.three"));
    }


    #[test]
    fn a_touch_mode_is_remembered_for_one_app_and_none_follows_the_default() {
        let mut library = KeyPaletteLibrary::default();
        assert_eq!(library.touch_mode("app.one"), None);
        library.set_touch_mode(Some(TOUCH_MODE_TRACKPAD), "app.one", "One");
        assert_eq!(library.touch_mode("app.one"), Some("trackpad"));
        assert_eq!(library.touch_mode("app.two"), None);
        // The removed `direct` mode and a name from the future read as touch.
        library.assignments.get_mut("app.one").unwrap().touch_mode = Some("direct".into());
        assert_eq!(library.touch_mode("app.one"), Some("oneFingerScroll"));
        library.assignments.get_mut("app.one").unwrap().touch_mode = Some("stylus".into());
        assert_eq!(library.touch_mode("app.one"), Some("oneFingerScroll"));
    }

    #[test]
    fn removing_the_touch_override_keeps_what_else_the_app_remembers_and_forgets_an_app_with_nothing_else_when_its_preset_goes() {
        let mut library = KeyPaletteLibrary::default();
        let custom = library.duplicate(KeyPalettePreset::STANDARD_ID, "Mine").unwrap().id;
        library.assign(custom, "app.one", "One");
        library.set_floating(true, "app.one", "One");
        library.set_touch_mode(Some(TOUCH_MODE_TRACKPAD), "app.one", "One");
        library.set_touch_mode(None, "app.one", "One");
        assert_eq!(library.touch_mode("app.one"), None);
        assert!(library.is_floating("app.one"));
        assert_eq!(library.preset_for_app("app.one").id, custom);
        // With only a touch mode left an app is not forgotten when its preset is deleted.
        library.set_floating(false, "app.one", "One");
        library.set_touch_mode(Some(TOUCH_MODE_ONE_FINGER), "app.one", "One");
        library.delete(custom);
        assert_eq!(library.touch_mode("app.one"), Some("oneFingerScroll"));
        assert_eq!(library.preset_for_app("app.one").id, KeyPalettePreset::STANDARD_ID);
    }

    const MIDDLE: NormalizedPoint = NormalizedPoint { x: 0.5, y: 0.5 };

    fn down(key_code: u16, modifiers: u64) -> InputEvent {
        InputEvent::Key { key_code, is_down: true, is_repeat: false, modifiers }
    }

    fn up(key_code: u16, modifiers: u64) -> InputEvent {
        InputEvent::Key { key_code, is_down: false, is_repeat: false, modifiers }
    }

    #[test]
    fn caps_show_the_modifiers_and_the_key() {
        assert_eq!(PaletteKey::special(ESCAPE).cap_title(), "esc");
        assert_eq!(PaletteKey::special_with(TAB, flags::SHIFT).cap_title(), "⇧⇥");
        assert_eq!(PaletteKey::combination(flags::CONTROL, 'c').expect("c has a key").cap_title(), "⌃C");
        assert_eq!(PaletteKey::combination(flags::COMMAND | flags::SHIFT, 'z').expect("z has a key").cap_title(), "⇧⌘Z");
        assert_eq!(PaletteKey::modifier(PadModifier::Option).cap_title(), "⌥");
        assert_eq!(PaletteKey::text("|").cap_title(), "|");
        assert_eq!(PaletteKey::special(FUNCTION_KEYS[2]).cap_title(), "F3");
        assert_eq!(PaletteKey::mouse(PadMouseAction::WheelUp).cap_title(), "Scroll Up");
        assert_eq!(PaletteKey { kind: PadBinding::key(0x31), title: Some("Space!".into()) }.cap_title(), "Space!");
    }

    #[test]
    fn the_built_in_presets_have_the_keys_of_the_swift_ones() {
        let [standard, terminal, novel, code] = KeyPalettePreset::built_ins();
        assert_eq!(standard.keys.len(), 10);
        assert_eq!(terminal.keys.len(), 5 + 7 + 4 + 4 + 4);
        assert_eq!(novel.keys.len(), 7 + 4 + 2 + 5);
        assert_eq!(code.keys.len(), 3 + 5 + 4 + 4 + 2);
        assert_eq!(terminal.keys[5].cap_title(), "⌃C");
    }

    #[test]
    fn only_moving_and_deleting_keys_repeat() {
        assert!(PaletteKey::special(LEFT).repeats());
        assert!(PaletteKey::special(DELETE).repeats());
        assert!(!PaletteKey::special(ESCAPE).repeats());
        assert!(PaletteKey::mouse(PadMouseAction::WheelDown).repeats());
        assert!(!PaletteKey::mouse(PadMouseAction::LeftClick).repeats());
        assert!(!PaletteKey::modifier(PadModifier::Shift).repeats());
    }

    #[test]
    fn a_tap_applies_a_modifier_to_the_next_key_only() {
        let mut palette = KeyPalette::new();
        assert!(palette.press(&PaletteKey::modifier(PadModifier::Control), 1.0, None).is_empty());
        assert_eq!(palette.latch.state(PadModifier::Control), LatchState::Once);
        let sent = palette.press(&PaletteKey::special(TAB), 2.0, None);
        assert_eq!(sent, vec![down(TAB, flags::CONTROL), up(TAB, flags::CONTROL)]);
        assert_eq!(palette.latch.state(PadModifier::Control), LatchState::Off);
        assert_eq!(palette.press(&PaletteKey::special(TAB), 3.0, None), vec![down(TAB, 0), up(TAB, 0)]);
    }

    #[test]
    fn a_second_tap_soon_after_holds_the_modifier_until_it_is_tapped_again() {
        let mut palette = KeyPalette::new();
        let control = PaletteKey::modifier(PadModifier::Control);
        palette.press(&control, 1.0, None);
        let locked = palette.press(&control, 1.2, None);
        assert_eq!(locked, vec![InputEvent::FlagsChanged { key_code: PadModifier::Control.key_code(), modifiers: flags::CONTROL }]);
        // Every key meanwhile carries it, and it stays.
        assert_eq!(palette.press(&PaletteKey::special(LEFT), 2.0, None), vec![down(LEFT, flags::CONTROL), up(LEFT, flags::CONTROL)]);
        assert_eq!(palette.latch.state(PadModifier::Control), LatchState::Locked);
        let released = palette.press(&control, 3.0, None);
        assert_eq!(released, vec![InputEvent::FlagsChanged { key_code: PadModifier::Control.key_code(), modifiers: 0 }]);
    }

    #[test]
    fn a_slow_second_tap_cancels_the_modifier() {
        let mut palette = KeyPalette::new();
        let shift = PaletteKey::modifier(PadModifier::Shift);
        palette.press(&shift, 1.0, None);
        assert!(palette.press(&shift, 2.0, None).is_empty());
        assert_eq!(palette.latch.state(PadModifier::Shift), LatchState::Off);
    }

    #[test]
    fn text_and_clicks_spend_a_modifier_that_applies_once() {
        let mut palette = KeyPalette::new();
        palette.press(&PaletteKey::modifier(PadModifier::Shift), 1.0, None);
        assert_eq!(palette.press(&PaletteKey::text("|"), 2.0, None), vec![InputEvent::Text { value: "|".into() }]);
        assert_eq!(palette.latch.state(PadModifier::Shift), LatchState::Off);
        palette.press(&PaletteKey::modifier(PadModifier::Shift), 3.0, None);
        let click = palette.press(&PaletteKey::mouse(PadMouseAction::LeftClick), 4.0, Some(NormalizedPoint { x: 0.2, y: 0.8 }));
        assert_eq!(click.len(), 3);
        assert!(matches!(click[0], InputEvent::MouseMove { modifiers, .. } if modifiers == flags::SHIFT));
        let wheel = palette.press(&PaletteKey::mouse(PadMouseAction::WheelUp), 5.0, None);
        assert!(matches!(&wheel[0], InputEvent::Scroll { value } if value.position == MIDDLE && value.delta_y == 1));
    }

    #[test]
    fn a_typed_character_is_a_shortcut_while_control_applies() {
        let mut palette = KeyPalette::new();
        assert_eq!(palette.typed("c"), None);
        palette.press(&PaletteKey::modifier(PadModifier::Control), 1.0, None);
        assert_eq!(palette.typed("c"), Some(vec![down(0x08, flags::CONTROL), up(0x08, flags::CONTROL)]));
        // Spent; and a longer text or a character without a key is ordinary text.
        assert_eq!(palette.typed("c"), None);
        palette.press(&PaletteKey::modifier(PadModifier::Command), 2.0, None);
        assert_eq!(palette.typed("ab"), None);
        assert_eq!(palette.typed("あ"), None);
        // Shift alone does not make shortcuts.
        let mut shifted = KeyPalette::new();
        shifted.press(&PaletteKey::modifier(PadModifier::Shift), 1.0, None);
        assert_eq!(shifted.typed("c"), None);
    }

    #[test]
    fn release_all_lets_go_of_locked_modifiers_and_clears_the_rest() {
        let mut latch = ModifierLatch::default();
        latch.lock(PadModifier::Control);
        latch.tap(PadModifier::Shift, 1.0);
        let events = latch.release_all();
        assert_eq!(events, vec![InputEvent::FlagsChanged { key_code: PadModifier::Control.key_code(), modifiers: 0 }]);
        assert_eq!(latch.active_flags(), 0);
        assert!(latch.release_all().is_empty());
    }
}

//! The keys of the stage (A-11): a hardware keyboard's keys as Mac key codes, and the key palette (the bar of Escape, Tab,
//! Control, the arrows… above the software keyboard) with the state of its modifiers. Both are models of
//! `dm_client_core`; the modifiers the bar holds apply to the keys of the hardware keyboard too.

use dm_client_core::gamepad_keys::{PadBinding, PadModifier, PadMouseAction};
use dm_client_core::hardware_keys::{modifier_flags_from_meta_state, HardwareKeyboard, KeyInput};
use dm_client_core::local_ime_keys::{is_typing_key, KeyEventFacts, KeyOwner, KeyOwnership};
use dm_client_core::on_screen_keyboard_input::OnScreenKeyboardInput;
use dm_client_core::on_screen_keyboard_layout::{Key, Kind};
use dm_protocol::ServerPlatform;
use std::sync::Arc;

use dm_client_core::key_palette::{FloatingPlacement, KeyPalette, KeyPaletteLibrary, LatchState};
use dm_protocol::{InputEvent, NormalizedPoint};

use crate::key_remap_store::KeyRemapStore;
use crate::palette_store::PaletteStore;

/// A mouse icon shown on a key palette cap when the key has no custom label (matching iOS SF Symbols).
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum MouseCap {
    Click,
    RightClick,
    MiddleClick,
    ScrollUp,
    ScrollDown,
    ScrollLeft,
    ScrollRight,
}

impl From<PadMouseAction> for MouseCap {
    fn from(action: PadMouseAction) -> Self {
        match action {
            PadMouseAction::LeftClick => Self::Click,
            PadMouseAction::RightClick => Self::RightClick,
            PadMouseAction::MiddleClick => Self::MiddleClick,
            PadMouseAction::WheelUp => Self::ScrollUp,
            PadMouseAction::WheelDown => Self::ScrollDown,
            PadMouseAction::WheelLeft => Self::ScrollLeft,
            PadMouseAction::WheelRight => Self::ScrollRight,
        }
    }
}

/// One cap of the bar, as the screen draws it.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PaletteCap {
    /// What the cap shows (a mouse action has its English name).
    pub title: String,
    /// Kept pressed, it repeats (moving and deleting, the wheel).
    pub repeats: bool,
    pub modifier: Option<ModifierCap>,
    /// Mouse icon to display when no custom label overrides it.
    pub mouse: Option<MouseCap>,
}

/// A modifier's cap: how it is pressed now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ModifierCap {
    Off,
    /// Applies to the next key.
    Once,
    /// Held down until tapped again.
    Locked,
}

impl From<LatchState> for ModifierCap {
    fn from(state: LatchState) -> Self {
        match state {
            LatchState::Off => Self::Off,
            LatchState::Once => Self::Once,
            LatchState::Locked => Self::Locked,
        }
    }
}

/// Where the floating bar sits (`FloatingPlacement`); see `palette_floating_layout`.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct FloatingLayout {
    /// Where it was left, as fractions of the area it floats in.
    pub x: f64,
    pub y: f64,
    /// Folded into one round button.
    pub is_collapsed: bool,
}

/// The center (dp) of a floating bar of `width` x `height` at `position` (fractions of the area), kept wholly on screen with
/// a margin and above what the keyboard covers (`visible_height`, dp).
#[uniffi::export]
pub fn floating_palette_center(position: crate::stage_viewport::Pair, width: f64, height: f64, area_width: f64, area_height: f64, visible_height: f64) -> crate::stage_viewport::Pair {
    let (x, y) = FloatingPlacement::center((position.x, position.y), (width, height), (area_width, area_height), visible_height);
    crate::stage_viewport::Pair { x, y }
}

/// The position (fractions of the area) of a floating bar centered at `center` (dp).
#[uniffi::export]
pub fn floating_palette_position(center: crate::stage_viewport::Pair, area_width: f64, area_height: f64) -> crate::stage_viewport::Pair {
    let (x, y) = FloatingPlacement::position((center.x, center.y), (area_width, area_height));
    crate::stage_viewport::Pair { x, y }
}

/// The key an app's preset is remembered by (a bundle id on a Mac, what the server gives on Windows, the entire screen as
/// one); the same app has the same key on every server.
#[uniffi::export]
pub fn palette_app_key(app_id: String, app_name: String, is_display: bool) -> String {
    KeyPaletteLibrary::app_key(Some(&app_id), &app_name, is_display)
}

pub struct StageKeys {
    keyboard: HardwareKeyboard,
    palette: KeyPalette,
    /// The presets and what each app uses, shared by every connection.
    store: Arc<PaletteStore>,
    /// The modifiers of the soft key that is down now: its repeats and its release carry what its press carried.
    soft_flags: u64,
    /// Who got the press of each key while the window types with the device's own input method (A-43).
    ownership: KeyOwnership,
    /// The user's key remapping rules, shared by every connection (A-44), and what this keyboard last read of them.
    remap: Arc<KeyRemapStore>,
    remap_applied: Option<(u64, ServerPlatform)>,
    /// The keyboard drawn in the lower half of the stage (A-75), and what it last read of the rules.
    screen: OnScreenKeyboardInput,
    screen_remap_applied: Option<(u64, ServerPlatform)>,
}

impl StageKeys {
    pub fn new(store: Arc<PaletteStore>, remap: Arc<KeyRemapStore>) -> Self {
        Self {
            keyboard: HardwareKeyboard::new(),
            palette: KeyPalette::new(),
            store,
            soft_flags: 0,
            ownership: KeyOwnership::new(),
            remap,
            remap_applied: None,
            screen: OnScreenKeyboardInput::new(),
            screen_remap_applied: None,
        }
    }

    /// Gives the keyboard the rules for the server's platform when they (or the platform) are not the ones it has.
    fn sync_remap(&mut self, platform: ServerPlatform) {
        let wanted = (self.remap.revision(), platform);
        if self.remap_applied != Some(wanted) {
            self.keyboard.set_remap_rules(&self.remap.rules(platform));
            self.remap_applied = Some(wanted);
        }
    }

    /// The name of the preset the app uses.
    pub fn name(&self, app: &str) -> String {
        self.store.preset_for_app(app).name
    }

    /// Whether the preset the app uses is a built-in one (its name is English, which the app translates).
    pub fn is_built_in(&self, app: &str) -> bool {
        self.store.preset_for_app(app).is_built_in
    }

    /// The caps of the preset the app uses, with the state of the modifiers now.
    pub fn caps(&self, app: &str) -> Vec<PaletteCap> {
        self.store
            .preset_for_app(app)
            .keys
            .iter()
            .map(|key| PaletteCap {
                title: key.cap_title(),
                repeats: key.repeats(),
                modifier: match &key.kind {
                    PadBinding::Modifier(modifier) => Some(self.palette.latch.state(*modifier).into()),
                    _ => None,
                },
                mouse: if key.title.as_deref().unwrap_or("").is_empty() {
                    match &key.kind {
                        PadBinding::Mouse(action) => Some((*action).into()),
                        _ => None,
                    }
                } else {
                    None
                },
            })
            .collect()
    }

    /// Gives the app the next preset (the bar's first cap).
    pub fn choose_next(&self, app: &str, app_name: &str) {
        self.store.choose_next(app, app_name);
    }

    /// A key of the app's bar was pressed (`time_seconds`: any clock that only goes forward).
    pub fn press(&mut self, app: &str, key: usize, time_seconds: f64, pointer: Option<(f64, f64)>) -> Vec<InputEvent> {
        let Some(key) = self.store.preset_for_app(app).keys.get(key).cloned() else { return Vec::new() };
        let pointer = pointer.map(|(x, y)| NormalizedPoint { x, y });
        self.palette.press(&key, time_seconds, pointer)
    }

    /// A character from the software keyboard, sent as a shortcut when a modifier other than Shift applies.
    pub fn typed(&mut self, text: &str) -> Option<Vec<InputEvent>> {
        self.palette.typed(text)
    }

    /// The modifiers the bar holds down (the locked ones), as event flags.
    pub fn locked_flags(&self) -> u64 {
        self.palette.latch.locked_flags()
    }

    /// The key remapping rules that apply to a server of `platform` (what a key recording writes down, G-89).
    pub(crate) fn remap_rules(&self, platform: ServerPlatform) -> Vec<dm_client_core::key_remap::KeyRemapRule> {
        self.remap.rules(platform)
    }

    /// A key of a hardware keyboard: what to send, or `None` when it stays with the device. `is_jis`: the layout that applies
    /// says the keyboard is a Japanese one (`ResolvedLayout::is_jis`), so the grave accent's position is 半角/全角 (A-42).
    ///
    /// `is_local_input`: the window types with the device's own input method (A-43), so the rules of the keys that type rest,
    /// Ctrl+A included (they do on the other clients): the rules apply to the keys that do not type.
    pub fn hardware_key(&mut self, input: KeyInput, is_jis: bool, platform: ServerPlatform, is_local_input: bool) -> Option<Vec<InputEvent>> {
        self.sync_remap(platform);
        self.keyboard.set_typing_rules_rest(is_local_input);
        let palette = &mut self.palette;
        self.keyboard.handle_with(input, is_jis, |key_code| {
            let is_modifier = PadModifier::ALL.iter().any(|modifier| modifier.key_code() == key_code) || key_code == 0x36 || key_code == 0x39;
            // What the bar holds goes on the keys; what it held "once" is spent by the key that comes first.
            if input.is_down && !input.is_repeat && !is_modifier {
                palette.latch.apply(0)
            } else {
                palette.latch.locked_flags()
            }
        })
    }

    /// A key the software keyboard sent as an event (Return, Backspace, Tab, the arrows…; `key_code` is a Mac key code), with
    /// the modifiers of the bar on it as for a hardware key (A-25, `TextInputBar.sendKey` on iOS): what the bar holds
    /// "once" is spent by the press that comes first, and the repeats and the release carry the flags of that press.
    pub fn soft_key(&mut self, key_code: u16, is_down: bool, is_repeat: bool) -> Vec<InputEvent> {
        if is_down && !is_repeat {
            self.soft_flags = self.palette.latch.apply(0);
        }
        let modifiers = self.soft_flags;
        if !is_down {
            self.soft_flags = self.palette.latch.locked_flags();
        }
        vec![InputEvent::Key { key_code, is_down, is_repeat, modifiers }]
    }

    /// Whether a key of a hardware keyboard goes to the remote window (`true`) or stays with the device's input method
    /// (`false`) while the window types with the device's own input method (A-43, `dm_client_core::local_ime_keys`). The
    /// bar's locked modifiers count as held: a locked ⌘ makes a letter a shortcut.
    /// A key with a remapping rule that is not a typing key goes to the remote window (remapped) even where the input method
    /// would have taken it.
    pub fn local_ime_key_is_remote(&mut self, input: KeyInput, is_jis: bool, platform: ServerPlatform, is_composing: bool) -> bool {
        let identity = if input.scan_code > 0 { input.scan_code } else { -input.key_code };
        let key_code = self.keyboard.wire_key_code(&input, is_jis);
        let modifiers = modifier_flags_from_meta_state(input.meta_state) | self.palette.latch.locked_flags();
        let forces_remote = key_code.is_some_and(|code| !is_typing_key(code) && self.remap.has_rule(platform, code));
        let facts = KeyEventFacts { identity, key_code, modifiers, is_down: input.is_down, is_repeat: input.is_repeat };
        self.ownership.owner(facts, is_composing, forces_remote) == KeyOwner::Remote
    }

    /// A key of the keyboard drawn on the screen went down (`usage`: the key's, or its `function_usage` while fn is on). The
    /// bar's modifiers go on it as on a hardware key: what it held "once" is spent.
    pub fn screen_key_down(&mut self, key: &Key, usage: i32, kind: Kind, platform: ServerPlatform) -> Vec<InputEvent> {
        let wanted = (self.remap.revision(), platform);
        if self.screen_remap_applied != Some(wanted) {
            self.screen.set_remap_rules(&self.remap.rules(platform));
            self.screen_remap_applied = Some(wanted);
        }
        self.screen.set_is_jis(kind == Kind::Jis);
        let palette = &mut self.palette;
        self.screen.down(key, usage, || palette.latch.apply(0))
    }

    /// A key of that keyboard went up (`is_cancelled`: the system took the touch). A modifier tapped by itself is one of the
    /// bar's: it applies to the next key, or stays down when tapped twice. `time_seconds`: the clock of [`Self::press`].
    pub fn screen_key_up(&mut self, usage: i32, is_cancelled: bool, time_seconds: f64) -> Vec<InputEvent> {
        let up = self.screen.up(usage, is_cancelled, self.palette.latch.locked_flags());
        let mut events = up.events;
        if let Some(modifier) = up.tapped {
            events.extend(self.palette.latch.tap(modifier, time_seconds));
        }
        events
    }

    /// The modifiers under a finger there were held long enough to be down on the remote machine.
    pub fn screen_keys_hold(&mut self) -> Vec<InputEvent> {
        self.screen.engage_held_modifiers()
    }

    /// One repeat of the key held there, or `None` when none repeats (any more).
    pub fn screen_key_repeat(&mut self) -> Option<Vec<InputEvent>> {
        let events = self.screen.repeat_tick();
        self.screen.is_repeating().then_some(events)
    }

    /// Whether a key held there repeats.
    pub fn is_screen_key_repeating(&self) -> bool {
        self.screen.is_repeating()
    }

    /// The modifiers for a click or a scroll of the trackpad beside that keyboard: under a finger there, or locked.
    pub fn screen_pointer_modifiers(&mut self) -> u64 {
        self.screen.modifiers_for_pointer() | self.palette.latch.locked_flags()
    }

    /// What that keyboard shows of the modifiers and Caps Lock.
    pub fn screen_keyboard_state(&self) -> crate::screen_keyboard::ScreenKeyboardState {
        crate::screen_keyboard::ScreenKeyboardState {
            control: self.palette.latch.state(PadModifier::Control).into(),
            option: self.palette.latch.state(PadModifier::Option).into(),
            shift: self.palette.latch.state(PadModifier::Shift).into(),
            command: self.palette.latch.state(PadModifier::Command).into(),
            is_caps_lock_on: self.screen.is_caps_lock_on(),
        }
    }

    /// Lets go of the keys of that keyboard only (it goes, or the panel changes); the bar keeps its modifiers.
    pub fn release_screen_keys(&mut self) -> Vec<InputEvent> {
        self.screen.release_all()
    }

    /// Lets go of what the keyboards hold and of the bar's locked modifiers (the window stops getting keys).
    pub fn release_all(&mut self) -> Vec<InputEvent> {
        self.ownership.release_all();
        let mut events = self.keyboard.release_all();
        events.extend(self.screen.release_all());
        events.extend(self.palette.latch.release_all());
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(scan_code: i32, is_down: bool) -> KeyInput {
        KeyInput { scan_code, key_code: 0, meta_state: 0, is_down, is_repeat: false }
    }

    const APP: &str = "com.apple.Terminal";

    fn key_with(scan_code: i32, meta_state: i32, is_down: bool, is_repeat: bool) -> KeyInput {
        KeyInput { scan_code, key_code: 0, meta_state, is_down, is_repeat }
    }

    const META_CTRL: i32 = 0x1000;
    const META_ALT: i32 = 0x2;

    #[test]
    fn with_the_devices_input_method_letters_and_its_keys_stay_on_the_device() {
        let mut keys = stage_keys();
        let is_jis = true;
        // A (30), 半角/全角 (85), 変換 (92), 無変換 (94), カタカナひらがな (93), Caps Lock (58).
        for scan in [30, 85, 92, 94, 93, 58] {
            assert!(!keys.local_ime_key_is_remote(key_with(scan, 0, true, false), is_jis, ServerPlatform::MacOs, false), "scan {scan}");
            assert!(!keys.local_ime_key_is_remote(key_with(scan, 0, false, false), is_jis, ServerPlatform::MacOs, false), "release of {scan}");
        }
    }

    #[test]
    fn with_the_devices_input_method_shortcuts_and_editing_keys_go_to_the_remote_window() {
        let mut keys = stage_keys();
        let is_jis = false;
        // Ctrl+A, Return (28), the left arrow (105), F5 (63).
        assert!(keys.local_ime_key_is_remote(key_with(30, META_CTRL, true, false), is_jis, ServerPlatform::MacOs, false));
        assert!(keys.local_ime_key_is_remote(key_with(28, 0, true, false), is_jis, ServerPlatform::MacOs, false));
        assert!(keys.local_ime_key_is_remote(key_with(105, 0, true, false), is_jis, ServerPlatform::MacOs, false));
        assert!(keys.local_ime_key_is_remote(key_with(63, 0, true, false), is_jis, ServerPlatform::MacOs, false));
        // While composing, Return and the arrows are the input method's; a shortcut still is not.
        assert!(!keys.local_ime_key_is_remote(key_with(28, 0, true, false), is_jis, ServerPlatform::MacOs, true));
        assert!(keys.local_ime_key_is_remote(key_with(30, META_CTRL, true, false), is_jis, ServerPlatform::MacOs, true));
    }

    #[test]
    fn with_the_devices_input_method_alt_chords_and_ctrl_space_stay_on_the_device() {
        let mut keys = stage_keys();
        let is_jis = false;
        assert!(!keys.local_ime_key_is_remote(key_with(30, META_ALT, true, false), is_jis, ServerPlatform::MacOs, false), "Alt+A types a symbol");
        assert!(!keys.local_ime_key_is_remote(key_with(57, META_CTRL, true, false), is_jis, ServerPlatform::MacOs, false), "Ctrl+Space switches the input source");
    }

    #[test]
    fn a_release_goes_where_its_press_went_even_when_composing_began_meanwhile() {
        let mut keys = stage_keys();
        let is_jis = false;
        assert!(keys.local_ime_key_is_remote(key_with(28, 0, true, false), is_jis, ServerPlatform::MacOs, false));
        assert!(keys.local_ime_key_is_remote(key_with(28, 0, true, true), is_jis, ServerPlatform::MacOs, true), "a repeat");
        assert!(keys.local_ime_key_is_remote(key_with(28, 0, false, false), is_jis, ServerPlatform::MacOs, true), "the release");
    }

    #[test]
    fn a_locked_command_of_the_bar_makes_a_letter_a_shortcut_for_the_remote_window() {
        let mut keys = stage_keys();
        let is_jis = false;
        assert!(!keys.local_ime_key_is_remote(key_with(30, 0, true, false), is_jis, ServerPlatform::MacOs, false), "a letter types");
        keys.local_ime_key_is_remote(key_with(30, 0, false, false), is_jis, ServerPlatform::MacOs, false);
        keys.palette.latch.lock(PadModifier::Command);
        assert!(keys.local_ime_key_is_remote(key_with(30, 0, true, false), is_jis, ServerPlatform::MacOs, false), "⌘ is locked on the bar: a shortcut");
    }

    fn stage_keys() -> StageKeys {
        StageKeys::new(Arc::new(PaletteStore::in_memory()), Arc::new(KeyRemapStore::in_memory()))
    }

    #[test]
    fn the_bar_shows_the_preset_of_the_app_with_its_caps() {
        let keys = stage_keys();
        assert_eq!(keys.name(APP), "Standard");
        assert!(keys.is_built_in(APP));
        let caps = keys.caps(APP);
        assert_eq!(caps.len(), 10);
        assert_eq!(caps[0].title, "esc");
        assert_eq!(caps[2].modifier, Some(ModifierCap::Off));
        assert!(caps.get(9).is_some_and(|cap| cap.repeats));
    }

    #[test]
    fn choosing_changes_only_the_bar_of_that_app() {
        let keys = stage_keys();
        keys.choose_next(APP, "Terminal");
        assert_eq!(keys.name(APP), "Terminal");
        assert_eq!(keys.name("com.apple.TextEdit"), "Standard");
    }

    #[test]
    fn the_app_key_is_the_bundle_id_else_the_name() {
        assert_eq!(palette_app_key("com.apple.Terminal".into(), "Terminal".into(), false), "com.apple.Terminal");
        assert_eq!(palette_app_key(String::new(), "Notepad".into(), false), "name:Notepad");
        assert_eq!(palette_app_key("com.apple.Terminal".into(), "Terminal".into(), true), "display");
    }

    #[test]
    fn a_modifier_cap_shows_its_state_and_a_key_spends_it() {
        let mut keys = stage_keys();
        // Standard: esc, tab, control, option, command, shift, ← ↑ ↓ →.
        assert!(keys.press(APP, 2, 1.0, None).is_empty());
        assert_eq!(keys.caps(APP)[2].modifier, Some(ModifierCap::Once));
        let sent = keys.press(APP, 1, 2.0, None);
        assert_eq!(sent.len(), 2);
        assert_eq!(keys.caps(APP)[2].modifier, Some(ModifierCap::Off));
        assert!(keys.press(APP, 99, 3.0, None).is_empty());
    }

    #[test]
    fn the_bars_modifier_goes_on_the_hardware_keyboards_key_once() {
        let mut keys = stage_keys();
        keys.press(APP, 4, 1.0, None); // command, once
        let sent = keys.hardware_key(input(46, true), false, ServerPlatform::MacOs, false).expect("sent"); // C
        assert!(matches!(sent[0], InputEvent::Key { key_code: 0x08, is_down: true, modifiers, .. } if modifiers != 0));
        // Spent: the next key has none.
        let next = keys.hardware_key(input(30, true), false, ServerPlatform::MacOs, false).expect("sent");
        assert!(matches!(next[0], InputEvent::Key { key_code: 0x00, modifiers: 0, .. }));
    }

    #[test]
    fn the_bars_modifier_goes_on_a_soft_key_once_and_its_release_carries_it() {
        let mut keys = stage_keys();
        keys.press(APP, 2, 1.0, None); // control, once
        let down = keys.soft_key(0x33, true, false); // Backspace, as the software keyboard sends it
        let flags = match down[0] {
            InputEvent::Key { key_code: 0x33, is_down: true, modifiers, .. } => modifiers,
            ref other => panic!("not a key down: {other:?}"),
        };
        assert_ne!(flags, 0, "control is on the key");
        assert_eq!(keys.caps(APP)[2].modifier, Some(ModifierCap::Off), "spent");
        // The release and a repeat carry the flags of the press, whatever the bar holds by then.
        assert!(matches!(keys.soft_key(0x33, true, true)[0], InputEvent::Key { modifiers, .. } if modifiers == flags));
        assert!(matches!(keys.soft_key(0x33, false, false)[0], InputEvent::Key { is_down: false, modifiers, .. } if modifiers == flags));
        // The next key has none.
        assert!(matches!(keys.soft_key(0x24, true, false)[0], InputEvent::Key { key_code: 0x24, modifiers: 0, .. }));
    }

    #[test]
    fn a_locked_modifier_stays_on_every_soft_key() {
        let mut keys = stage_keys();
        keys.press(APP, 2, 1.0, None);
        keys.press(APP, 2, 1.2, None); // locked
        let first = keys.soft_key(0x30, true, false);
        keys.soft_key(0x30, false, false);
        let second = keys.soft_key(0x30, true, false);
        let flags = |events: &[InputEvent]| match events[0] {
            InputEvent::Key { modifiers, .. } => modifiers,
            _ => unreachable!(),
        };
        assert_ne!(flags(&first), 0);
        assert_eq!(flags(&first), flags(&second));
    }

    #[test]
    fn release_all_lets_go_of_keys_and_locked_modifiers() {
        let mut keys = stage_keys();
        keys.press(APP, 2, 1.0, None);
        keys.press(APP, 2, 1.2, None); // locked
        keys.hardware_key(input(30, true), false, ServerPlatform::MacOs, false);
        let released = keys.release_all();
        assert_eq!(released.len(), 2);
        assert_eq!(keys.caps(APP)[2].modifier, Some(ModifierCap::Off));
    }

    #[test]
    fn a_key_held_before_the_input_method_changes_is_let_go_by_the_release_before_the_change() {
        // R4 (review of 2026-11-24): A is held for the remote window, then the stage turns to the device's input method.
        // `ClientViewModel.chooseLocalInputMethod` lets go of the keys first: A goes up on the server, and the release of the
        // physical key that follows is the input method's, with nothing left on the server for a later release_all.
        let mut keys = stage_keys();
        let is_jis = false;
        let platform = ServerPlatform::MacOs;
        assert!(keys.hardware_key(input(30, true), is_jis, platform, false).is_some());
        let released = keys.release_all();
        assert!(matches!(released.as_slice(), [InputEvent::Key { is_down: false, .. }]), "{released:?}");
        assert!(!keys.local_ime_key_is_remote(input(30, false), is_jis, platform, false), "the release is the input method's now");
        assert!(keys.release_all().is_empty());
    }

    #[test]
    fn the_floating_bar_is_placed_and_read_back_through_the_bridge() {
        let area = (800.0, 400.0);
        let at = crate::stage_viewport::Pair { x: 0.5, y: 0.9 };
        // Where it was left fits: it stays there, and reads back as the same position.
        let center = floating_palette_center(at, 300.0, 50.0, area.0, area.1, 400.0);
        assert_eq!((center.x, center.y), (400.0, 360.0));
        let position = floating_palette_position(center, area.0, area.1);
        assert_eq!((position.x, position.y), (0.5, 0.9));
        // The keyboard covers the lower half: the bar is lifted above it, and what is read back is where it now is.
        let lifted = floating_palette_center(at, 300.0, 50.0, area.0, area.1, 200.0);
        assert_eq!((lifted.x, lifted.y), (400.0, 200.0 - 8.0 - 25.0));
        assert_eq!(floating_palette_position(lifted, area.0, area.1).y, 167.0 / 400.0);
    }

    #[test]
    fn a_modifier_tapped_on_the_screen_keyboard_is_the_bars_and_goes_on_the_next_key_there() {
        use dm_client_core::on_screen_keyboard_layout::{OnScreenKeyboardLayout, Style};
        let mut keys = stage_keys();
        let layout = OnScreenKeyboardLayout::new(Kind::Jis, Style::Mac, false);
        let key = |usage: i32| layout.keys.iter().find(|key| key.usage == usage).expect("key").clone();
        let platform = ServerPlatform::MacOs;
        // The left Shift (0xE1), tapped: nothing is sent, the bar shows it, B (0x05) has it and spends it.
        assert!(keys.screen_key_down(&key(0xE1), 0xE1, Kind::Jis, platform).is_empty());
        assert!(keys.screen_key_up(0xE1, false, 1.0).is_empty());
        assert_eq!(keys.screen_keyboard_state().shift, ModifierCap::Once);
        let sent = keys.screen_key_down(&key(0x05), 0x05, Kind::Jis, platform);
        assert!(matches!(sent.as_slice(), [InputEvent::Key { key_code: 0x0B, is_down: true, modifiers, .. }] if *modifiers != 0), "{sent:?}");
        assert_eq!(keys.screen_keyboard_state().shift, ModifierCap::Off);
        // Held, it repeats until everything is let go.
        assert!(keys.is_screen_key_repeating());
        assert!(matches!(keys.screen_key_repeat().as_deref(), Some([InputEvent::Key { is_repeat: true, .. }])));
        assert!(matches!(keys.release_all().as_slice(), [InputEvent::Key { key_code: 0x0B, is_down: false, .. }]));
        assert!(keys.screen_key_repeat().is_none());
    }

    #[test]
    fn a_modifier_under_a_finger_goes_on_the_trackpads_click_and_is_no_tap_then() {
        use dm_client_core::on_screen_keyboard_layout::{OnScreenKeyboardLayout, Style};
        let mut keys = stage_keys();
        let layout = OnScreenKeyboardLayout::new(Kind::Ansi, Style::Mac, false);
        let command = layout.keys.iter().find(|key| key.usage == 0xE3).expect("key").clone();
        keys.screen_key_down(&command, 0xE3, Kind::Ansi, ServerPlatform::MacOs);
        assert_eq!(keys.screen_pointer_modifiers(), PadModifier::Command.mask());
        assert!(keys.screen_key_up(0xE3, false, 1.0).is_empty());
        assert_eq!(keys.screen_keyboard_state().command, ModifierCap::Off);
    }

    #[test]
    fn mouse_cap_icon_applies_only_without_custom_label() {
        let store = Arc::new(PaletteStore::in_memory());
        let base_id = store.presets()[0].id;
        let custom = store.duplicate(base_id, "Mouse").expect("duplicate preset");
        let base_len = custom.keys.len();
        assert!(store.add_key(
            custom.id,
            dm_client_core::key_palette::PaletteKey::new(PadBinding::Mouse(PadMouseAction::RightClick)),
        ));
        assert!(store.add_key(
            custom.id,
            dm_client_core::key_palette::PaletteKey {
                title: Some("RC".into()),
                kind: PadBinding::Mouse(PadMouseAction::RightClick),
            },
        ));
        assert!(store.choose("app.mouse", "MouseApp", custom.id));
        let keys = StageKeys::new(store, Arc::new(KeyRemapStore::in_memory()));
        let caps = keys.caps("app.mouse");
        assert_eq!(caps[base_len].mouse, Some(MouseCap::RightClick));
        assert_eq!(caps[base_len + 1].mouse, None);
        assert_eq!(caps[base_len + 1].title, "RC");
    }

    fn keys_with_rule(platform: ServerPlatform, from: u16, to: u16) -> StageKeys {
        let remap = Arc::new(KeyRemapStore::in_memory());
        assert!(remap.add(platform, dm_client_core::key_remap::KeyRemapRule { from, to: dm_client_core::key_remap::KeyChord { key_code: to, modifiers: 0 } }));
        StageKeys::new(Arc::new(PaletteStore::in_memory()), remap)
    }

    #[test]
    fn the_rules_of_the_servers_platform_are_applied_and_the_other_platforms_are_not() {
        // 無変換 (scan 94, wire 0x101) is 英数 (0x66) for a Windows server.
        let mut keys = keys_with_rule(ServerPlatform::Windows, 0x101, 0x66);
        let down = keys.hardware_key(key_with(94, 0, true, false), true, ServerPlatform::Windows, false).expect("sent");
        assert!(matches!(down.as_slice(), [InputEvent::Key { key_code: 0x66, is_down: true, .. }]), "{down:?}");
        keys.hardware_key(key_with(94, 0, false, false), true, ServerPlatform::Windows, false);
        let other = keys.hardware_key(key_with(94, 0, true, false), true, ServerPlatform::MacOs, false).expect("sent");
        assert!(matches!(other.as_slice(), [InputEvent::Key { key_code: 0x101, is_down: true, .. }]), "{other:?}");
    }

    #[test]
    fn a_rule_added_later_applies_to_the_next_key_without_a_new_keyboard() {
        let remap = Arc::new(KeyRemapStore::in_memory());
        let mut keys = StageKeys::new(Arc::new(PaletteStore::in_memory()), Arc::clone(&remap));
        let first = keys.hardware_key(key_with(94, 0, true, false), true, ServerPlatform::MacOs, false).expect("sent");
        assert!(matches!(first.as_slice(), [InputEvent::Key { key_code: 0x101, .. }]));
        keys.hardware_key(key_with(94, 0, false, false), true, ServerPlatform::MacOs, false);
        let rule = dm_client_core::key_remap::KeyRemapRule { from: 0x101, to: dm_client_core::key_remap::KeyChord { key_code: 0x66, modifiers: 0 } };
        assert!(remap.add(ServerPlatform::MacOs, rule));
        let second = keys.hardware_key(key_with(94, 0, true, false), true, ServerPlatform::MacOs, false).expect("sent");
        assert!(matches!(second.as_slice(), [InputEvent::Key { key_code: 0x66, .. }]), "{second:?}");
    }

    /// Review R5 (2026-11-24): with the device's own input method the rules of the keys that type rest, as on the other
    /// clients, a shortcut included: Ctrl+A stays Ctrl+A though A has a rule. Without it the rule applies.
    #[test]
    fn the_rule_of_a_typing_key_rests_with_the_devices_input_method_also_in_a_shortcut() {
        // A (scan 30, wire 0x00) is B (0x0B).
        let mut keys = keys_with_rule(ServerPlatform::MacOs, 0x00, 0x0B);
        let ctrl_a = |keys: &mut StageKeys, is_down: bool, is_local_input: bool| {
            keys.hardware_key(key_with(30, META_CTRL, is_down, false), false, ServerPlatform::MacOs, is_local_input).expect("sent")
        };
        let remapped = ctrl_a(&mut keys, true, false);
        assert!(matches!(remapped.as_slice(), [InputEvent::Key { key_code: 0x0B, is_down: true, .. }]), "{remapped:?}");
        ctrl_a(&mut keys, false, false);
        let resting = ctrl_a(&mut keys, true, true);
        assert!(matches!(resting.as_slice(), [InputEvent::Key { key_code: 0x00, is_down: true, .. }]), "{resting:?}");
        let up = ctrl_a(&mut keys, false, true);
        assert!(matches!(up.as_slice(), [InputEvent::Key { key_code: 0x00, is_down: false, .. }]), "{up:?}");
    }

    #[test]
    fn a_key_down_by_a_rule_is_let_go_by_it_after_the_mode_changed_and_a_key_that_does_not_type_keeps_its_rule() {
        let mut keys = keys_with_rule(ServerPlatform::MacOs, 0x00, 0x0B);
        let down = keys.hardware_key(input(30, true), false, ServerPlatform::MacOs, false).expect("sent");
        assert!(matches!(down.as_slice(), [InputEvent::Key { key_code: 0x0B, is_down: true, .. }]), "{down:?}");
        // The window changed to the input method's while A was held: its release is still B's.
        let up = keys.hardware_key(input(30, false), false, ServerPlatform::MacOs, true).expect("sent");
        assert!(matches!(up.as_slice(), [InputEvent::Key { key_code: 0x0B, is_down: false, .. }]), "{up:?}");
        // The left arrow (scan 105, wire 0x7B) does not type: its rule applies with the input method too.
        let mut keys = keys_with_rule(ServerPlatform::MacOs, 0x7B, 0x0B);
        let arrow = keys.hardware_key(input(105, true), false, ServerPlatform::MacOs, true).expect("sent");
        assert!(matches!(arrow.as_slice(), [InputEvent::Key { key_code: 0x0B, is_down: true, .. }]), "{arrow:?}");
    }

    #[test]
    fn with_the_devices_input_method_a_remapped_input_method_key_goes_to_the_remote_window_but_a_letter_does_not() {
        let mut keys = keys_with_rule(ServerPlatform::MacOs, 0x101, 0x66);
        // 無変換 would be Gboard's; with a rule it is the remote window's. A rule for a letter does not take it from Gboard.
        assert!(keys.local_ime_key_is_remote(key_with(94, 0, true, false), true, ServerPlatform::MacOs, false));
        assert!(keys.local_ime_key_is_remote(key_with(94, 0, false, false), true, ServerPlatform::MacOs, false));
        let mut keys = keys_with_rule(ServerPlatform::MacOs, 0x00, 0x7B);
        assert!(!keys.local_ime_key_is_remote(key_with(30, 0, true, false), true, ServerPlatform::MacOs, false));
        // Another platform's rule does not count.
        let mut keys = keys_with_rule(ServerPlatform::Windows, 0x101, 0x66);
        assert!(!keys.local_ime_key_is_remote(key_with(94, 0, true, false), true, ServerPlatform::MacOs, false));
    }
}

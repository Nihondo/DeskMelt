//! `DMInput/Gamepad.swift` (`GamepadControl`, `GamepadProfile`, `GamepadKeyMapper`) with the parts of
//! `DMInput/KeyPalette.swift` they use: a game controller sent as keys and mouse buttons, for a server that has no
//! virtual controller (a Mac server, A-08). Each control of the pad is bound to a key, a modifier, a text or a mouse
//! action by a [`GamepadProfile`], and [`GamepadKeyMapper`] turns changes of the pad's values into key presses and
//! releases. The pad is read as [`GamepadValues`] (the units of `GamepadPacket`), the same as for the virtual controller.

use std::collections::{HashMap, HashSet};

use uuid::Uuid;

use dm_core::keymap::{flags, mac};
use dm_protocol::gamepad::buttons;
use dm_protocol::{InputEvent, MouseButton, NormalizedPoint, Scroll};

use crate::gamepad_channel::GamepadValues;

/// A control a profile can bind: a button, a trigger, or one direction of a stick.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PadControl {
    A,
    B,
    X,
    Y,
    LeftShoulder,
    RightShoulder,
    LeftTrigger,
    RightTrigger,
    Back,
    Start,
    LeftStickButton,
    RightStickButton,
    DpadUp,
    DpadDown,
    DpadLeft,
    DpadRight,
    LeftStickUp,
    LeftStickDown,
    LeftStickLeft,
    LeftStickRight,
    RightStickUp,
    RightStickDown,
    RightStickLeft,
    RightStickRight,
}

impl PadControl {
    /// In the order `GamepadControl.allCases` has them.
    pub const ALL: [PadControl; 24] = [
        Self::A,
        Self::B,
        Self::X,
        Self::Y,
        Self::LeftShoulder,
        Self::RightShoulder,
        Self::LeftTrigger,
        Self::RightTrigger,
        Self::Back,
        Self::Start,
        Self::LeftStickButton,
        Self::RightStickButton,
        Self::DpadUp,
        Self::DpadDown,
        Self::DpadLeft,
        Self::DpadRight,
        Self::LeftStickUp,
        Self::LeftStickDown,
        Self::LeftStickLeft,
        Self::LeftStickRight,
        Self::RightStickUp,
        Self::RightStickDown,
        Self::RightStickLeft,
        Self::RightStickRight,
    ];

    /// An analog control counts as pressed beyond this, and as released again below [`Self::RELEASE_THRESHOLD`], so
    /// that a stick held near the edge does not chatter.
    pub const PRESS_THRESHOLD: f32 = 0.5;
    pub const RELEASE_THRESHOLD: f32 = 0.35;

    /// The name a saved profile and the editor know the control by.
    pub fn id(self) -> &'static str {
        match self {
            Self::A => "a",
            Self::B => "b",
            Self::X => "x",
            Self::Y => "y",
            Self::LeftShoulder => "leftShoulder",
            Self::RightShoulder => "rightShoulder",
            Self::LeftTrigger => "leftTrigger",
            Self::RightTrigger => "rightTrigger",
            Self::Back => "back",
            Self::Start => "start",
            Self::LeftStickButton => "leftStickButton",
            Self::RightStickButton => "rightStickButton",
            Self::DpadUp => "dpadUp",
            Self::DpadDown => "dpadDown",
            Self::DpadLeft => "dpadLeft",
            Self::DpadRight => "dpadRight",
            Self::LeftStickUp => "leftStickUp",
            Self::LeftStickDown => "leftStickDown",
            Self::LeftStickLeft => "leftStickLeft",
            Self::LeftStickRight => "leftStickRight",
            Self::RightStickUp => "rightStickUp",
            Self::RightStickDown => "rightStickDown",
            Self::RightStickLeft => "rightStickLeft",
            Self::RightStickRight => "rightStickRight",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|control| control.id() == id)
    }

    /// The English name, which the app translates (`GamepadControl.englishName`).
    pub fn english_name(self) -> &'static str {
        match self {
            Self::A => "A",
            Self::B => "B",
            Self::X => "X",
            Self::Y => "Y",
            Self::LeftShoulder => "Left Shoulder",
            Self::RightShoulder => "Right Shoulder",
            Self::LeftTrigger => "Left Trigger",
            Self::RightTrigger => "Right Trigger",
            Self::Back => "View",
            Self::Start => "Menu",
            Self::LeftStickButton => "Left Stick Press",
            Self::RightStickButton => "Right Stick Press",
            Self::DpadUp => "D-pad Up",
            Self::DpadDown => "D-pad Down",
            Self::DpadLeft => "D-pad Left",
            Self::DpadRight => "D-pad Right",
            Self::LeftStickUp => "Left Stick Up",
            Self::LeftStickDown => "Left Stick Down",
            Self::LeftStickLeft => "Left Stick Left",
            Self::LeftStickRight => "Left Stick Right",
            Self::RightStickUp => "Right Stick Up",
            Self::RightStickDown => "Right Stick Down",
            Self::RightStickLeft => "Right Stick Left",
            Self::RightStickRight => "Right Stick Right",
        }
    }

    /// The button bit behind a digital control, `None` for the analog ones.
    fn button(self) -> Option<u32> {
        Some(match self {
            Self::A => buttons::A,
            Self::B => buttons::B,
            Self::X => buttons::X,
            Self::Y => buttons::Y,
            Self::LeftShoulder => buttons::LEFT_SHOULDER,
            Self::RightShoulder => buttons::RIGHT_SHOULDER,
            Self::Back => buttons::BACK,
            Self::Start => buttons::START,
            Self::LeftStickButton => buttons::LEFT_STICK,
            Self::RightStickButton => buttons::RIGHT_STICK,
            Self::DpadUp => buttons::DPAD_UP,
            Self::DpadDown => buttons::DPAD_DOWN,
            Self::DpadLeft => buttons::DPAD_LEFT,
            Self::DpadRight => buttons::DPAD_RIGHT,
            _ => return None,
        })
    }

    /// How far an analog control is pushed in its direction (0…1), `None` for a button.
    fn amount(self, values: &GamepadValues) -> Option<f32> {
        let stick = |value: i16| f32::from(value) / 32767.0;
        let trigger = |value: u16| f32::from(value) / 65535.0;
        Some(match self {
            Self::LeftTrigger => trigger(values.left_trigger),
            Self::RightTrigger => trigger(values.right_trigger),
            Self::LeftStickUp => stick(values.left_stick_y).max(0.0),
            Self::LeftStickDown => (-stick(values.left_stick_y)).max(0.0),
            Self::LeftStickLeft => (-stick(values.left_stick_x)).max(0.0),
            Self::LeftStickRight => stick(values.left_stick_x).max(0.0),
            Self::RightStickUp => stick(values.right_stick_y).max(0.0),
            Self::RightStickDown => (-stick(values.right_stick_y)).max(0.0),
            Self::RightStickLeft => (-stick(values.right_stick_x)).max(0.0),
            Self::RightStickRight => stick(values.right_stick_x).max(0.0),
            _ => return None,
        })
    }

    /// Whether the control is pressed; an analog one keeps being pressed down to [`Self::RELEASE_THRESHOLD`].
    pub fn is_pressed(self, values: &GamepadValues, was_pressed: bool) -> bool {
        if let Some(button) = self.button() {
            return values.buttons & button != 0;
        }
        let amount = self.amount(values).unwrap_or(0.0);
        amount >= if was_pressed { Self::RELEASE_THRESHOLD } else { Self::PRESS_THRESHOLD }
    }
}

/// A modifier a binding can hold (`KeyPaletteModifier`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PadModifier {
    Control,
    Option,
    Shift,
    Command,
}

impl PadModifier {
    /// The left key of the modifier (`kVK_Control` and the others).
    pub fn key_code(self) -> u16 {
        match self {
            Self::Control => mac::CONTROL,
            Self::Option => mac::OPTION,
            Self::Shift => mac::SHIFT,
            Self::Command => mac::COMMAND,
        }
    }

    /// In the order the Mac writes them (⌃⌥⇧⌘).
    pub const ALL: [PadModifier; 4] = [Self::Control, Self::Option, Self::Shift, Self::Command];

    pub fn symbol(self) -> &'static str {
        match self {
            Self::Control => "⌃",
            Self::Option => "⌥",
            Self::Shift => "⇧",
            Self::Command => "⌘",
        }
    }

    pub fn english_name(self) -> &'static str {
        match self {
            Self::Control => "Control",
            Self::Option => "Option",
            Self::Shift => "Shift",
            Self::Command => "Command",
        }
    }

    pub fn mask(self) -> u64 {
        match self {
            Self::Control => flags::CONTROL,
            Self::Option => flags::OPTION,
            Self::Shift => flags::SHIFT,
            Self::Command => flags::COMMAND,
        }
    }
}

/// A click or a notch of the wheel (`KeyPaletteMouseAction`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PadMouseAction {
    LeftClick,
    RightClick,
    MiddleClick,
    WheelUp,
    WheelDown,
    WheelLeft,
    WheelRight,
}

impl PadMouseAction {
    /// Every action, in the order the key picker lists them (`KeyPaletteMouseAction.allCases`).
    pub const ALL: [PadMouseAction; 7] =
        [Self::LeftClick, Self::RightClick, Self::MiddleClick, Self::WheelUp, Self::WheelDown, Self::WheelLeft, Self::WheelRight];

    /// The button a click presses, `None` for the wheel.
    fn button(self) -> Option<MouseButton> {
        match self {
            Self::LeftClick => Some(MouseButton::Left),
            Self::RightClick => Some(MouseButton::Right),
            Self::MiddleClick => Some(MouseButton::Other),
            _ => None,
        }
    }

    /// What to send for it at `position`: a click (move, press, release) or one notch of the mouse wheel.
    pub fn events(self, position: NormalizedPoint, modifiers: u64) -> Vec<InputEvent> {
        match self.button() {
            Some(button) => vec![
                InputEvent::MouseMove { position, modifiers },
                InputEvent::MouseDown { button, position, click_count: 1, modifiers },
                InputEvent::MouseUp { button, position, click_count: 1, modifiers },
            ],
            None => self.wheel_event(position, modifiers).into_iter().collect(),
        }
    }

    /// Kept pressed, the wheel goes on turning; clicks are sent once per tap.
    pub fn repeats(self) -> bool {
        self.button().is_none()
    }

    pub fn english_name(self) -> &'static str {
        match self {
            Self::LeftClick => "Click",
            Self::RightClick => "Right Click",
            Self::MiddleClick => "Middle Click",
            Self::WheelUp => "Scroll Up",
            Self::WheelDown => "Scroll Down",
            Self::WheelLeft => "Scroll Left",
            Self::WheelRight => "Scroll Right",
        }
    }

    /// One notch of the mouse wheel (lines, not pixels; up and left are positive, as on the Mac).
    fn wheel_event(self, position: NormalizedPoint, modifiers: u64) -> Option<InputEvent> {
        let (delta_x, delta_y) = match self {
            Self::WheelUp => (0, 1),
            Self::WheelDown => (0, -1),
            Self::WheelLeft => (1, 0),
            Self::WheelRight => (-1, 0),
            _ => return None,
        };
        Some(InputEvent::Scroll {
            value: Scroll { position, delta_x, delta_y, is_continuous: false, scroll_phase: 0, momentum_phase: 0, modifiers },
        })
    }
}

/// What a control stands for (`KeyPaletteKey.Kind`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum PadBinding {
    /// A key, alone or with modifiers.
    Key { key_code: u16, modifiers: u64 },
    /// A modifier held down while the control is.
    Modifier(PadModifier),
    /// Text typed as it is, once per press.
    Text(String),
    Mouse(PadMouseAction),
}

impl PadBinding {
    pub const fn key(key_code: u16) -> Self {
        Self::Key { key_code, modifiers: 0 }
    }

    /// The key of a character on a US keyboard (`KeyPaletteKey.combination(0, character)`), or its text.
    pub fn character(character: char) -> Self {
        match ansi_key(character) {
            Some((key_code, needs_shift)) => {
                Self::Key { key_code, modifiers: if needs_shift { flags::SHIFT } else { 0 } }
            }
            None => Self::Text(character.to_string()),
        }
    }

    fn is_modifier(&self) -> bool {
        matches!(self, Self::Modifier(_))
    }
}

// `KeyPaletteSpecialKey` key codes the built-in profiles use.
const ESCAPE: u16 = 0x35;
const TAB: u16 = 0x30;
const RETURN: u16 = 0x24;
const SPACE: u16 = 0x31;
const LEFT_ARROW: u16 = 0x7B;
const RIGHT_ARROW: u16 = 0x7C;
const DOWN_ARROW: u16 = 0x7D;
const UP_ARROW: u16 = 0x7E;
const PAGE_UP: u16 = 0x74;
const PAGE_DOWN: u16 = 0x79;

/// `ANSIKeyCharacters.unshifted`: where a character is printed on a US keyboard.
const ANSI_UNSHIFTED: &[(char, u16)] = &[
    ('a', 0x00), ('s', 0x01), ('d', 0x02), ('f', 0x03), ('h', 0x04), ('g', 0x05), ('z', 0x06), ('x', 0x07),
    ('c', 0x08), ('v', 0x09), ('b', 0x0B), ('q', 0x0C), ('w', 0x0D), ('e', 0x0E), ('r', 0x0F), ('y', 0x10),
    ('t', 0x11), ('1', 0x12), ('2', 0x13), ('3', 0x14), ('4', 0x15), ('6', 0x16), ('5', 0x17), ('=', 0x18),
    ('9', 0x19), ('7', 0x1A), ('-', 0x1B), ('8', 0x1C), ('0', 0x1D), (']', 0x1E), ('o', 0x1F), ('u', 0x20),
    ('[', 0x21), ('i', 0x22), ('p', 0x23), ('l', 0x25), ('j', 0x26), ('\'', 0x27), ('k', 0x28), (';', 0x29),
    ('\\', 0x2A), (',', 0x2B), ('/', 0x2C), ('n', 0x2D), ('m', 0x2E), ('.', 0x2F), ('`', 0x32), (' ', 0x31),
];

/// `ANSIKeyCharacters.shifted`: the characters Shift gives, with the unshifted one on the same key.
const ANSI_SHIFTED: &[(char, char)] = &[
    ('!', '1'), ('@', '2'), ('#', '3'), ('$', '4'), ('%', '5'), ('^', '6'), ('&', '7'), ('*', '8'), ('(', '9'),
    (')', '0'), ('_', '-'), ('+', '='), ('{', '['), ('}', ']'), ('|', '\\'), (':', ';'), ('"', '\''), ('<', ','),
    ('>', '.'), ('?', '/'), ('~', '`'),
];

fn unshifted_code(character: char) -> Option<u16> {
    ANSI_UNSHIFTED.iter().find(|(c, _)| *c == character).map(|(_, code)| *code)
}

/// `ANSIKeyCharacters.key(for:)`: the key of `character` and whether it needs Shift.
pub fn ansi_key(character: char) -> Option<(u16, bool)> {
    if let Some(code) = unshifted_code(character) {
        return Some((code, false));
    }
    if let Some((_, base)) = ANSI_SHIFTED.iter().find(|(c, _)| *c == character) {
        return unshifted_code(*base).map(|code| (code, true));
    }
    if character.is_uppercase() {
        let mut lower = character.to_lowercase();
        if let (Some(lower), None) = (lower.next(), lower.next())
            && lower != character
        {
            return unshifted_code(lower).map(|code| (code, true));
        }
    }
    None
}

/// Which key, modifier, text or mouse action each control stands for. A control held down holds its key, modifier or
/// mouse button down on the remote machine until it is let go; text is typed and a wheel notch turned once per press.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GamepadProfile {
    pub id: Uuid,
    /// For a built-in profile, its English name, which the app translates.
    pub name: String,
    pub bindings: HashMap<PadControl, PadBinding>,
    /// What a control's key shows instead of its generated title, by control (only bound controls; the iPad keeps it in
    /// the binding's `KeyPaletteKey`). The key palette's `PaletteKey` puts the two together.
    pub titles: HashMap<PadControl, String>,
    pub is_built_in: bool,
}

impl GamepadProfile {
    // Fixed identities (the iPad's `GamepadProfile.arrowKeysID` and the others), so that what is assigned to an app survives
    // updates of the built-in profiles.
    pub const ARROW_KEYS_ID: Uuid = Uuid::from_u128(0x6D9C8A1E_0000_4000_8000_000000000101);
    pub const WASD_ID: Uuid = Uuid::from_u128(0x6D9C8A1E_0000_4000_8000_000000000102);
    pub const NOVEL_GAME_ID: Uuid = Uuid::from_u128(0x6D9C8A1E_0000_4000_8000_000000000103);

    fn built_in(id: Uuid, name: &str, bindings: HashMap<PadControl, PadBinding>) -> Self {
        Self { id, name: name.into(), bindings, titles: HashMap::new(), is_built_in: true }
    }

    /// A profile of the user's, with an identity of its own.
    pub fn custom(name: &str, bindings: HashMap<PadControl, PadBinding>) -> Self {
        Self { id: Uuid::new_v4(), name: name.into(), bindings, titles: HashMap::new(), is_built_in: false }
    }

    /// Arrows with Z to confirm and X to cancel, as many PC games made in Japan and emulators expect.
    pub fn arrow_keys() -> Self {
        use PadControl::*;
        let arrows = [
            (DpadUp, UP_ARROW),
            (DpadDown, DOWN_ARROW),
            (DpadLeft, LEFT_ARROW),
            (DpadRight, RIGHT_ARROW),
            (LeftStickUp, UP_ARROW),
            (LeftStickDown, DOWN_ARROW),
            (LeftStickLeft, LEFT_ARROW),
            (LeftStickRight, RIGHT_ARROW),
        ];
        let mut bindings: HashMap<PadControl, PadBinding> =
            arrows.into_iter().map(|(control, code)| (control, PadBinding::key(code))).collect();
        bindings.extend([
            (A, PadBinding::character('z')),
            (B, PadBinding::character('x')),
            (X, PadBinding::character('c')),
            (Y, PadBinding::character('v')),
            (LeftShoulder, PadBinding::Modifier(PadModifier::Shift)),
            (RightShoulder, PadBinding::Modifier(PadModifier::Control)),
            (Start, PadBinding::key(ESCAPE)),
            (Back, PadBinding::key(TAB)),
            (LeftTrigger, PadBinding::key(PAGE_UP)),
            (RightTrigger, PadBinding::key(PAGE_DOWN)),
        ]);
        Self::built_in(Self::ARROW_KEYS_ID, "Arrow Keys and Z/X", bindings)
    }

    /// Moving with WASD, the mouse buttons on the triggers.
    pub fn wasd() -> Self {
        use PadControl::*;
        let bindings = HashMap::from([
            (LeftStickUp, PadBinding::character('w')),
            (LeftStickDown, PadBinding::character('s')),
            (LeftStickLeft, PadBinding::character('a')),
            (LeftStickRight, PadBinding::character('d')),
            (DpadUp, PadBinding::character('1')),
            (DpadRight, PadBinding::character('2')),
            (DpadDown, PadBinding::character('3')),
            (DpadLeft, PadBinding::character('4')),
            (A, PadBinding::key(SPACE)),
            (B, PadBinding::character('c')),
            (X, PadBinding::character('r')),
            (Y, PadBinding::character('f')),
            (LeftShoulder, PadBinding::character('q')),
            (RightShoulder, PadBinding::character('e')),
            (LeftTrigger, PadBinding::Mouse(PadMouseAction::RightClick)),
            (RightTrigger, PadBinding::Mouse(PadMouseAction::LeftClick)),
            (LeftStickButton, PadBinding::Modifier(PadModifier::Shift)),
            (Start, PadBinding::key(ESCAPE)),
            (Back, PadBinding::key(TAB)),
        ]);
        Self::built_in(Self::WASD_ID, "WASD", bindings)
    }

    /// Return to read on, the wheel for the backlog, a right click for the menu, Control held to skip.
    pub fn novel_game() -> Self {
        use PadControl::*;
        let bindings = HashMap::from([
            (A, PadBinding::key(RETURN)),
            (B, PadBinding::Mouse(PadMouseAction::RightClick)),
            (X, PadBinding::key(SPACE)),
            (Y, PadBinding::key(ESCAPE)),
            (DpadUp, PadBinding::Mouse(PadMouseAction::WheelUp)),
            (DpadDown, PadBinding::Mouse(PadMouseAction::WheelDown)),
            (DpadLeft, PadBinding::key(LEFT_ARROW)),
            (DpadRight, PadBinding::key(RIGHT_ARROW)),
            (LeftStickUp, PadBinding::key(UP_ARROW)),
            (LeftStickDown, PadBinding::key(DOWN_ARROW)),
            (LeftStickLeft, PadBinding::key(LEFT_ARROW)),
            (LeftStickRight, PadBinding::key(RIGHT_ARROW)),
            (LeftShoulder, PadBinding::Mouse(PadMouseAction::WheelUp)),
            (RightShoulder, PadBinding::Modifier(PadModifier::Control)),
            (RightTrigger, PadBinding::Modifier(PadModifier::Control)),
            (Start, PadBinding::key(ESCAPE)),
        ]);
        Self::built_in(Self::NOVEL_GAME_ID, "Novel Game", bindings)
    }

    // parity: P-built-in-presets
    pub fn built_ins() -> [Self; 3] {
        [Self::arrow_keys(), Self::wasd(), Self::novel_game()]
    }
}

/// Turns a pad's values into what to send. Only changes are sent: a control pressed sends its press, a control let go
/// its release. Two controls bound to the same key (the D-pad and the stick both on ↑) share it: the key goes down
/// with the first and up with the last. A held modifier (a shoulder bound to ⌃) is held on the remote machine with
/// `FlagsChanged` and put on every key and click sent meanwhile, which is how both servers read modifiers.
#[derive(Debug, Default)]
pub struct GamepadKeyMapper {
    /// What a pressed control was bound to when it went down, so that it is let go as it was pressed even when the
    /// profile changed meanwhile.
    held: HashMap<PadControl, PadBinding>,
    key_counts: HashMap<u16, u32>,
    modifier_counts: HashMap<PadModifier, u32>,
    button_counts: HashMap<MouseButton, u32>,
    /// Controls that are pressed but bound to nothing, so that their analog threshold keeps its memory.
    unbound: HashSet<PadControl>,
}

impl GamepadKeyMapper {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether nothing is held on the remote machine.
    pub fn is_idle(&self) -> bool {
        self.held.is_empty()
    }

    /// The flags of the modifiers the pad holds down.
    pub fn held_modifiers(&self) -> u64 {
        self.modifier_counts.iter().filter(|(_, count)| **count > 0).fold(0, |flags, (modifier, _)| flags | modifier.mask())
    }

    /// What to send for `values`. `pointer` is where clicks and wheel notches act; `base_modifiers` are modifiers held
    /// by other means, put on what is sent too.
    pub fn update(
        &mut self,
        values: &GamepadValues,
        profile: &GamepadProfile,
        pointer: NormalizedPoint,
        base_modifiers: u64,
    ) -> Vec<InputEvent> {
        let mut events = Vec::new();
        let mut pressed = Vec::new();
        for control in PadControl::ALL {
            let was_pressed = self.held.contains_key(&control) || self.unbound.contains(&control);
            let is_pressed = control.is_pressed(values, was_pressed);
            if was_pressed && !is_pressed {
                self.unbound.remove(&control);
                if let Some(binding) = self.held.remove(&control) {
                    events.extend(self.release(&binding, pointer, base_modifiers));
                }
            } else if !was_pressed && is_pressed {
                pressed.push(control);
            }
        }
        // Releases first, then modifiers before the keys they apply to.
        pressed.sort_by_key(|control| !profile.bindings.get(control).is_some_and(PadBinding::is_modifier));
        for control in pressed {
            let Some(binding) = profile.bindings.get(&control) else {
                self.unbound.insert(control);
                continue;
            };
            self.held.insert(control, binding.clone());
            events.extend(self.press(binding, pointer, base_modifiers));
        }
        events
    }

    /// Lets go of everything the pad holds on the remote machine.
    pub fn release_all(&mut self, pointer: NormalizedPoint, base_modifiers: u64) -> Vec<InputEvent> {
        let mut held: Vec<(PadControl, PadBinding)> = self.held.drain().collect();
        // Keys and buttons before the modifiers that apply to them.
        held.sort_by_key(|(_, binding)| binding.is_modifier());
        let mut events = Vec::new();
        for (_, binding) in held {
            events.extend(self.release(&binding, pointer, base_modifiers));
        }
        self.unbound.clear();
        events
    }

    fn press(&mut self, binding: &PadBinding, pointer: NormalizedPoint, base_modifiers: u64) -> Vec<InputEvent> {
        let flags = self.held_modifiers() | base_modifiers;
        match binding {
            PadBinding::Key { key_code, modifiers } => {
                let count = self.key_counts.entry(*key_code).or_insert(0);
                *count += 1;
                if *count != 1 {
                    return Vec::new();
                }
                vec![InputEvent::Key { key_code: *key_code, is_down: true, is_repeat: false, modifiers: modifiers | flags }]
            }
            PadBinding::Modifier(modifier) => {
                let count = self.modifier_counts.entry(*modifier).or_insert(0);
                *count += 1;
                if *count != 1 {
                    return Vec::new();
                }
                vec![InputEvent::FlagsChanged {
                    key_code: modifier.key_code(),
                    modifiers: self.held_modifiers() | base_modifiers,
                }]
            }
            PadBinding::Text(text) => vec![InputEvent::Text { value: text.clone() }],
            PadBinding::Mouse(action) => match action.button() {
                None => action.wheel_event(pointer, flags).into_iter().collect(),
                Some(button) => {
                    let count = self.button_counts.entry(button).or_insert(0);
                    *count += 1;
                    if *count != 1 {
                        return Vec::new();
                    }
                    vec![
                        InputEvent::MouseMove { position: pointer, modifiers: flags },
                        InputEvent::MouseDown { button, position: pointer, click_count: 1, modifiers: flags },
                    ]
                }
            },
        }
    }

    fn release(&mut self, binding: &PadBinding, pointer: NormalizedPoint, base_modifiers: u64) -> Vec<InputEvent> {
        match binding {
            PadBinding::Key { key_code, modifiers } => {
                if !Self::decrement(&mut self.key_counts, *key_code) {
                    return Vec::new();
                }
                vec![InputEvent::Key {
                    key_code: *key_code,
                    is_down: false,
                    is_repeat: false,
                    modifiers: modifiers | self.held_modifiers() | base_modifiers,
                }]
            }
            PadBinding::Modifier(modifier) => {
                if !Self::decrement(&mut self.modifier_counts, *modifier) {
                    return Vec::new();
                }
                vec![InputEvent::FlagsChanged {
                    key_code: modifier.key_code(),
                    modifiers: self.held_modifiers() | base_modifiers,
                }]
            }
            PadBinding::Text(_) => Vec::new(),
            PadBinding::Mouse(action) => {
                let Some(button) = action.button() else { return Vec::new() };
                if !Self::decrement(&mut self.button_counts, button) {
                    return Vec::new();
                }
                vec![InputEvent::MouseUp {
                    button,
                    position: pointer,
                    click_count: 1,
                    modifiers: self.held_modifiers() | base_modifiers,
                }]
            }
        }
    }

    /// Counts one holder less; true (and the entry removed) when it was the last.
    fn decrement<K: std::hash::Hash + Eq + Copy>(counts: &mut HashMap<K, u32>, key: K) -> bool {
        let count = counts.get(&key).copied().unwrap_or(1).saturating_sub(1);
        if count == 0 {
            counts.remove(&key);
            true
        } else {
            counts.insert(key, count);
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CENTER: NormalizedPoint = NormalizedPoint { x: 0.5, y: 0.5 };

    fn values(bits: u32) -> GamepadValues {
        GamepadValues { buttons: bits, ..GamepadValues::default() }
    }

    fn key_down(key_code: u16, modifiers: u64) -> InputEvent {
        InputEvent::Key { key_code, is_down: true, is_repeat: false, modifiers }
    }

    fn key_up(key_code: u16, modifiers: u64) -> InputEvent {
        InputEvent::Key { key_code, is_down: false, is_repeat: false, modifiers }
    }

    fn update(mapper: &mut GamepadKeyMapper, profile: &GamepadProfile, values: &GamepadValues) -> Vec<InputEvent> {
        mapper.update(values, profile, CENTER, 0)
    }

    #[test]
    fn a_button_presses_its_key_once_and_lets_go() {
        let profile = GamepadProfile::arrow_keys();
        let mut mapper = GamepadKeyMapper::new();
        assert_eq!(update(&mut mapper, &profile, &values(buttons::A)), vec![key_down(0x06, 0)]);
        // Held: nothing new.
        assert!(update(&mut mapper, &profile, &values(buttons::A)).is_empty());
        assert_eq!(update(&mut mapper, &profile, &values(0)), vec![key_up(0x06, 0)]);
        assert!(mapper.is_idle());
    }

    #[test]
    fn the_dpad_and_the_stick_on_the_same_arrow_share_its_key() {
        let profile = GamepadProfile::arrow_keys();
        let mut mapper = GamepadKeyMapper::new();
        let stick_up = GamepadValues { left_stick_y: 32767, ..GamepadValues::default() };
        assert_eq!(update(&mut mapper, &profile, &values(buttons::DPAD_UP)), vec![key_down(UP_ARROW, 0)]);
        let both = GamepadValues { buttons: buttons::DPAD_UP, ..stick_up };
        assert!(update(&mut mapper, &profile, &both).is_empty());
        // The D-pad lets go, the stick still holds the key.
        assert!(update(&mut mapper, &profile, &stick_up).is_empty());
        assert_eq!(update(&mut mapper, &profile, &GamepadValues::default()), vec![key_up(UP_ARROW, 0)]);
    }

    #[test]
    fn a_stick_presses_beyond_half_and_lets_go_below_a_third() {
        let profile = GamepadProfile::arrow_keys();
        let mut mapper = GamepadKeyMapper::new();
        let right = |x: i16| GamepadValues { left_stick_x: x, ..GamepadValues::default() };
        assert!(update(&mut mapper, &profile, &right(14000)).is_empty()); // 0.43
        assert_eq!(update(&mut mapper, &profile, &right(17000)), vec![key_down(RIGHT_ARROW, 0)]); // 0.52
        assert!(update(&mut mapper, &profile, &right(13000)).is_empty()); // 0.40: still held
        assert_eq!(update(&mut mapper, &profile, &right(10000)), vec![key_up(RIGHT_ARROW, 0)]); // 0.31
    }

    #[test]
    fn a_held_modifier_goes_before_the_key_and_onto_it() {
        let profile = GamepadProfile::arrow_keys();
        let mut mapper = GamepadKeyMapper::new();
        // A (z) and the left shoulder (Shift) pressed together: Shift first, then Shift+Z.
        let events = update(&mut mapper, &profile, &values(buttons::A | buttons::LEFT_SHOULDER));
        assert_eq!(
            events,
            vec![
                InputEvent::FlagsChanged { key_code: mac::SHIFT, modifiers: flags::SHIFT },
                key_down(0x06, flags::SHIFT),
            ]
        );
        assert_eq!(mapper.held_modifiers(), flags::SHIFT);
        // Both let go: the key goes up with Shift still on it, then Shift comes up.
        let events = update(&mut mapper, &profile, &values(0));
        assert_eq!(events.len(), 2);
        assert!(events.contains(&InputEvent::FlagsChanged { key_code: mac::SHIFT, modifiers: 0 }));
        assert!(mapper.is_idle());
        assert_eq!(mapper.held_modifiers(), 0);
    }

    #[test]
    fn a_control_with_no_binding_sends_nothing_and_keeps_its_memory() {
        let profile = GamepadProfile::arrow_keys();
        let mut mapper = GamepadKeyMapper::new();
        // The arrow-keys profile binds no stick press.
        assert!(update(&mut mapper, &profile, &values(buttons::LEFT_STICK)).is_empty());
        assert!(mapper.is_idle());
        assert!(update(&mut mapper, &profile, &values(0)).is_empty());
    }

    #[test]
    fn a_click_is_pressed_with_a_move_and_released_where_it_was_pressed() {
        let profile = GamepadProfile::wasd();
        let mut mapper = GamepadKeyMapper::new();
        let pulled = GamepadValues { right_trigger: 65535, ..GamepadValues::default() };
        assert_eq!(
            update(&mut mapper, &profile, &pulled),
            vec![
                InputEvent::MouseMove { position: CENTER, modifiers: 0 },
                InputEvent::MouseDown { button: MouseButton::Left, position: CENTER, click_count: 1, modifiers: 0 },
            ]
        );
        assert_eq!(
            update(&mut mapper, &profile, &GamepadValues::default()),
            vec![InputEvent::MouseUp { button: MouseButton::Left, position: CENTER, click_count: 1, modifiers: 0 }]
        );
    }

    #[test]
    fn a_wheel_binding_turns_one_notch_per_press() {
        let profile = GamepadProfile::novel_game();
        let mut mapper = GamepadKeyMapper::new();
        let events = update(&mut mapper, &profile, &values(buttons::DPAD_UP));
        assert_eq!(events.len(), 1);
        match &events[0] {
            InputEvent::Scroll { value } => {
                assert_eq!((value.delta_x, value.delta_y, value.is_continuous), (0, 1, false));
            }
            other => panic!("not a scroll: {other:?}"),
        }
        assert!(update(&mut mapper, &profile, &values(buttons::DPAD_UP)).is_empty());
        assert!(update(&mut mapper, &profile, &values(0)).is_empty());
    }

    #[test]
    fn release_all_lets_go_of_keys_before_modifiers() {
        let profile = GamepadProfile::arrow_keys();
        let mut mapper = GamepadKeyMapper::new();
        update(&mut mapper, &profile, &values(buttons::A | buttons::RIGHT_SHOULDER));
        let events = mapper.release_all(CENTER, 0);
        assert_eq!(events.len(), 2);
        assert!(matches!(events[0], InputEvent::Key { is_down: false, .. }));
        assert!(matches!(events[1], InputEvent::FlagsChanged { modifiers: 0, .. }));
        assert!(mapper.is_idle());
        assert!(mapper.release_all(CENTER, 0).is_empty());
    }

    #[test]
    fn a_control_is_let_go_as_it_was_pressed_when_the_profile_changes() {
        let mut mapper = GamepadKeyMapper::new();
        update(&mut mapper, &GamepadProfile::arrow_keys(), &values(buttons::A));
        // Another profile binds A to Space; the release is still Z's.
        assert_eq!(update(&mut mapper, &GamepadProfile::wasd(), &values(0)), vec![key_up(0x06, 0)]);
    }

    #[test]
    fn characters_map_to_their_us_keys() {
        assert_eq!(ansi_key('z'), Some((0x06, false)));
        assert_eq!(ansi_key('Z'), Some((0x06, true)));
        assert_eq!(ansi_key('!'), Some((0x12, true)));
        assert_eq!(ansi_key('あ'), None);
        assert_eq!(PadBinding::character('あ'), PadBinding::Text("あ".into()));
    }
}

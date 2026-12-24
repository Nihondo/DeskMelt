//! Mac keys from the client (`kVK_*` codes, physical positions, and `CGEventFlags` modifiers) as Windows key strokes.
//!
//! Keys are typed by scan code (Set 1) so that the Windows keyboard layout decides the characters, as the Mac server
//! lets the client's layout decide. Keypad digits and the Japanese input keys go by virtual key instead: keypad digits
//! must not turn into navigation keys when Num Lock is off, and 英数 / かな mean "input method off / on" (the JIS
//! keyboard's 半角/全角 toggles, which would get out of step). DeskMelt's own codes above the `kVK` range (protocol
//! 25: `mac::HENKAN`, `MUHENKAN`, `INPUT_METHOD_TOGGLE`, `KATAKANA_HIRAGANA`) reach the Windows input method as the keys
//! they are (変換, 無変換, 半角/全角, ひらがな), so that it does what a Japanese keyboard does: convert while composing,
//! turn on and off while idle. Measured on a Windows 11 with Microsoft IME (`docs/tests/ime-phase0-20261122`): a
//! virtual key alone is enough, and `VK_KANJI` flips the real state of the input method.
//!
//! `KeyTranslator` also keeps which keys it holds down: a `key` event whose modifiers are not held (the iPad's ⌘Z and
//! Paste send ⌘ only as a flag) gets them pressed around it, and `release_all` lets go of everything when the
//! connection, the focus or the stream goes away.

use std::collections::BTreeSet;

use crate::modifier_flags::is_down;

/// One Windows key, as `SendInput` takes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WinKey {
    /// Set 1 scan code; `extended` for keys with the E0 prefix (`KEYEVENTF_EXTENDEDKEY`).
    Scan { code: u8, extended: bool },
    /// Virtual key code (`VK_*`).
    Virtual(u16),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyStroke {
    pub key: WinKey,
    pub is_down: bool,
}

/// What ⌘ becomes on Windows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CommandKeyMapping {
    /// ⌘C copies, ⌘V pastes, ⌘Z undoes, as on the Mac.
    #[default]
    Control,
    /// ⌘ is the Windows key.
    Windows,
    /// The left ⌘ is Ctrl (⌘C copies), the right ⌘ the Windows key.
    Split,
}

/// `ModifierKey` masks of `CGEventFlags`.
pub mod flags {
    pub const CAPS_LOCK: u64 = 0x0001_0000;
    pub const SHIFT: u64 = 0x0002_0000;
    pub const CONTROL: u64 = 0x0004_0000;
    pub const OPTION: u64 = 0x0008_0000;
    pub const COMMAND: u64 = 0x0010_0000;
    pub const FUNCTION: u64 = 0x0080_0000;

    /// Device-dependent bits (`NX_DEVICE*KEYMASK`) that a Mac keyboard adds to the flags, telling the left and right
    /// modifier keys apart. The iPad's flags do not have them.
    pub const DEVICE_LEFT_CONTROL: u64 = 0x0000_0001;
    pub const DEVICE_LEFT_SHIFT: u64 = 0x0000_0002;
    pub const DEVICE_RIGHT_SHIFT: u64 = 0x0000_0004;
    pub const DEVICE_LEFT_COMMAND: u64 = 0x0000_0008;
    pub const DEVICE_RIGHT_COMMAND: u64 = 0x0000_0010;
    pub const DEVICE_LEFT_OPTION: u64 = 0x0000_0020;
    pub const DEVICE_RIGHT_OPTION: u64 = 0x0000_0040;
    pub const DEVICE_RIGHT_CONTROL: u64 = 0x0000_2000;
}

/// Mac key codes (`kVK_*`) the translator treats specially.
pub mod mac {
    pub const SHIFT: u16 = 0x38;
    pub const RIGHT_SHIFT: u16 = 0x3C;
    pub const CONTROL: u16 = 0x3B;
    pub const RIGHT_CONTROL: u16 = 0x3E;
    pub const OPTION: u16 = 0x3A;
    pub const RIGHT_OPTION: u16 = 0x3D;
    pub const COMMAND: u16 = 0x37;
    pub const RIGHT_COMMAND: u16 = 0x36;
    pub const CAPS_LOCK: u16 = 0x39;
    pub const FUNCTION: u16 = 0x3F;
    pub const JIS_EISU: u16 = 0x66;
    pub const JIS_KANA: u16 = 0x68;
    /// DeskMelt's own key codes, outside the `kVK` range (protocol 25): the JIS keys a Mac keyboard has no code for.
    /// 変換.
    pub const HENKAN: u16 = 0x100;
    /// 無変換.
    pub const MUHENKAN: u16 = 0x101;
    /// 半角/全角: a toggle of the input method, so each server switches by the real state, once per press.
    pub const INPUT_METHOD_TOGGLE: u16 = 0x102;
    /// カタカナひらがな (the ひらがな key).
    pub const KATAKANA_HIRAGANA: u16 = 0x103;
}

/// A key that means "once" and not "held": a press acts, a repeat or a release does not (`mac::INPUT_METHOD_TOGGLE`).
pub fn is_tap_key(mac_key_code: u16) -> bool {
    mac_key_code == mac::INPUT_METHOD_TOGGLE
}

const fn scan(code: u8) -> Option<WinKey> {
    Some(WinKey::Scan { code, extended: false })
}

const fn extended(code: u8) -> Option<WinKey> {
    Some(WinKey::Scan { code, extended: true })
}

const fn virtual_key(code: u16) -> Option<WinKey> {
    Some(WinKey::Virtual(code))
}

const VK_IME_ON: u16 = 0x16;
const VK_IME_OFF: u16 = 0x1A;
const VK_KANJI: u16 = 0x19;
const VK_CONVERT: u16 = 0x1C;
const VK_NONCONVERT: u16 = 0x1D;
const VK_OEM_COPY: u16 = 0xF2;
const VK_NUMPAD0: u16 = 0x60;
const VK_MULTIPLY: u16 = 0x6A;
const VK_ADD: u16 = 0x6B;
const VK_SUBTRACT: u16 = 0x6D;
const VK_DECIMAL: u16 = 0x6E;
const VK_DIVIDE: u16 = 0x6F;
const VK_VOLUME_MUTE: u16 = 0xAD;
const VK_VOLUME_DOWN: u16 = 0xAE;
const VK_VOLUME_UP: u16 = 0xAF;

const LEFT_CONTROL: WinKey = WinKey::Scan { code: 0x1D, extended: false };
const RIGHT_CONTROL: WinKey = WinKey::Scan { code: 0x1D, extended: true };
const LEFT_SHIFT: WinKey = WinKey::Scan { code: 0x2A, extended: false };
const RIGHT_SHIFT: WinKey = WinKey::Scan { code: 0x36, extended: false };
const LEFT_ALT: WinKey = WinKey::Scan { code: 0x38, extended: false };
const RIGHT_ALT: WinKey = WinKey::Scan { code: 0x38, extended: true };
// The Windows keys go by virtual key: the Start menu and Win shortcuts did not react to the scan codes alone (E0 5B /
// E0 5C) in the first test of the right ⌘ as the Windows key (W-63). They are extended keys: `win::input::key`.
pub const VK_LWIN: u16 = 0x5B;
pub const VK_RWIN: u16 = 0x5C;
const LEFT_WINDOWS: WinKey = WinKey::Virtual(VK_LWIN);
const RIGHT_WINDOWS: WinKey = WinKey::Virtual(VK_RWIN);
const CAPS_LOCK: WinKey = WinKey::Scan { code: 0x3A, extended: false };

/// The eight modifier keys with their virtual-key codes (`VK_LSHIFT` … `VK_RWIN`): what `GetAsyncKeyState` is asked about
/// to find a modifier that is down in Windows without being held by a `KeyTranslator` (`KeyTranslator::stray_releases`).
pub const MODIFIER_KEYS: [(u16, WinKey); 8] = [
    (0xA0, LEFT_SHIFT),
    (0xA1, RIGHT_SHIFT),
    (0xA2, LEFT_CONTROL),
    (0xA3, RIGHT_CONTROL),
    (0xA4, LEFT_ALT),
    (0xA5, RIGHT_ALT),
    (VK_LWIN, LEFT_WINDOWS),
    (VK_RWIN, RIGHT_WINDOWS),
];

/// The Windows key at the position of a Mac key, or None for keys without one (fn, keypad Clear, …).
/// Modifier keys follow `command`.
pub fn win_key(mac_key_code: u16, command: CommandKeyMapping) -> Option<WinKey> {
    match mac_key_code {
        0x00 => scan(0x1E), // A
        0x01 => scan(0x1F), // S
        0x02 => scan(0x20), // D
        0x03 => scan(0x21), // F
        0x04 => scan(0x23), // H
        0x05 => scan(0x22), // G
        0x06 => scan(0x2C), // Z
        0x07 => scan(0x2D), // X
        0x08 => scan(0x2E), // C
        0x09 => scan(0x2F), // V
        0x0A => scan(0x56), // ISO § (the 102nd key, next to left shift on Apple ISO keyboards)
        0x0B => scan(0x30), // B
        0x0C => scan(0x10), // Q
        0x0D => scan(0x11), // W
        0x0E => scan(0x12), // E
        0x0F => scan(0x13), // R
        0x10 => scan(0x15), // Y
        0x11 => scan(0x14), // T
        0x12 => scan(0x02), // 1
        0x13 => scan(0x03), // 2
        0x14 => scan(0x04), // 3
        0x15 => scan(0x05), // 4
        0x16 => scan(0x07), // 6
        0x17 => scan(0x06), // 5
        0x18 => scan(0x0D), // = (JIS ^)
        0x19 => scan(0x0A), // 9
        0x1A => scan(0x08), // 7
        0x1B => scan(0x0C), // -
        0x1C => scan(0x09), // 8
        0x1D => scan(0x0B), // 0
        0x1E => scan(0x1B), // ] (JIS [)
        0x1F => scan(0x18), // O
        0x20 => scan(0x16), // U
        0x21 => scan(0x1A), // [ (JIS @)
        0x22 => scan(0x17), // I
        0x23 => scan(0x19), // P
        0x24 => scan(0x1C), // Return
        0x25 => scan(0x26), // L
        0x26 => scan(0x24), // J
        0x27 => scan(0x28), // ' (JIS :)
        0x28 => scan(0x25), // K
        0x29 => scan(0x27), // ;
        0x2A => scan(0x2B), // \ (JIS ])
        0x2B => scan(0x33), // ,
        0x2C => scan(0x35), // /
        0x2D => scan(0x31), // N
        0x2E => scan(0x32), // M
        0x2F => scan(0x34), // .
        0x30 => scan(0x0F), // Tab
        0x31 => scan(0x39), // Space
        0x32 => scan(0x29), // `
        0x33 => scan(0x0E), // Delete (Backspace)
        0x35 => scan(0x01), // Escape
        mac::RIGHT_COMMAND => Some(match command {
            CommandKeyMapping::Control => RIGHT_CONTROL,
            CommandKeyMapping::Windows | CommandKeyMapping::Split => RIGHT_WINDOWS,
        }),
        mac::COMMAND => Some(match command {
            CommandKeyMapping::Control | CommandKeyMapping::Split => LEFT_CONTROL,
            CommandKeyMapping::Windows => LEFT_WINDOWS,
        }),
        mac::SHIFT => Some(LEFT_SHIFT),
        mac::CAPS_LOCK => Some(CAPS_LOCK),
        mac::OPTION => Some(LEFT_ALT),
        mac::CONTROL => Some(LEFT_CONTROL),
        mac::RIGHT_SHIFT => Some(RIGHT_SHIFT),
        mac::RIGHT_OPTION => Some(RIGHT_ALT),
        mac::RIGHT_CONTROL => Some(RIGHT_CONTROL),
        0x40 => scan(0x68),                                             // F17
        0x41 => virtual_key(VK_DECIMAL),                                // keypad .
        0x43 => virtual_key(VK_MULTIPLY),                               // keypad *
        0x45 => virtual_key(VK_ADD),                                    // keypad +
        0x48 => virtual_key(VK_VOLUME_UP),                              // volume up
        0x49 => virtual_key(VK_VOLUME_DOWN),                            // volume down
        0x4A => virtual_key(VK_VOLUME_MUTE),                            // mute
        0x4B => virtual_key(VK_DIVIDE),                                 // keypad /
        0x4C => extended(0x1C),                                         // keypad Enter
        0x4E => virtual_key(VK_SUBTRACT),                               // keypad -
        0x4F => scan(0x69),                                             // F18
        0x50 => scan(0x6A),                                             // F19
        0x51 => scan(0x59),                                             // keypad =
        0x52..=0x59 => virtual_key(VK_NUMPAD0 + (mac_key_code - 0x52)), // keypad 0 … 7
        0x5A => scan(0x6B),                                             // F20
        0x5B => virtual_key(VK_NUMPAD0 + 8),                            // keypad 8
        0x5C => virtual_key(VK_NUMPAD0 + 9),                            // keypad 9
        0x5D => scan(0x7D),                                             // JIS ¥
        0x5E => scan(0x73),                                             // JIS _ (ろ)
        0x5F => scan(0x7E),                                             // JIS keypad ,
        0x60 => scan(0x3F),                                             // F5
        0x61 => scan(0x40),                                             // F6
        0x62 => scan(0x41),                                             // F7
        0x63 => scan(0x3D),                                             // F3
        0x64 => scan(0x42),                                             // F8
        0x65 => scan(0x43),                                             // F9
        mac::JIS_EISU => virtual_key(VK_IME_OFF),
        0x67 => scan(0x57), // F11
        mac::JIS_KANA => virtual_key(VK_IME_ON),
        mac::HENKAN => virtual_key(VK_CONVERT),
        mac::MUHENKAN => virtual_key(VK_NONCONVERT),
        mac::INPUT_METHOD_TOGGLE => virtual_key(VK_KANJI),
        mac::KATAKANA_HIRAGANA => virtual_key(VK_OEM_COPY),
        0x69 => scan(0x64),     // F13
        0x6A => scan(0x67),     // F16
        0x6B => scan(0x65),     // F14
        0x6D => scan(0x44),     // F10
        0x6E => extended(0x5D), // contextual menu (Applications key)
        0x6F => scan(0x58),     // F12
        0x71 => scan(0x66),     // F15
        0x72 => extended(0x52), // Help (Insert)
        0x73 => extended(0x47), // Home
        0x74 => extended(0x49), // Page Up
        0x75 => extended(0x53), // Forward Delete
        0x76 => scan(0x3E),     // F4
        0x77 => extended(0x4F), // End
        0x78 => scan(0x3C),     // F2
        0x79 => extended(0x51), // Page Down
        0x7A => scan(0x3B),     // F1
        0x7B => extended(0x4B), // Left
        0x7C => extended(0x4D), // Right
        0x7D => extended(0x50), // Down
        0x7E => extended(0x48), // Up
        _ => None,
    }
}

/// The modifiers Windows sees, whichever Mac key produced them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Modifier {
    Shift,
    Control,
    Alt,
    Windows,
}

impl Modifier {
    const ALL: [Self; 4] = [Self::Shift, Self::Control, Self::Alt, Self::Windows];

    fn of(key: WinKey) -> Option<Self> {
        match key {
            LEFT_SHIFT | RIGHT_SHIFT => Some(Self::Shift),
            LEFT_CONTROL | RIGHT_CONTROL => Some(Self::Control),
            LEFT_ALT | RIGHT_ALT => Some(Self::Alt),
            LEFT_WINDOWS | RIGHT_WINDOWS => Some(Self::Windows),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Shift => "shift",
            Self::Control => "ctrl",
            Self::Alt => "alt",
            Self::Windows => "win",
        }
    }

    /// The key pressed for a modifier that is only in the flags.
    fn left_key(self) -> WinKey {
        match self {
            Self::Shift => LEFT_SHIFT,
            Self::Control => LEFT_CONTROL,
            Self::Alt => LEFT_ALT,
            Self::Windows => LEFT_WINDOWS,
        }
    }

    /// The modifiers a key needs: those in the flags, with ⌘ as `command` (see `KeyTranslator::command_modifiers`).
    fn required(flags: u64, command: &[Self]) -> BTreeSet<Self> {
        let has = |mask: u64| flags & mask != 0;
        let mut required = BTreeSet::new();
        if has(flags::SHIFT) {
            required.insert(Self::Shift);
        }
        if has(flags::CONTROL) {
            required.insert(Self::Control);
        }
        if has(flags::OPTION) {
            required.insert(Self::Alt);
        }
        if has(flags::COMMAND) {
            required.extend(command.iter().copied());
        }
        required
    }
}

/// The modifiers among `keys` by name (`ctrl`, `shift+alt`), or `none`; a left and a right key of one modifier count once.
pub fn modifier_names(keys: impl IntoIterator<Item = WinKey>) -> String {
    let modifiers: BTreeSet<Modifier> = keys.into_iter().filter_map(Modifier::of).collect();
    if modifiers.is_empty() {
        return "none".into();
    }
    modifiers.iter().map(|modifier| modifier.name()).collect::<Vec<_>>().join("+")
}

/// Turns the client's key events into Windows key strokes and remembers what is held down.
#[derive(Clone, Debug, Default)]
pub struct KeyTranslator {
    command: CommandKeyMapping,
    held: BTreeSet<WinKey>,
    /// Modifier keys pressed only for mouse buttons (`pointer_modifiers`), let go when the buttons are up
    /// (`pointer_released`) unless the client pressed the modifier itself meanwhile.
    pointer_held: BTreeSet<WinKey>,
}

impl KeyTranslator {
    pub fn new(command: CommandKeyMapping) -> Self {
        Self { command, held: BTreeSet::new(), pointer_held: BTreeSet::new() }
    }

    pub fn is_holding_keys(&self) -> bool {
        !self.held.is_empty()
    }

    /// A modifier key went down or up (`flagsChanged`).
    pub fn flags_changed(&mut self, mac_key_code: u16, modifiers: u64) -> Vec<KeyStroke> {
        let Some(key) = win_key(mac_key_code, self.command) else { return Vec::new() };
        if key == CAPS_LOCK {
            // The Mac reports caps lock as a state that changes with each press, so each event is one press.
            return vec![KeyStroke { key, is_down: true }, KeyStroke { key, is_down: false }];
        }
        let Some(is_down) = is_down(mac_key_code, modifiers) else { return Vec::new() };
        if is_down && let Some(modifier) = Modifier::of(key) {
            // The client holds this modifier now: a mouse button's release must not let it go.
            self.pointer_held.retain(|&held| Modifier::of(held) != Some(modifier));
        }
        let mut strokes: Vec<KeyStroke> = self.stroke(key, is_down).into_iter().collect();
        if !is_down {
            // A modifier pressed for a mouse press (`pointer_modifiers`) is the left key, whichever key the user holds:
            // the release of a right key would miss it. Whatever the flags no longer have is let go.
            strokes.extend(self.release_modifiers_not_in(modifiers));
        }
        strokes
    }

    /// A mouse button goes down with these modifiers (W-99): the click must carry them as a key would. Modifiers in the
    /// flags but not held are pressed and held **until the buttons are up** (`pointer_released`), unlike a key's (`key`),
    /// because a drag and an app reading them at the button's release (Explorer's Ctrl+click) need them while the button
    /// is down. A new target lets go of everything (`switch_to`), and the modifier keys the client still holds are not
    /// sent again until they change, so without this a Ctrl+click or Shift+click on another window was a plain click.
    /// They are let go with the buttons because a client may never send their release: the MCP helper puts modifiers
    /// only in the mouse events' flags, so a modifier kept longer would turn its next plain click into a Ctrl+click.
    ///
    /// Held modifiers missing from the flags are **not** let go here (a key does that): a finger's tap on the iPad or
    /// Android may come without the flags of the hardware keyboard's Shift the user holds.
    pub fn pointer_modifiers(&mut self, modifiers: u64) -> Vec<KeyStroke> {
        let required = Modifier::required(modifiers, &self.command_modifiers(modifiers));
        let mut strokes = Vec::new();
        for modifier in Modifier::ALL {
            if required.contains(&modifier) && !self.holds(modifier) {
                let key = modifier.left_key();
                strokes.extend(self.stroke(key, true));
                self.pointer_held.insert(key);
            }
        }
        strokes
    }

    /// All mouse buttons are up: lets go of the modifiers `pointer_modifiers` pressed for them (sent after the button's
    /// release, so the app sees the modifier at the release too).
    pub fn pointer_released(&mut self) -> Vec<KeyStroke> {
        let keys = std::mem::take(&mut self.pointer_held);
        keys.into_iter().filter_map(|key| self.stroke(key, false)).collect()
    }

    /// Releases the held modifier keys whose modifier these flags do not have.
    fn release_modifiers_not_in(&mut self, modifiers: u64) -> Vec<KeyStroke> {
        let required = Modifier::required(modifiers, &self.command_modifiers(modifiers));
        let stale: Vec<WinKey> = self
            .held
            .iter()
            .copied()
            .filter(|&held| Modifier::of(held).is_some_and(|modifier| !required.contains(&modifier)))
            .collect();
        stale.into_iter().filter_map(|key| self.stroke(key, false)).collect()
    }

    /// A key went down (possibly repeating) or up with these modifiers.
    pub fn key(&mut self, mac_key_code: u16, is_down: bool, modifiers: u64) -> Vec<KeyStroke> {
        let Some(key) = win_key(mac_key_code, self.command) else { return Vec::new() };
        if Modifier::of(key).is_some() || key == CAPS_LOCK {
            return self.flags_changed(mac_key_code, modifiers);
        }
        if !is_down {
            return self.stroke(key, false).into_iter().collect();
        }

        // Modifiers in the flags but not held are pressed for this key only; held ones missing from the flags are
        // left over from a lost release and let go.
        let required = Modifier::required(modifiers, &self.command_modifiers(modifiers));
        let mut strokes = Vec::new();
        let held_modifiers: Vec<WinKey> =
            self.held.iter().copied().filter(|&held| Modifier::of(held).is_some()).collect();
        for held in held_modifiers {
            if !required.contains(&Modifier::of(held).expect("filtered")) {
                strokes.extend(self.stroke(held, false));
            }
        }
        let missing: Vec<WinKey> = Modifier::ALL
            .into_iter()
            .filter(|modifier| required.contains(modifier) && !self.holds(*modifier))
            .map(Modifier::left_key)
            .collect();
        strokes.extend(missing.iter().map(|&key| KeyStroke { key, is_down: true }));
        self.held.insert(key);
        strokes.push(KeyStroke { key, is_down: true });
        strokes.extend(missing.iter().rev().map(|&key| KeyStroke { key, is_down: false }));
        strokes
    }

    /// A key pressed and released at once (`is_tap_key`), with these modifiers around it. Nothing stays held.
    pub fn tap(&mut self, mac_key_code: u16, modifiers: u64) -> Vec<KeyStroke> {
        let mut strokes = self.key(mac_key_code, true, modifiers);
        strokes.extend(self.key(mac_key_code, false, modifiers));
        strokes
    }

    /// The modifiers this translator holds down, for the log: `ctrl`, `shift+alt`, or `none`.
    pub fn held_modifier_names(&self) -> String {
        modifier_names(self.held.iter().copied())
    }

    /// The releases for modifier keys that are down in Windows (`os_down`, from `MODIFIER_KEYS`) but that this translator
    /// does not hold, apart from those `planned` releases anyway. Sent before a key goes down, they keep that key from
    /// getting a Ctrl, Shift, Alt or Windows key nobody here pressed: another connection's press that was never
    /// released (each connection has its own translator, and the clean-up of `key` only reaches the one it runs in), a
    /// release Windows did not take, or a physical keyboard.
    ///
    /// AltGr (the right Alt of many layouts) makes Windows report the left Ctrl as down too: that Ctrl is left alone
    /// while the right Alt is down.
    pub fn stray_releases(&self, os_down: &[WinKey], planned: &[KeyStroke]) -> Vec<KeyStroke> {
        let is_alt_gr = os_down.contains(&RIGHT_ALT) || self.held.contains(&RIGHT_ALT);
        os_down
            .iter()
            .copied()
            .filter(|&key| Modifier::of(key).is_some() && !self.held.contains(&key))
            .filter(|&key| !(key == LEFT_CONTROL && is_alt_gr))
            .filter(|&key| !planned.iter().any(|stroke| stroke.key == key && !stroke.is_down))
            .map(|key| KeyStroke { key, is_down: false })
            .collect()
    }

    /// Releases every held key: the connection, the stream or the focus went away, or the screen locked.
    pub fn release_all(&mut self) -> Vec<KeyStroke> {
        self.pointer_held.clear();
        let held = std::mem::take(&mut self.held);
        // Other keys first, then modifiers, so that nothing is typed as a shortcut on the way.
        let (modifiers, keys): (Vec<_>, Vec<_>) = held.into_iter().partition(|&key| Modifier::of(key).is_some());
        keys.into_iter().chain(modifiers).map(|key| KeyStroke { key, is_down: false }).collect()
    }

    /// What ⌘ in these flags is on Windows. With `Split` the device-dependent bits tell which ⌘ keys are down; flags
    /// without them (the iPad's) follow the Windows key if it is held, otherwise ⌘ is Ctrl.
    fn command_modifiers(&self, modifiers: u64) -> Vec<Modifier> {
        match self.command {
            CommandKeyMapping::Control => vec![Modifier::Control],
            CommandKeyMapping::Windows => vec![Modifier::Windows],
            CommandKeyMapping::Split => {
                let left = modifiers & flags::DEVICE_LEFT_COMMAND != 0;
                let right = modifiers & flags::DEVICE_RIGHT_COMMAND != 0;
                match (left, right) {
                    (true, true) => vec![Modifier::Control, Modifier::Windows],
                    (false, true) => vec![Modifier::Windows],
                    (true, false) => vec![Modifier::Control],
                    (false, false) if self.holds(Modifier::Windows) => vec![Modifier::Windows],
                    (false, false) => vec![Modifier::Control],
                }
            }
        }
    }

    fn holds(&self, modifier: Modifier) -> bool {
        self.held.iter().any(|&key| Modifier::of(key) == Some(modifier))
    }

    /// A press is always sent (a repeat is another press); a release only for a held key.
    fn stroke(&mut self, key: WinKey, is_down: bool) -> Option<KeyStroke> {
        if is_down {
            self.held.insert(key);
        } else if !self.held.remove(&key) {
            return None;
        } else {
            self.pointer_held.remove(&key);
        }
        Some(KeyStroke { key, is_down })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const V: u16 = 0x09;
    const Z: u16 = 0x06;
    const E: u16 = 0x0E;
    const LEFT_ARROW: u16 = 0x7B;
    const V_KEY: WinKey = WinKey::Scan { code: 0x2F, extended: false };
    const Z_KEY: WinKey = WinKey::Scan { code: 0x2C, extended: false };
    const E_KEY: WinKey = WinKey::Scan { code: 0x12, extended: false };

    fn down(key: WinKey) -> KeyStroke {
        KeyStroke { key, is_down: true }
    }

    fn up(key: WinKey) -> KeyStroke {
        KeyStroke { key, is_down: false }
    }

    /// Every Mac key code `HIDKeyMap` produces for an iPad's hardware keyboard, except keypad Clear.
    const HID_TABLE_CODES: &[u16] = &[
        // letters
        0x00, 0x0B, 0x08, 0x02, 0x0E, 0x03, 0x05, 0x04, 0x22, 0x26, 0x28, 0x25, 0x2E, 0x2D, 0x1F, 0x23, 0x0C, 0x0F,
        0x01, 0x11, 0x20, 0x09, 0x0D, 0x07, 0x10, 0x06, // digits
        0x12, 0x13, 0x14, 0x15, 0x17, 0x16, 0x1A, 0x1C, 0x19, 0x1D, // punctuation
        0x24, 0x35, 0x33, 0x30, 0x31, 0x1B, 0x18, 0x21, 0x1E, 0x2A, 0x29, 0x27, 0x32, 0x2B, 0x2F, 0x2C, 0x39,
        // F1 … F20
        0x7A, 0x78, 0x63, 0x76, 0x60, 0x61, 0x62, 0x64, 0x65, 0x6D, 0x67, 0x6F, 0x69, 0x6B, 0x71, 0x6A, 0x40, 0x4F,
        0x50, 0x5A, // navigation
        0x72, 0x73, 0x74, 0x75, 0x77, 0x79, 0x7C, 0x7B, 0x7D, 0x7E, // keypad
        0x4B, 0x43, 0x4E, 0x45, 0x4C, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5B, 0x5C, 0x52, 0x41, 0x51,
        // international and volume
        0x0A, 0x5E, 0x68, 0x5D, 0x5F, 0x66, 0x4A, 0x48, 0x49, // modifiers
        0x3B, 0x38, 0x3A, 0x37, 0x3E, 0x3C, 0x3D, 0x36,
    ];

    #[test]
    fn maps_every_key_of_the_hid_table() {
        for &code in HID_TABLE_CODES {
            assert!(win_key(code, CommandKeyMapping::Control).is_some(), "kVK 0x{code:02X}");
        }
        assert_eq!(win_key(mac::FUNCTION, CommandKeyMapping::Control), None);
        assert_eq!(win_key(0x47, CommandKeyMapping::Control), None); // keypad Clear
    }

    #[test]
    fn distinct_keys_get_distinct_strokes() {
        let mut seen = std::collections::HashMap::new();
        for code in 0..=0x7Eu16 {
            if let Some(key) = win_key(code, CommandKeyMapping::Windows)
                && let Some(previous) = seen.insert(key, code)
            {
                panic!("kVK 0x{previous:02X} and 0x{code:02X} both give {key:?}");
            }
        }
    }

    #[test]
    fn japanese_input_keys_switch_the_input_method() {
        assert_eq!(win_key(mac::JIS_KANA, CommandKeyMapping::Control), Some(WinKey::Virtual(VK_IME_ON)));
        assert_eq!(win_key(mac::JIS_EISU, CommandKeyMapping::Control), Some(WinKey::Virtual(VK_IME_OFF)));
        assert_eq!(win_key(0x5D, CommandKeyMapping::Control), Some(WinKey::Scan { code: 0x7D, extended: false }));
    }

    #[test]
    fn the_keys_a_japanese_keyboard_has_reach_the_input_method_as_themselves() {
        let control = CommandKeyMapping::Control;
        assert_eq!(win_key(mac::HENKAN, control), Some(WinKey::Virtual(VK_CONVERT)));
        assert_eq!(win_key(mac::MUHENKAN, control), Some(WinKey::Virtual(VK_NONCONVERT)));
        assert_eq!(win_key(mac::INPUT_METHOD_TOGGLE, control), Some(WinKey::Virtual(VK_KANJI)));
        assert_eq!(win_key(mac::KATAKANA_HIRAGANA, control), Some(WinKey::Virtual(VK_OEM_COPY)));
        // The codes are DeskMelt's own and do not collide with a kVK code or each other.
        let mut keys = std::collections::HashSet::new();
        for code in (0..=0x7Eu16).chain(mac::HENKAN..=mac::KATAKANA_HIRAGANA) {
            if let Some(key) = win_key(code, CommandKeyMapping::Windows) {
                assert!(keys.insert(key), "0x{code:03X} repeats {key:?}");
            }
        }
        assert_eq!(win_key(mac::KATAKANA_HIRAGANA + 1, control), None);
    }

    #[test]
    fn only_the_input_method_toggle_is_a_tap() {
        assert!(is_tap_key(mac::INPUT_METHOD_TOGGLE));
        for code in [mac::HENKAN, mac::MUHENKAN, mac::KATAKANA_HIRAGANA, mac::JIS_KANA, mac::JIS_EISU] {
            assert!(!is_tap_key(code), "0x{code:03X}");
        }
    }

    #[test]
    fn a_tap_presses_and_releases_at_once_and_holds_nothing() {
        let mut translator = KeyTranslator::new(CommandKeyMapping::Control);
        let kanji = WinKey::Virtual(VK_KANJI);
        assert_eq!(translator.tap(mac::INPUT_METHOD_TOGGLE, 0), vec![down(kanji), up(kanji)]);
        assert!(!translator.is_holding_keys());
        // With Shift in the flags the modifier is pressed around the key's press and the key is released afterwards.
        let strokes = translator.tap(mac::INPUT_METHOD_TOGGLE, flags::SHIFT);
        assert_eq!(strokes, vec![down(LEFT_SHIFT), down(kanji), up(LEFT_SHIFT), up(kanji)]);
        assert!(!translator.is_holding_keys());
    }

    #[test]
    fn command_follows_the_mapping() {
        assert_eq!(win_key(mac::COMMAND, CommandKeyMapping::Control), Some(LEFT_CONTROL));
        assert_eq!(win_key(mac::COMMAND, CommandKeyMapping::Windows), Some(LEFT_WINDOWS));
        assert_eq!(win_key(mac::RIGHT_COMMAND, CommandKeyMapping::Windows), Some(RIGHT_WINDOWS));
    }

    #[test]
    fn modifiers_from_flags_changed_wrap_keys() {
        // ⌘V from the Mac: flagsChanged ⌘ down, V down/up, ⌘ up.
        let mut translator = KeyTranslator::new(CommandKeyMapping::Control);
        assert_eq!(translator.flags_changed(mac::COMMAND, flags::COMMAND), [down(LEFT_CONTROL)]);
        assert_eq!(translator.key(V, true, flags::COMMAND), [down(V_KEY)]);
        assert_eq!(translator.key(V, false, flags::COMMAND), [up(V_KEY)]);
        assert_eq!(translator.flags_changed(mac::COMMAND, 0), [up(LEFT_CONTROL)]);
        assert!(!translator.is_holding_keys());
    }

    #[test]
    fn split_maps_the_left_command_to_ctrl_and_the_right_to_windows() {
        assert_eq!(win_key(mac::COMMAND, CommandKeyMapping::Split), Some(LEFT_CONTROL));
        assert_eq!(win_key(mac::RIGHT_COMMAND, CommandKeyMapping::Split), Some(RIGHT_WINDOWS));
        let mut translator = KeyTranslator::new(CommandKeyMapping::Split);
        let left = flags::COMMAND | flags::DEVICE_LEFT_COMMAND;
        let right = flags::COMMAND | flags::DEVICE_RIGHT_COMMAND;
        assert_eq!(translator.flags_changed(mac::COMMAND, left), [down(LEFT_CONTROL)]);
        assert_eq!(translator.key(V, true, left), [down(V_KEY)]);
        assert_eq!(translator.key(V, false, left), [up(V_KEY)]);
        assert_eq!(translator.flags_changed(mac::COMMAND, 0), [up(LEFT_CONTROL)]);
        assert_eq!(translator.flags_changed(mac::RIGHT_COMMAND, right), [down(RIGHT_WINDOWS)]);
        assert_eq!(translator.key(E, true, right), [down(E_KEY)]);
        assert_eq!(translator.key(E, false, right), [up(E_KEY)]);
        assert_eq!(translator.flags_changed(mac::RIGHT_COMMAND, 0), [up(RIGHT_WINDOWS)]);
        assert!(!translator.is_holding_keys());
    }

    #[test]
    fn split_follows_the_flags_without_device_bits() {
        // The iPad: ⌘ only as a flag is Ctrl, and Windows when the right ⌘ key was pressed.
        let mut translator = KeyTranslator::new(CommandKeyMapping::Split);
        assert_eq!(translator.key(V, true, flags::COMMAND), [down(LEFT_CONTROL), down(V_KEY), up(LEFT_CONTROL)]);
        assert_eq!(translator.key(V, false, flags::COMMAND), [up(V_KEY)]);
        assert_eq!(translator.flags_changed(mac::RIGHT_COMMAND, flags::COMMAND), [down(RIGHT_WINDOWS)]);
        assert_eq!(translator.key(E, true, flags::COMMAND), [down(E_KEY)]);
        assert_eq!(translator.key(E, false, flags::COMMAND), [up(E_KEY)]);
        assert_eq!(translator.flags_changed(mac::RIGHT_COMMAND, 0), [up(RIGHT_WINDOWS)]);
        assert!(!translator.is_holding_keys());
    }

    #[test]
    fn split_presses_the_windows_key_for_a_right_command_only_in_the_flags() {
        let mut translator = KeyTranslator::new(CommandKeyMapping::Split);
        let right = flags::COMMAND | flags::DEVICE_RIGHT_COMMAND;
        assert_eq!(translator.key(E, true, right), [down(LEFT_WINDOWS), down(E_KEY), up(LEFT_WINDOWS)]);
    }

    #[test]
    fn releasing_one_of_both_command_keys_lets_go_of_that_one() {
        let both = flags::COMMAND | flags::DEVICE_LEFT_COMMAND | flags::DEVICE_RIGHT_COMMAND;
        let only_left = flags::COMMAND | flags::DEVICE_LEFT_COMMAND;
        let only_right = flags::COMMAND | flags::DEVICE_RIGHT_COMMAND;
        let mut translator = KeyTranslator::new(CommandKeyMapping::Split);
        translator.flags_changed(mac::COMMAND, flags::COMMAND | flags::DEVICE_LEFT_COMMAND);
        translator.flags_changed(mac::RIGHT_COMMAND, both);
        assert_eq!(translator.key(V, true, both), [down(V_KEY)]);
        assert_eq!(translator.flags_changed(mac::RIGHT_COMMAND, only_left), [up(RIGHT_WINDOWS)]);
        assert_eq!(translator.flags_changed(mac::COMMAND, only_left), [down(LEFT_CONTROL)]);
        assert_eq!(translator.flags_changed(mac::COMMAND, only_right), [up(LEFT_CONTROL)]);
        // The same with the other mappings: the device bits only decide which key is let go.
        let mut translator = KeyTranslator::new(CommandKeyMapping::Control);
        translator.flags_changed(mac::COMMAND, flags::COMMAND | flags::DEVICE_LEFT_COMMAND);
        translator.flags_changed(mac::RIGHT_COMMAND, both);
        assert_eq!(translator.flags_changed(mac::RIGHT_COMMAND, only_left), [up(RIGHT_CONTROL)]);
        assert!(translator.is_holding_keys());
    }

    #[test]
    fn a_mouse_press_holds_the_modifiers_of_its_flags_until_they_are_released() {
        // W-99: ⌘ (Ctrl) held on the client while clicking another window: the new target let go of everything, and the
        // client does not send ⌘ again. The press brings Ctrl back and keeps it for the release (Explorer's Ctrl+click).
        let mut translator = KeyTranslator::new(CommandKeyMapping::Control);
        let command = flags::COMMAND | flags::DEVICE_LEFT_COMMAND;
        assert_eq!(translator.pointer_modifiers(command), [down(LEFT_CONTROL)]);
        assert_eq!(translator.pointer_modifiers(command), [], "a second button holds it already");
        assert_eq!(translator.pointer_released(), [up(LEFT_CONTROL)], "let go with the buttons");
        assert_eq!(translator.pointer_released(), []);
        assert!(!translator.is_holding_keys());
        // The client's release of ⌘ while the button is down lets it go at once, and nothing is left for the button.
        translator.pointer_modifiers(command);
        assert_eq!(translator.flags_changed(mac::COMMAND, 0), [up(LEFT_CONTROL)]);
        assert_eq!(translator.pointer_released(), []);
        // Shift and ⌘ only as flags (the iPad, the MCP helper): pressed for the button, let go after it.
        assert_eq!(translator.pointer_modifiers(flags::SHIFT | flags::COMMAND), [down(LEFT_SHIFT), down(LEFT_CONTROL)]);
        assert_eq!(translator.pointer_released().len(), 2);
        assert!(!translator.is_holding_keys());
    }

    #[test]
    fn a_mouse_press_leaves_the_clients_own_modifiers_alone() {
        let mut translator = KeyTranslator::new(CommandKeyMapping::Control);
        let shift = flags::SHIFT | flags::DEVICE_LEFT_SHIFT;
        // The client holds Shift (flagsChanged); a finger's tap without the keyboard's flags keeps it, and so does the
        // button's release: only what the button pressed is let go.
        assert_eq!(translator.flags_changed(mac::SHIFT, shift), [down(LEFT_SHIFT)]);
        assert_eq!(translator.pointer_modifiers(0), []);
        assert_eq!(translator.pointer_released(), []);
        assert_eq!(translator.held_modifier_names(), "shift");
        // ⌘ pressed for a button, then pressed by the client before the button is up: the client owns it now.
        let both = shift | flags::COMMAND | flags::DEVICE_LEFT_COMMAND;
        assert_eq!(translator.pointer_modifiers(both), [down(LEFT_CONTROL)]);
        assert_eq!(translator.flags_changed(mac::COMMAND, both), [down(LEFT_CONTROL)]);
        assert_eq!(translator.pointer_released(), []);
        assert_eq!(translator.held_modifier_names(), "shift+ctrl");
    }

    #[test]
    fn releasing_the_right_key_lets_go_of_a_modifier_a_mouse_press_held() {
        // The press holds the left key; the user holds the right one. Its release, with no ⌘ left in the flags, must not
        // leave the left Ctrl down (W-98).
        let mut translator = KeyTranslator::new(CommandKeyMapping::Control);
        let right = flags::COMMAND | flags::DEVICE_RIGHT_COMMAND;
        assert_eq!(translator.pointer_modifiers(right), [down(LEFT_CONTROL)]);
        assert_eq!(translator.flags_changed(mac::RIGHT_COMMAND, 0), [up(LEFT_CONTROL)]);
        assert!(!translator.is_holding_keys());
        // Split: the right ⌘ is the Windows key, pressed as the left one for the click and let go with the right ⌘.
        let mut translator = KeyTranslator::new(CommandKeyMapping::Split);
        assert_eq!(translator.pointer_modifiers(right), [down(LEFT_WINDOWS)]);
        assert_eq!(translator.flags_changed(mac::RIGHT_COMMAND, 0), [up(LEFT_WINDOWS)]);
        assert!(!translator.is_holding_keys());
        // Letting go of Shift while ⌘ stays keeps Ctrl (until the button is up).
        let mut translator = KeyTranslator::new(CommandKeyMapping::Control);
        translator.pointer_modifiers(flags::SHIFT | flags::DEVICE_LEFT_SHIFT | flags::COMMAND | flags::DEVICE_LEFT_COMMAND);
        assert_eq!(translator.flags_changed(mac::SHIFT, flags::COMMAND | flags::DEVICE_LEFT_COMMAND), [up(LEFT_SHIFT)]);
        assert_eq!(translator.held_modifier_names(), "ctrl");
        assert_eq!(translator.pointer_released(), [up(LEFT_CONTROL)]);
    }

    #[test]
    fn a_right_modifier_pressed_while_the_button_is_down_leaves_nothing_held() {
        // Review R11 (2026-11-30): the press holds the left Shift; the user then presses the right Shift and the button goes
        // up while it is still held. The left Shift stays down with the user's Shift, and goes when the right one does: the
        // flags have no Shift left, so `release_modifiers_not_in` lets go of every Shift key.
        let mut translator = KeyTranslator::new(CommandKeyMapping::Control);
        let left = flags::SHIFT | flags::DEVICE_LEFT_SHIFT;
        assert_eq!(translator.pointer_modifiers(left), [down(LEFT_SHIFT)]);
        let both = flags::SHIFT | flags::DEVICE_LEFT_SHIFT | flags::DEVICE_RIGHT_SHIFT;
        assert_eq!(translator.flags_changed(mac::RIGHT_SHIFT, both), [down(RIGHT_SHIFT)]);
        assert_eq!(translator.pointer_released(), [], "the user still holds Shift");
        let released = translator.flags_changed(mac::RIGHT_SHIFT, 0);
        assert!(released.contains(&up(RIGHT_SHIFT)) && released.contains(&up(LEFT_SHIFT)), "{released:?}");
        assert!(!translator.is_holding_keys());
    }


    #[test]
    fn modifiers_only_in_the_flags_are_pressed_around_the_key() {
        // The iPad's ⌘⇧Z (redo) carries ⌘ and ⇧ only as flags.
        let mut translator = KeyTranslator::new(CommandKeyMapping::Control);
        assert_eq!(
            translator.key(Z, true, flags::COMMAND | flags::SHIFT),
            [down(LEFT_SHIFT), down(LEFT_CONTROL), down(Z_KEY), up(LEFT_CONTROL), up(LEFT_SHIFT)]
        );
        assert_eq!(translator.key(Z, false, flags::COMMAND | flags::SHIFT), [up(Z_KEY)]);
        assert!(!translator.is_holding_keys());
    }

    #[test]
    fn command_and_control_are_one_control() {
        let mut translator = KeyTranslator::new(CommandKeyMapping::Control);
        translator.flags_changed(mac::CONTROL, flags::CONTROL);
        assert_eq!(translator.key(V, true, flags::CONTROL | flags::COMMAND), [down(V_KEY)]);
    }

    #[test]
    fn stale_modifiers_are_released() {
        let mut translator = KeyTranslator::new(CommandKeyMapping::Control);
        translator.flags_changed(mac::OPTION, flags::OPTION);
        assert_eq!(translator.key(V, true, 0), [up(LEFT_ALT), down(V_KEY)]);
    }

    #[test]
    fn repeats_press_again_and_unknown_releases_are_dropped() {
        let mut translator = KeyTranslator::new(CommandKeyMapping::Control);
        let left = WinKey::Scan { code: 0x4B, extended: true };
        assert_eq!(translator.key(LEFT_ARROW, true, 0), [down(left)]);
        assert_eq!(translator.key(LEFT_ARROW, true, 0), [down(left)]);
        assert_eq!(translator.key(LEFT_ARROW, false, 0), [up(left)]);
        assert_eq!(translator.key(LEFT_ARROW, false, 0), []);
        assert_eq!(translator.flags_changed(mac::SHIFT, 0), []);
    }

    #[test]
    fn caps_lock_toggles_with_each_event() {
        let mut translator = KeyTranslator::new(CommandKeyMapping::Control);
        assert_eq!(translator.flags_changed(mac::CAPS_LOCK, flags::CAPS_LOCK), [down(CAPS_LOCK), up(CAPS_LOCK)]);
        assert_eq!(translator.flags_changed(mac::CAPS_LOCK, 0), [down(CAPS_LOCK), up(CAPS_LOCK)]);
        assert!(!translator.is_holding_keys());
    }

    #[test]
    fn release_all_lets_go_of_keys_before_modifiers() {
        let mut translator = KeyTranslator::new(CommandKeyMapping::Control);
        translator.flags_changed(mac::SHIFT, flags::SHIFT);
        translator.key(V, true, flags::SHIFT);
        assert_eq!(translator.release_all(), [up(V_KEY), up(LEFT_SHIFT)]);
        assert_eq!(translator.release_all(), []);
    }

    const BACKSPACE: u16 = 0x33;
    const BACKSPACE_KEY: WinKey = WinKey::Scan { code: 0x0E, extended: false };

    /// The 2026-11-29 case: another connection holds a Ctrl that this translator never pressed, and Backspace went out as
    /// Ctrl+Backspace.
    #[test]
    fn a_modifier_down_in_windows_but_not_held_here_is_released_before_the_key() {
        let mut translator = KeyTranslator::new(CommandKeyMapping::Control);
        let planned = translator.key(BACKSPACE, true, 0);
        assert_eq!(planned, [down(BACKSPACE_KEY)]);
        assert_eq!(translator.stray_releases(&[LEFT_CONTROL], &planned), [up(LEFT_CONTROL)]);
        assert_eq!(translator.stray_releases(&[LEFT_CONTROL, RIGHT_SHIFT], &planned), [up(LEFT_CONTROL), up(RIGHT_SHIFT)]);
    }

    #[test]
    fn what_this_translator_holds_is_not_stray() {
        let mut translator = KeyTranslator::new(CommandKeyMapping::Control);
        translator.flags_changed(mac::COMMAND, flags::COMMAND);
        let planned = translator.key(V, true, flags::COMMAND);
        assert_eq!(translator.stray_releases(&[LEFT_CONTROL], &planned), []);
    }

    #[test]
    fn a_release_that_is_planned_anyway_is_not_sent_twice() {
        let mut translator = KeyTranslator::new(CommandKeyMapping::Control);
        translator.flags_changed(mac::OPTION, flags::OPTION);
        let planned = translator.key(V, true, 0);
        assert_eq!(planned, [up(LEFT_ALT), down(V_KEY)]);
        assert_eq!(translator.stray_releases(&[LEFT_ALT], &planned), []);
    }

    #[test]
    fn keys_that_are_not_modifiers_are_ignored() {
        let translator = KeyTranslator::new(CommandKeyMapping::Control);
        assert_eq!(translator.stray_releases(&[V_KEY, CAPS_LOCK], &[]), []);
    }

    #[test]
    fn the_left_ctrl_that_alt_gr_brings_is_left_alone() {
        let translator = KeyTranslator::new(CommandKeyMapping::Control);
        assert_eq!(translator.stray_releases(&[LEFT_CONTROL, RIGHT_ALT], &[]), [up(RIGHT_ALT)]);
        let mut holding = KeyTranslator::new(CommandKeyMapping::Control);
        holding.flags_changed(mac::RIGHT_OPTION, flags::OPTION);
        assert_eq!(holding.stray_releases(&[LEFT_CONTROL, RIGHT_ALT], &[]), []);
    }

    #[test]
    fn modifier_names_for_the_log() {
        let mut translator = KeyTranslator::new(CommandKeyMapping::Control);
        assert_eq!(translator.held_modifier_names(), "none");
        translator.flags_changed(mac::COMMAND, flags::COMMAND);
        assert_eq!(translator.held_modifier_names(), "ctrl");
        translator.flags_changed(mac::SHIFT, flags::SHIFT | flags::COMMAND);
        translator.flags_changed(mac::RIGHT_SHIFT, flags::SHIFT | flags::COMMAND);
        assert_eq!(translator.held_modifier_names(), "shift+ctrl");
        assert_eq!(modifier_names([V_KEY]), "none");
        assert_eq!(modifier_names([LEFT_ALT, RIGHT_ALT]), "alt");
    }

    #[test]
    fn every_modifier_key_is_listed_once() {
        let keys: BTreeSet<WinKey> = MODIFIER_KEYS.iter().map(|&(_, key)| key).collect();
        assert_eq!(keys.len(), 8);
        assert!(keys.iter().all(|&key| Modifier::of(key).is_some()));
    }
}

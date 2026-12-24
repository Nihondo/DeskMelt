//! The keyboard of a Windows client: Windows key events (what a `WH_KEYBOARD_LL` hook sees: virtual key, scan code,
//! extended flag) as the Mac key codes and `CGEventFlags` the protocol carries (`InputEvent`), and which key presses go
//! to the remote machine and which stay with this PC (`DMInput/KeyForwardingPolicy.swift`).
//!
//! Key codes are physical positions, so the translation goes by scan code, and the table is the inverse of the one the
//! Windows server uses the other way round (`dm_core::keymap::win_key`): what the server types for a Mac key is the key
//! this client sends it for. Keypad keys go by their position as well (Num Lock does not matter: the server types
//! them by virtual key), and the Japanese keys by scan code, which a physical keyboard sets and `SendInput` does not.
//!
//! Modifiers (`ModifierScheme`), chosen by the server and the user's `MacModifierMapping`:
//!
//! - a Mac server with `MacModifierMapping::CtrlIsCommand` (⌘ is where Windows users have Ctrl): Ctrl → ⌘, Win → ⌃;
//! - a Mac server with `MacModifierMapping::Physical`: Ctrl → ⌃, Win → ⌘;
//! - a Windows server: Ctrl → ⌃ (the server types Ctrl for it), Win → the right ⌘, which the server types as the Windows key
//!   when the `hello` says `rightCommandIsWindowsKey` (the client always does);
//! - Alt → ⌥ and Shift → ⇧ everywhere, left and right apart (the device-dependent flag bits).

use std::collections::{BTreeSet, HashMap};
use std::time::{Duration, Instant};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use dm_core::keymap::{CommandKeyMapping, WinKey, flags, mac, win_key};
use crate::key_remap::{KeyRemapRule, KeyRemapper, Remapped, SourceKind};
use crate::local_ime_keys::is_typing_key;
use dm_protocol::{InputEvent, ServerPlatform};
use serde::{Deserialize, Serialize};

// Virtual key codes of the hook's events (`winuser.h`).
pub const VK_TAB: u16 = 0x09;
pub const VK_SHIFT: u16 = 0x10;
pub const VK_CONTROL: u16 = 0x11;
pub const VK_MENU: u16 = 0x12;
pub const VK_CAPITAL: u16 = 0x14;
pub const VK_ESCAPE: u16 = 0x1B;
pub const VK_KANJI: u16 = 0x19;
pub const VK_CONVERT: u16 = 0x1C;
pub const VK_NONCONVERT: u16 = 0x1D;
pub const VK_SPACE: u16 = 0x20;
pub const VK_LWIN: u16 = 0x5B;
pub const VK_RWIN: u16 = 0x5C;
pub const VK_C: u16 = 0x43;
pub const VK_D: u16 = 0x44;
pub const VK_G: u16 = 0x47;
pub const VK_I: u16 = 0x49;
pub const VK_J: u16 = 0x4A;
pub const VK_S: u16 = 0x53;
pub const VK_T: u16 = 0x54;
pub const VK_W: u16 = 0x57;
pub const VK_LSHIFT: u16 = 0xA0;
pub const VK_RSHIFT: u16 = 0xA1;
pub const VK_LCONTROL: u16 = 0xA2;
pub const VK_RCONTROL: u16 = 0xA3;
pub const VK_LMENU: u16 = 0xA4;
pub const VK_RMENU: u16 = 0xA5;
pub const VK_OEM_ATTN: u16 = 0xF0;
pub const VK_OEM_COPY: u16 = 0xF2;
pub const VK_OEM_AUTO: u16 = 0xF3;
pub const VK_OEM_ENLW: u16 = 0xF4;

/// Scan codes (set 1) of the Japanese keys.
const SCAN_NONCONVERT: u8 = 0x7B;
const SCAN_CONVERT: u8 = 0x79;
const SCAN_HIRAGANA: u8 = 0x70;
/// ろ (the key next to the right Shift) and ¥: on a Japanese keyboard only. The Brazilian layout has a key at the place of ろ and
/// is not supported (decided 2026-11-25), so these settle the keyboard too, as on the iPad and Android.
const SCAN_RO: u8 = 0x73;
const SCAN_YEN: u8 = 0x7D;
/// An Apple JIS keyboard's かな and 英数 (HID Lang1 / Lang2; Hangul and Hanja on a Korean keyboard). A Japanese layout gives them
/// `VK_IME_ON` / `VK_IME_OFF` and the extended scan codes 0xF2 / 0xF1, as ordinary keys. Another layout (the US one) gives no
/// virtual key of their own (0xFF or 0xE9) and the plain scan codes 0x72 / 0x71, and **only releases: a push reaches the hook as
/// two key-up events, about the length of the push apart, and no key-down** (measured on windows-pc, 2026-11-25). So the plain
/// scan codes are found by scan code and count as one press at the first event, up or down (`presses`).
const SCAN_KANA: u8 = 0x72;
const SCAN_EISU: u8 = 0x71;
const SCAN_KANA_EXTENDED: u8 = 0xF2;
const SCAN_EISU_EXTENDED: u8 = 0xF1;
/// 半角/全角 on a Japanese keyboard, the grave accent key on the others.
const SCAN_HALFWIDTH_FULLWIDTH: u8 = 0x29;

/// The keypad block by position, Num Lock on or off: scan code → Mac key code.
const KEYPAD_SCANS: [(u8, u16); 14] = [
    (0x52, 0x52), // 0
    (0x4F, 0x53), // 1
    (0x50, 0x54), // 2
    (0x51, 0x55), // 3
    (0x4B, 0x56), // 4
    (0x4C, 0x57), // 5
    (0x4D, 0x58), // 6
    (0x47, 0x59), // 7
    (0x48, 0x5B), // 8
    (0x49, 0x5C), // 9
    (0x53, 0x41), // .
    (0x4A, 0x4E), // -
    (0x4E, 0x45), // +
    (0x37, 0x43), // *
];

/// System shortcuts that can be sent to the remote machine instead of being left to this PC (the Windows counterpart of
/// `SystemShortcut`). ⌃⌥⇧ with a key is never in a group: it always stays with DeskMelt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SystemShortcut {
    /// Ctrl+Space: the input method (the remote machine's switches, not this PC's).
    InputSource,
    /// Alt+Tab, Alt+Shift+Tab, Alt+Esc.
    AppSwitcher,
    /// The Windows key and every shortcut with it, and Ctrl+Esc. For a Windows server only: to a Mac server the Windows
    /// key is a modifier (⌃ or ⌘) and always goes along.
    WindowsKey,
}

/// Where a system shortcut goes (G-66, the same as Swift's `ShortcutScope`): the one choice the settings page shows for the
/// two sets `ClientSettings` keeps (`window_shortcuts_sent_to_remote`, `display_shortcuts_sent_to_remote`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShortcutScope {
    /// Stays with this PC, in windows and in entire screens.
    Local,
    /// Goes to the remote machine from a window that shows a whole display only.
    EntireScreen,
    /// Goes to the remote machine from every window.
    Always,
}

/// What ⌘ and ⌃ are on a Mac server.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MacModifierMapping {
    /// Ctrl is ⌘ and Win is ⌃: Ctrl+C copies, as on this PC.
    #[default]
    CtrlIsCommand,
    /// Ctrl is ⌃ and Win is ⌘: the keys' own names.
    Physical,
}

/// The physical layout of this PC's keyboard, for the server to type with (`Hello.keyboardType`) and for the keys that
/// differ (半角/全角 against the grave accent key).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum KeyboardLayout {
    /// Asked of Windows (`GetKeyboardType`).
    #[default]
    Automatic,
    Jis,
    Ansi,
    Iso,
}

impl KeyboardLayout {
    /// An `LMGetKbdType()` value of that layout (40 ANSI, 41 ISO, 42 JIS).
    pub fn keyboard_type(self) -> Option<u32> {
        match self {
            Self::Automatic => None,
            Self::Ansi => Some(40),
            Self::Iso => Some(41),
            Self::Jis => Some(42),
        }
    }
}

/// One event of a low-level keyboard hook.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyEvent {
    pub vk: u16,
    pub scan_code: u16,
    pub extended: bool,
    pub is_down: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Physical {
    LeftShift,
    RightShift,
    LeftControl,
    RightControl,
    LeftAlt,
    RightAlt,
    LeftWin,
    RightWin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Role {
    key_code: u16,
    flag: u64,
    device: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModifierScheme {
    ctrl_is_command: bool,
    /// Both Windows keys are the right ⌘ (a Windows server).
    win_is_right_command: bool,
}

impl ModifierScheme {
    pub fn for_server(platform: ServerPlatform, mapping: MacModifierMapping) -> Self {
        match platform {
            ServerPlatform::Windows => Self { ctrl_is_command: false, win_is_right_command: true },
            ServerPlatform::MacOs => {
                Self { ctrl_is_command: mapping == MacModifierMapping::CtrlIsCommand, win_is_right_command: false }
            }
        }
    }

    fn role(self, key: Physical) -> Role {
        let command = |right: bool| Role {
            key_code: if right { mac::RIGHT_COMMAND } else { mac::COMMAND },
            flag: flags::COMMAND,
            device: if right { flags::DEVICE_RIGHT_COMMAND } else { flags::DEVICE_LEFT_COMMAND },
        };
        let control = |right: bool| Role {
            key_code: if right { mac::RIGHT_CONTROL } else { mac::CONTROL },
            flag: flags::CONTROL,
            device: if right { flags::DEVICE_RIGHT_CONTROL } else { flags::DEVICE_LEFT_CONTROL },
        };
        match key {
            Physical::LeftShift => Role { key_code: mac::SHIFT, flag: flags::SHIFT, device: flags::DEVICE_LEFT_SHIFT },
            Physical::RightShift => {
                Role { key_code: mac::RIGHT_SHIFT, flag: flags::SHIFT, device: flags::DEVICE_RIGHT_SHIFT }
            }
            Physical::LeftAlt => Role { key_code: mac::OPTION, flag: flags::OPTION, device: flags::DEVICE_LEFT_OPTION },
            Physical::RightAlt => {
                Role { key_code: mac::RIGHT_OPTION, flag: flags::OPTION, device: flags::DEVICE_RIGHT_OPTION }
            }
            Physical::LeftControl | Physical::RightControl => {
                let right = key == Physical::RightControl;
                if self.ctrl_is_command { command(right) } else { control(right) }
            }
            Physical::LeftWin | Physical::RightWin => {
                let right = key == Physical::RightWin;
                if self.win_is_right_command {
                    command(true)
                } else if self.ctrl_is_command {
                    control(right)
                } else {
                    command(right)
                }
            }
        }
    }
}

struct Tables {
    scan: HashMap<(u8, bool), u16>,
    virtual_keys: HashMap<u16, u16>,
}

/// The inverse of `win_key` for the keys that are not modifiers: Set 1 scan code (with the E0 flag) → Mac key code, and
/// virtual key → Mac key code for the keys the server types by virtual key (keypad, volume, the input method keys).
fn tables() -> &'static Tables {
    static TABLES: OnceLock<Tables> = OnceLock::new();
    TABLES.get_or_init(|| {
        let mut scan = HashMap::new();
        let mut virtual_keys = HashMap::new();
        for key_code in 0u16..=0x7F {
            if (0x36..=0x3F).contains(&key_code) {
                continue; // modifiers, caps lock and fn
            }
            match win_key(key_code, CommandKeyMapping::Control) {
                Some(WinKey::Scan { code, extended }) => {
                    scan.insert((code, extended), key_code);
                }
                Some(WinKey::Virtual(vk)) => {
                    virtual_keys.insert(vk, key_code);
                }
                None => {}
            }
        }
        Tables { scan, virtual_keys }
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    Modifier(Physical),
    CapsLock,
    /// A key of a Japanese keyboard that Windows treats as a lock: 半角/全角, ひらがな and 英数 with the Japanese layout in
    /// force, and 半角/全角 on a Japanese keyboard with another layout. Each push goes to the server as one press (down and
    /// up), whatever the key says about being held: Windows gives these keys no release of their own (the release of one
    /// comes with the next of them, under the scan code of that next key; measured on windows-pc, 2026-11-22), and a held key
    /// repeats as a run of presses.
    OneShot(u16),
    Key(u16),
    Unmapped,
}

/// The plain scan codes of かな and 英数 (see `SCAN_KANA`) give, with a layout that is not the Japanese one, only releases: a key-up
/// when the key goes down and another when it comes up, however long the push is (measured on windows-pc, 2026-11-25). Whether
/// this event is such a key-up (`KeyMapper::one_shot_press` pairs them: the first is the press, the second the release).
fn is_up_only_key(event: &KeyEvent, class: Class) -> bool {
    !event.is_down && matches!(class, Class::OneShot(_)) && !event.extended && matches!(event.scan_code as u8, SCAN_KANA | SCAN_EISU)
}

/// What tells a physical key from another for `KeyRemapper`. A held key goes by its scan code (and the extended bit): with a layout
/// that is not the Japanese one Windows reports 変換, ひらがな and ¥ all as virtual key 0xFF, and a rule of one of them would be
/// taken for the repeat of another that is down (review of 2026-11-25). A key with no scan code (an injected one) goes by minus its
/// virtual key, which cannot meet a scan code's identity. The one-press keys keep the virtual key: the release of one comes under
/// the scan code of another of them (`Class::OneShot`), and the virtual key is what stays the same.
fn remap_identity(event: &KeyEvent, class: Class) -> i32 {
    if matches!(class, Class::Key(_)) && event.scan_code != 0 {
        return i32::from(event.scan_code) | if event.extended { 0x10000 } else { 0 };
    }
    -i32::from(event.vk)
}

/// Whether the key press shows the keyboard is a Japanese one (変換, 無変換, ひらがな, ろ, ¥), whatever Windows says.
fn shows_japanese_keyboard(event: &KeyEvent) -> bool {
    event.is_down && !event.extended && matches!(event.scan_code as u8, SCAN_NONCONVERT | SCAN_CONVERT | SCAN_HIRAGANA | SCAN_RO | SCAN_YEN)
}

fn classify(event: &KeyEvent, layout_is_jis: bool) -> Class {
    let scan = event.scan_code as u8;
    // Modifiers: a hook reports the left and right keys apart; a generic code (from `SendInput`) goes by scan code.
    match event.vk {
        VK_LSHIFT => return Class::Modifier(Physical::LeftShift),
        VK_RSHIFT => return Class::Modifier(Physical::RightShift),
        VK_LCONTROL => return Class::Modifier(Physical::LeftControl),
        VK_RCONTROL => return Class::Modifier(Physical::RightControl),
        VK_LMENU => return Class::Modifier(Physical::LeftAlt),
        VK_RMENU => return Class::Modifier(Physical::RightAlt),
        VK_LWIN => return Class::Modifier(Physical::LeftWin),
        VK_RWIN => return Class::Modifier(Physical::RightWin),
        VK_SHIFT => {
            return Class::Modifier(if scan == 0x36 { Physical::RightShift } else { Physical::LeftShift });
        }
        VK_CONTROL => {
            return Class::Modifier(if event.extended { Physical::RightControl } else { Physical::LeftControl });
        }
        VK_MENU => return Class::Modifier(if event.extended { Physical::RightAlt } else { Physical::LeftAlt }),
        _ => {}
    }
    // The lock-like keys of the Japanese layout by virtual key, before the scan code: the release of one comes under another key's scan code, and the
    // virtual key is what stays the same (the Japanese layout; with another layout the keys are ordinary and go by scan code).
    match event.vk {
        VK_OEM_AUTO | VK_OEM_ENLW | VK_KANJI => return Class::OneShot(mac::INPUT_METHOD_TOGGLE),
        VK_OEM_ATTN => return Class::OneShot(mac::JIS_EISU),
        VK_OEM_COPY => return Class::OneShot(mac::KATAKANA_HIRAGANA),
        _ => {}
    }
    if event.vk == VK_CAPITAL || scan == 0x3A {
        return Class::CapsLock;
    }
    // The other Japanese keys by scan code; by virtual key only where there is no scan code (an injected key).
    match scan {
        SCAN_NONCONVERT if !event.extended => return Class::Key(mac::MUHENKAN),
        SCAN_CONVERT if !event.extended => return Class::Key(mac::HENKAN),
        SCAN_HIRAGANA if !event.extended => return Class::Key(mac::KATAKANA_HIRAGANA),
        SCAN_KANA if !event.extended => return Class::OneShot(mac::JIS_KANA),
        SCAN_EISU if !event.extended => return Class::OneShot(mac::JIS_EISU),
        SCAN_KANA_EXTENDED if event.extended => return Class::Key(mac::JIS_KANA),
        SCAN_EISU_EXTENDED if event.extended => return Class::Key(mac::JIS_EISU),
        SCAN_HALFWIDTH_FULLWIDTH if !event.extended && layout_is_jis => return Class::OneShot(mac::INPUT_METHOD_TOGGLE),
        _ => {}
    }
    if event.scan_code == 0 {
        match event.vk {
            VK_NONCONVERT => return Class::Key(mac::MUHENKAN),
            VK_CONVERT => return Class::Key(mac::HENKAN),
            // VK_KANA (0x15) is Hangul on a Korean keyboard and VK_OEM_FINISH (0xF1, Katakana) is another key from
            // ひらがな: neither is taken (measured on Windows 11 with Microsoft IME, 2026-11-22).
            _ => {}
        }
    }
    if !event.extended
        && let Some(&(_, key_code)) = KEYPAD_SCANS.iter().find(|(code, _)| *code == scan)
    {
        return Class::Key(key_code);
    }
    let tables = tables();
    if let Some(&key_code) = tables.virtual_keys.get(&event.vk) {
        return Class::Key(key_code);
    }
    match tables.scan.get(&(scan, event.extended)) {
        Some(&key_code) => Class::Key(key_code),
        None => Class::Unmapped,
    }
}

/// A key only a Japanese keyboard has (変換, 無変換, ひらがな) was pressed in this process: the keyboard is Japanese whatever
/// Windows says. A viewer window is made again at each activation with a new `KeyRouter`, so the finding is kept here.
static JAPANESE_KEYBOARD_SEEN: AtomicBool = AtomicBool::new(false);

/// Whether a key only a Japanese keyboard has was pressed since the app started (`KeyRouter::route`).
pub fn japanese_keyboard_seen() -> bool {
    JAPANESE_KEYBOARD_SEEN.load(Ordering::Relaxed)
}

/// What was seen is forgotten: a result of "Identify Keyboard" was saved, and the keys pressed before it say nothing about the
/// keyboard it was for. A Japanese-only key pressed afterwards counts again.
pub fn forget_japanese_keyboard_seen() {
    forget_japanese_keyboard_seen_in(&JAPANESE_KEYBOARD_SEEN);
}

fn forget_japanese_keyboard_seen_in(seen: &AtomicBool) {
    seen.store(false, Ordering::Relaxed);
}

/// The modifiers held on this PC, for the forwarding policy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HeldModifiers {
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
    pub windows: bool,
}

/// Turns Windows key events into the protocol's key events and remembers what is held down.
#[derive(Clone, Debug)]
pub struct KeyMapper {
    scheme: ModifierScheme,
    layout_is_jis: bool,
    modifiers: BTreeSet<Physical>,
    keys: BTreeSet<u16>,
    caps_lock_on: bool,
    /// When each one-shot key last came down (`Class::OneShot`): a push that follows within `ONE_SHOT_WINDOW` is the repeat
    /// of a held key, not another press.
    one_shot_at: HashMap<u16, Instant>,
    /// When the first key-up of a push of a key that gives only releases came (`is_up_only_key`): the next key-up of the key is
    /// the release of that push, however long after, until `UP_ONLY_PAIR_EXPIRY`.
    up_only_pushed_at: HashMap<u16, Instant>,
}

/// A push of a key that gives only releases (`is_up_only_key`) that is longer than this is not waited for: the key-up that comes
/// after it is a new push. (Nobody holds かな that long; it keeps a push that gave a single key-up from eating the next one.)
const UP_ONLY_PAIR_EXPIRY: Duration = Duration::from_secs(5);

/// A one-shot key (`Class::OneShot`) that comes down again within this time of its last coming down is repeating: the
/// first repeat of a held key comes after the keyboard's repeat delay (500 ms by default) and the next ones every 30 ms.
/// The price is that a second deliberate push within this time is dropped, and that a key held past the repeat delay
/// acts twice on a setting that waits longer than this.
const ONE_SHOT_WINDOW: Duration = Duration::from_millis(700);

impl KeyMapper {
    pub fn new(scheme: ModifierScheme, layout_is_jis: bool) -> Self {
        Self {
            scheme,
            layout_is_jis,
            modifiers: BTreeSet::new(),
            keys: BTreeSet::new(),
            caps_lock_on: false,
            one_shot_at: HashMap::new(),
            up_only_pushed_at: HashMap::new(),
        }
    }

    pub fn held_modifiers(&self) -> HeldModifiers {
        let has = |keys: [Physical; 2]| keys.iter().any(|key| self.modifiers.contains(key));
        HeldModifiers {
            shift: has([Physical::LeftShift, Physical::RightShift]),
            control: has([Physical::LeftControl, Physical::RightControl]),
            alt: has([Physical::LeftAlt, Physical::RightAlt]),
            windows: has([Physical::LeftWin, Physical::RightWin]),
        }
    }

    pub fn is_holding_keys(&self) -> bool {
        !self.modifiers.is_empty() || !self.keys.is_empty()
    }

    /// `CGEventFlags` of what is held: the `modifiers` of mouse events sent while keys are down.
    pub fn flags(&self) -> u64 {
        let mut value = self.modifiers.iter().fold(0, |value, &key| {
            let role = self.scheme.role(key);
            value | role.flag | role.device
        });
        if self.caps_lock_on {
            value |= flags::CAPS_LOCK;
        }
        value
    }

    /// Whether a push of a one-press key is the repeat of the one before (it comes within [`ONE_SHOT_WINDOW`] of it), and
    /// takes the time of this push as the last.
    fn one_shot_is_repeat(&mut self, key_code: u16, now: Instant) -> bool {
        let previous = self.one_shot_at.insert(key_code, now);
        previous.is_some_and(|before| now.saturating_duration_since(before) < ONE_SHOT_WINDOW)
    }

    /// What an event of a one-press key (`Class::OneShot`) is: `Some(is_repeat)` for a press (a repeat of a held key is one
    /// that comes soon after the last), `None` for what is nothing (a release). A key that gives only releases
    /// (`is_up_only_key`) is paired instead of timed: the first key-up of a push is its press, the next one its release,
    /// whatever the push's length; a key-down, where a layout gives one, is an ordinary press.
    fn one_shot_press(&mut self, event: &KeyEvent, class: Class, key_code: u16, now: Instant) -> Option<bool> {
        if is_up_only_key(event, class) {
            // The key-up of a push that did give a key-down (a layout that gives them) is its release, as is the second key-up of one
            // that gave none.
            let is_after_a_down = self.one_shot_at.get(&key_code).is_some_and(|down| now.saturating_duration_since(*down) < UP_ONLY_PAIR_EXPIRY);
            let is_release = self
                .up_only_pushed_at
                .remove(&key_code)
                .is_some_and(|pushed| now.saturating_duration_since(pushed) < UP_ONLY_PAIR_EXPIRY);
            if is_release || is_after_a_down {
                return None;
            }
            self.up_only_pushed_at.insert(key_code, now);
            return Some(false);
        }
        if !event.is_down {
            return None;
        }
        self.up_only_pushed_at.remove(&key_code);
        Some(self.one_shot_is_repeat(key_code, now))
    }

    fn holds(&self, class: Class) -> bool {
        match class {
            Class::Modifier(key) => self.modifiers.contains(&key),
            Class::Key(key_code) => self.keys.contains(&key_code),
            Class::CapsLock | Class::OneShot(_) | Class::Unmapped => false,
        }
    }

    #[cfg(test)]
    fn process(&mut self, event: &KeyEvent) -> Vec<InputEvent> {
        self.process_at(event, Instant::now())
    }

    /// `process` at a given time (for the repeat of a one-shot key).
    fn process_at(&mut self, event: &KeyEvent, now: Instant) -> Vec<InputEvent> {
        match classify(event, self.layout_is_jis) {
            Class::Modifier(key) => {
                // Auto-repeat of a held modifier, or a release of one that was never pressed: nothing changed.
                let changed = if event.is_down { self.modifiers.insert(key) } else { self.modifiers.remove(&key) };
                if !changed {
                    return Vec::new();
                }
                vec![InputEvent::FlagsChanged { key_code: self.scheme.role(key).key_code, modifiers: self.flags() }]
            }
            Class::CapsLock => {
                // The Mac reports caps lock as a state that changes with each press: one event per press.
                if !event.is_down {
                    return Vec::new();
                }
                self.caps_lock_on = !self.caps_lock_on;
                vec![InputEvent::FlagsChanged { key_code: mac::CAPS_LOCK, modifiers: self.flags() }]
            }
            class @ Class::OneShot(key_code) => {
                // One press per push, however long it is held: a release is nothing (Windows gives these keys none of
                // their own), and a push soon after the last one is its repeat.
                if self.one_shot_press(event, class, key_code, now) != Some(false) {
                    return Vec::new();
                }
                let modifiers = self.flags();
                vec![
                    InputEvent::Key { key_code, is_down: true, is_repeat: false, modifiers },
                    InputEvent::Key { key_code, is_down: false, is_repeat: false, modifiers },
                ]
            }
            Class::Key(key_code) => {
                if event.is_down {
                    let is_repeat = !self.keys.insert(key_code);
                    vec![InputEvent::Key { key_code, is_down: true, is_repeat, modifiers: self.flags() }]
                } else if self.keys.remove(&key_code) {
                    vec![InputEvent::Key { key_code, is_down: false, is_repeat: false, modifiers: self.flags() }]
                } else {
                    Vec::new()
                }
            }
            Class::Unmapped => Vec::new(),
        }
    }

    /// Lets go of everything held: the focus, the connection or the stream went away, or the screen locked. Keys first,
    /// then modifiers, so that nothing is typed as a shortcut on the way.
    pub fn release_all(&mut self) -> Vec<InputEvent> {
        self.one_shot_at.clear();
        self.up_only_pushed_at.clear();
        let mut events = Vec::new();
        for key_code in std::mem::take(&mut self.keys) {
            events.push(InputEvent::Key { key_code, is_down: false, is_repeat: false, modifiers: self.flags() });
        }
        let held: Vec<Physical> = self.modifiers.iter().copied().collect();
        for key in held {
            self.modifiers.remove(&key);
            events.push(InputEvent::FlagsChanged { key_code: self.scheme.role(key).key_code, modifiers: self.flags() });
        }
        events
    }
}

/// What to do with a key event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Disposition {
    /// Send it and keep it from this PC.
    Forward,
    /// Leave it to this PC.
    Local,
    /// Send it and let this PC see it too (Shift, Ctrl and Alt: so that Alt+Tab can still be local).
    Both,
}

/// Which key presses stay on this PC while a remote window is in front (`KeyForwardingPolicy`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyPolicy {
    target: ServerPlatform,
    /// Shortcuts taken ahead of the system and sent to the remote machine.
    pub sent_shortcuts: BTreeSet<SystemShortcut>,
}

impl KeyPolicy {
    pub fn new(target: ServerPlatform, sent_shortcuts: BTreeSet<SystemShortcut>) -> Self {
        Self { target, sent_shortcuts }
    }

    /// The input method switches the remote machine's, as it always did on the Mac client.
    pub fn default_sent_shortcuts() -> BTreeSet<SystemShortcut> {
        BTreeSet::from([SystemShortcut::InputSource])
    }

    /// ⌃⌥⇧ with a key: DeskMelt's own shortcuts (the Mac client's ⌃⌥⌘).
    pub fn is_reserved(held: HeldModifiers) -> bool {
        held.control && held.alt && held.shift
    }

    /// The group of system shortcuts a key press belongs to, if any. `held` is what is down on this PC.
    pub fn shortcut(vk: u16, held: HeldModifiers) -> Option<SystemShortcut> {
        if Self::is_reserved(held) {
            return None;
        }
        let HeldModifiers { shift, control, alt, windows } = held;
        if windows || (control && !alt && !shift && vk == VK_ESCAPE) {
            return Some(SystemShortcut::WindowsKey);
        }
        if alt && !control && matches!(vk, VK_TAB | VK_ESCAPE) {
            return Some(SystemShortcut::AppSwitcher);
        }
        if control && !alt && !shift && vk == VK_SPACE {
            return Some(SystemShortcut::InputSource);
        }
        None
    }

    fn sends_windows_key(&self) -> bool {
        self.target == ServerPlatform::MacOs || self.sent_shortcuts.contains(&SystemShortcut::WindowsKey)
    }

    fn disposition(&self, class: Class, vk: u16, held: HeldModifiers) -> Disposition {
        let forward_if = |sent: bool| if sent { Disposition::Forward } else { Disposition::Local };
        match class {
            Class::Modifier(Physical::LeftWin | Physical::RightWin) => forward_if(self.sends_windows_key()),
            Class::Modifier(_) => Disposition::Both,
            _ if Self::is_reserved(held) => Disposition::Local,
            _ => match Self::shortcut(vk, held) {
                Some(SystemShortcut::WindowsKey) => forward_if(self.sends_windows_key()),
                Some(shortcut) => forward_if(self.sent_shortcuts.contains(&shortcut)),
                None => Disposition::Forward,
            },
        }
    }
}

/// What the hook does with one key event.
#[derive(Clone, Debug, PartialEq)]
pub struct Routing {
    /// To send to the server, in order.
    pub events: Vec<InputEvent>,
    /// Keep the event from this PC (the hook returns without calling the next hook).
    pub swallow: bool,
}

/// Local DeskMelt actions bound to `Ctrl+Alt+Shift+<key>` (the Windows counterpart of `ClientMenuShortcuts`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ReservedShortcut {
    StopViewing = 1,
    CopyPicture = 2,
    SavePicture = 3,
    Pin = 4,
    LocalInput = 5,
    ToggleStatistics = 6,
    ShowMenu = 7,
    /// The window's server's desktop widgets (G-102 / W-127).
    ShowWidgets = 8,
}

impl ReservedShortcut {
    pub fn from_vk(vk: u16) -> Option<Self> {
        match vk {
            VK_W => Some(Self::StopViewing),
            VK_C => Some(Self::CopyPicture),
            VK_S => Some(Self::SavePicture),
            VK_T => Some(Self::Pin),
            VK_J => Some(Self::LocalInput),
            VK_I => Some(Self::ToggleStatistics),
            VK_D => Some(Self::ShowMenu),
            VK_G => Some(Self::ShowWidgets),
            _ => None,
        }
    }

    pub fn from_code(code: usize) -> Option<Self> {
        match code {
            1 => Some(Self::StopViewing),
            2 => Some(Self::CopyPicture),
            3 => Some(Self::SavePicture),
            4 => Some(Self::Pin),
            5 => Some(Self::LocalInput),
            6 => Some(Self::ToggleStatistics),
            7 => Some(Self::ShowMenu),
            8 => Some(Self::ShowWidgets),
            _ => None,
        }
    }

    /// Whether this shortcut can execute on a viewer window with `is_dialog` and `popup_controls`.
    pub fn is_enabled_for(self, is_dialog: bool, popup_controls: bool) -> bool {
        match self {
            Self::ShowMenu => popup_controls,
            Self::ToggleStatistics => true,
            Self::StopViewing | Self::CopyPicture | Self::SavePicture | Self::Pin | Self::LocalInput | Self::ShowWidgets => !is_dialog,
        }
    }
}

/// The mapper and the policy together: what the hook of a remote window calls for each key event.
#[derive(Clone, Debug)]
pub struct KeyRouter {
    mapper: KeyMapper,
    policy: KeyPolicy,
    /// The modifiers down on this PC, whether or not they were sent: the policy goes by what the user presses.
    physical: BTreeSet<Physical>,
    /// Typing goes through this PC's input method (`LocalInputMethod.swift` on the Mac): the typing keys stay here.
    local_input: bool,
    /// The input method has text being composed: it gets every key.
    is_composing: bool,
    /// Caps Lock is a toggle rather than a held mapper key; remember a local press so its release follows it.
    local_caps_lock: bool,
    /// Virtual keys currently held from a claimed `Ctrl+Alt+Shift+<key>` local shortcut, so repeats stay suppressed and
    /// releases stay swallowed even if a modifier is released first.
    held_reserved: BTreeSet<u16>,
    /// Non-modifier virtual keys whose initial press fell through to `route` (remote or local IME), so auto-repeats
    /// arriving after `Ctrl+Alt+Shift` are added keep their original routing and still deliver their release.
    held_route_vks: BTreeSet<u16>,
    /// The user's key remapping rules for this server's platform (W-87, `key_remap`).
    remapper: KeyRemapper,
    /// A key only a Japanese keyboard has settles the layout (the layout is left to the program). Off where the user chose one:
    /// the same decision then gives the type told to the server and the key translation.
    detects_japanese_keyboard: bool,
    /// Where such a key is noted (`japanese_keyboard_seen`; a test brings its own).
    evidence: &'static AtomicBool,
    /// A key was pressed and kept from Windows while Alt was down, since the last Alt press (W-118, `alt_chord_sent`).
    alt_chord_sent: bool,
    /// The class of the key `route_at` decided last.
    last_class: Option<Class>,
}

/// Mac key codes that move or edit in the remote window when nothing is being composed (`RemoteContentView`'s
/// `remoteKeyCodes`): Return, Tab, Delete, Escape, the editing and cursor keys and F1…F20.
pub(crate) const REMOTE_KEY_CODES: [u16; 35] = [
    0x24, 0x4C, 0x30, 0x33, 0x35, 0x75, 0x72, 0x73, 0x77, 0x74, 0x79, 0x7B, 0x7C, 0x7D, 0x7E, 0x7A, 0x78, 0x63, 0x76, 0x60, 0x61,
    0x62, 0x64, 0x65, 0x6D, 0x67, 0x6F, 0x69, 0x6B, 0x71, 0x6A, 0x40, 0x4F, 0x50, 0x5A,
];

impl KeyRouter {
    pub fn new(platform: ServerPlatform, mapping: MacModifierMapping, layout_is_jis: bool, policy: KeyPolicy) -> Self {
        Self {
            mapper: KeyMapper::new(ModifierScheme::for_server(platform, mapping), layout_is_jis),
            policy,
            physical: BTreeSet::new(),
            local_input: false,
            is_composing: false,
            local_caps_lock: false,
            held_reserved: BTreeSet::new(),
            held_route_vks: BTreeSet::new(),
            remapper: KeyRemapper::default(),
            detects_japanese_keyboard: true,
            evidence: &JAPANESE_KEYBOARD_SEEN,
            alt_chord_sent: false,
            last_class: None,
        }
    }

    /// Handles DeskMelt's own `Ctrl+Alt+Shift+<key>` shortcuts before key forwarding.
    ///
    /// Returns `Some(Some(shortcut))` on the initial key press when `is_enabled(shortcut)` is true, `Some(None)` on
    /// auto-repeats or the matching key release (so both stay swallowed locally), and `None` when the event is not a
    /// handled reserved shortcut (caller falls through to `route(event)`).
    pub fn claim_reserved_shortcut(
        &mut self,
        event: KeyEvent,
        is_enabled: impl FnOnce(ReservedShortcut) -> bool,
    ) -> Option<Option<ReservedShortcut>> {
        if !event.is_down {
            return self.held_reserved.remove(&event.vk).then_some(None);
        }
        if self.held_reserved.contains(&event.vk) {
            return Some(None);
        }
        let class = classify(&event, self.mapper.layout_is_jis);
        if self.held_route_vks.contains(&event.vk) || self.mapper.holds(class) {
            return None;
        }
        let held = self.physical_modifiers();
        if !KeyPolicy::is_reserved(held) || held.windows {
            return None;
        }
        let shortcut = ReservedShortcut::from_vk(event.vk)?;
        if !is_enabled(shortcut) {
            return None;
        }
        self.held_reserved.insert(event.vk);
        Some(Some(shortcut))
    }

    /// Whether the key `vk` of a reserved shortcut is still down: its press was claimed and its release has not come yet.
    pub fn holds_reserved(&self, vk: u16) -> bool {
        self.held_reserved.contains(&vk)
    }

    /// Typing with this PC's input method instead of the remote machine's.
    pub fn set_local_input(&mut self, is_enabled: bool) {
        self.local_input = is_enabled;
    }

    /// The input method has (or no longer has) text being composed.
    pub fn set_composing(&mut self, is_composing: bool) {
        self.is_composing = is_composing;
    }

    /// Whether a key press belongs to this PC's input method (so it is neither sent nor swallowed): the typing keys, the
    /// keys that switch the input method, and every key while there is text being composed. Combinations with Ctrl, Alt
    /// or Windows, and the keys that edit in the remote window (Return, Tab, arrows, …), still go to the server.
    fn local_input_takes(&self, class: Class, held: HeldModifiers) -> bool {
        let holds_shortcut = held.control || held.alt || held.windows;
        if !self.local_input {
            return false;
        }
        match class {
            Class::OneShot(_) | Class::CapsLock => !holds_shortcut,
            // The rule the iPad, Android and the Mac client share, in its Windows variant (Alt is a shortcut modifier,
            // `local_ime_keys::Rule::Windows`, G-75 2-4): which of Ctrl, Alt or Windows is held does not matter here.
            Class::Key(key_code) => {
                let modifiers = if holds_shortcut { dm_core::keymap::flags::CONTROL } else { 0 };
                crate::local_ime_keys::owner_of_press_with(
                    crate::local_ime_keys::Rule::Windows,
                    Some(key_code),
                    modifiers,
                    self.is_composing,
                ) == crate::local_ime_keys::KeyOwner::Ime
            }
            Class::Modifier(_) | Class::Unmapped => false,
        }
    }

    pub fn mapper(&self) -> &KeyMapper {
        &self.mapper
    }

    fn physical_modifiers(&self) -> HeldModifiers {
        let has = |keys: [Physical; 2]| keys.iter().any(|key| self.physical.contains(key));
        HeldModifiers {
            shift: has([Physical::LeftShift, Physical::RightShift]),
            control: has([Physical::LeftControl, Physical::RightControl]),
            alt: has([Physical::LeftAlt, Physical::RightAlt]),
            windows: has([Physical::LeftWin, Physical::RightWin]),
        }
    }

    /// Whether a key only a Japanese keyboard has settles the layout (true by default). Off for a layout the user chose.
    pub fn set_detects_japanese_keyboard(&mut self, detects: bool) {
        self.detects_japanese_keyboard = detects;
    }

    /// Notes a key only a Japanese keyboard has in `evidence` instead of `japanese_keyboard_seen` (a test, a replay).
    pub(crate) fn with_evidence(mut self, evidence: &'static AtomicBool) -> Self {
        self.evidence = evidence;
        self
    }

    pub fn route(&mut self, event: KeyEvent) -> Routing {
        self.route_at(event, Instant::now())
    }

    /// The settings a recording of this router's next key starts from (G-89): `base`, what the router was made with, with the
    /// layout, the local input method and the composition as they are now.
    pub fn recording_context(&self, base: &crate::key_recording::WindowsContext) -> crate::key_recording::WindowsContext {
        crate::key_recording::WindowsContext {
            layout_is_jis: self.mapper.layout_is_jis,
            local_input: self.local_input,
            composing: self.is_composing,
            ..base.clone()
        }
    }

    /// `route` at a given time: a one-shot key's repeats and the key-ups that come in pairs are told apart by time
    /// (`KeyMapper::process_at`). A recorded key event is replayed with its own time (`key_recording`, G-89).
    pub fn route_at(&mut self, event: KeyEvent, now: Instant) -> Routing {
        let was_alt_held = self.physical_modifiers().alt;
        let is_down = event.is_down;
        let routing = self.route_decided(event, now);
        // Windows sees Alt alone when the key that came with it never reaches it (W-118): a modifier kept from Windows (the
        // Windows key sent as ⌘) counts too.
        match self.last_class {
            Some(Class::Modifier(Physical::LeftAlt | Physical::RightAlt)) if is_down && !was_alt_held => self.alt_chord_sent = false,
            Some(_) if is_down && routing.swallow && self.physical_modifiers().alt => self.alt_chord_sent = true,
            Some(_) | None => {}
        }
        routing
    }

    /// Whether a key was pressed with Alt and kept from Windows since Alt went down: Windows then takes the Alt for one pressed
    /// alone and opens the window's menu bar when it is let go of (`SC_KEYMENU`), which would eat the next key (W-118). The
    /// viewer does not let it open then.
    pub fn alt_chord_sent(&self) -> bool {
        self.alt_chord_sent
    }

    fn route_decided(&mut self, event: KeyEvent, now: Instant) -> Routing {
        // Only a Japanese keyboard has 変換, 無変換, ひらがな, ろ and ¥: when Windows reports another keyboard type (a PC with its own
        // US keyboard and an external Japanese one answers for the first), pressing one of them settles it, and 半角/全角
        // is then the input method key and not the grave accent.
        if self.detects_japanese_keyboard && shows_japanese_keyboard(&event) {
            self.mapper.layout_is_jis = true;
            self.evidence.store(true, Ordering::Relaxed);
        }
        let class = classify(&event, self.mapper.layout_is_jis);
        self.last_class = Some(class);
        if !matches!(class, Class::Modifier(_)) {
            if event.is_down {
                self.held_route_vks.insert(event.vk);
            } else {
                self.held_route_vks.remove(&event.vk);
            }
        }
        if class == Class::Unmapped {
            return Routing { events: Vec::new(), swallow: false };
        }
        if let Some(routing) = self.remap(&event, class, now) {
            return routing;
        }
        let held = self.physical_modifiers();
        if class == Class::CapsLock {
            if event.is_down {
                self.local_caps_lock = self.local_input_takes(class, held);
            } else if std::mem::take(&mut self.local_caps_lock) {
                return Routing { events: Vec::new(), swallow: false };
            }
        }
        if let Class::Modifier(key) = class {
            if event.is_down {
                self.physical.insert(key);
            } else {
                self.physical.remove(&key);
            }
        }
        // 半角/全角 is let go of with the press, since its release never reaches the server.
        if (event.is_down || matches!(class, Class::OneShot(_))) && self.local_input_takes(class, held) {
            return Routing { events: Vec::new(), swallow: false };
        }
        // A release (or an auto-repeat of a key already held on the server) keeps the initial press's routing.
        let keep_held_routing = !event.is_down || (matches!(class, Class::Key(_)) && self.mapper.holds(class));
        let disposition = if keep_held_routing && !matches!(class, Class::CapsLock | Class::OneShot(_)) {
            match class {
                _ if !self.mapper.holds(class) => Disposition::Local,
                Class::Modifier(Physical::LeftWin | Physical::RightWin) => Disposition::Forward,
                Class::Modifier(_) => Disposition::Both,
                _ => Disposition::Forward,
            }
        } else {
            self.policy.disposition(class, event.vk, held)
        };
        match disposition {
            Disposition::Local => Routing { events: Vec::new(), swallow: false },
            Disposition::Forward => Routing { events: self.mapper.process_at(&event, now), swallow: true },
            Disposition::Both => Routing { events: self.mapper.process_at(&event, now), swallow: false },
        }
    }

    /// The focus left the window, the connection dropped or the screen locked.
    pub fn release_all(&mut self) -> Vec<InputEvent> {
        self.physical.clear();
        self.local_caps_lock = false;
        self.held_reserved.clear();
        self.held_route_vks.clear();
        let mut events = self.remapper.release_all();
        events.extend(self.mapper.release_all());
        events
    }

    /// The key remapping rules for this server's platform, from now on (W-87). What is held stays as it was sent.
    pub fn set_remap_rules(&mut self, rules: &[KeyRemapRule]) {
        self.remapper.set_rules(rules);
    }

    /// Whether the press of a key without a rule goes to the server, as `route` decides after the remapping: not when this PC's
    /// input method takes it or when it is a local shortcut. A key the mapper holds already was sent.
    fn is_sent_to_server(&self, event: &KeyEvent, class: Class) -> bool {
        let held = self.physical_modifiers();
        if self.local_input_takes(class, held) {
            return false;
        }
        self.mapper.holds(class) || self.policy.disposition(class, event.vk, held) != Disposition::Local
    }

    /// Key remapping (W-87), right after the key is classified and before anyone decides who gets it (the local input
    /// method, the system's shortcuts): a key with a rule is sent as the rule's target, whatever it would have been. Only the
    /// keys the server's tables have (`Class::Key`) and the keys that are one press (`Class::OneShot`: 半角/全角, ひらがな,
    /// 英数 of a Japanese layout) are remapped; modifier keys and Caps Lock never are. A release of a one-press key is
    /// nothing, and a push soon after the last one is its repeat, as the mapper counts it.
    fn remap(&mut self, event: &KeyEvent, class: Class, now: Instant) -> Option<Routing> {
        let (key_code, kind) = match class {
            Class::Key(key_code) => (key_code, SourceKind::Held),
            Class::OneShot(key_code) if self.remapper.has_rule(key_code) => (key_code, SourceKind::Tap),
            _ => return None,
        };
        // Typing with this PC's input method: the keys that type are its own whatever the rules say.
        if self.local_input && is_typing_key(key_code) {
            return None;
        }
        let identity = remap_identity(event, class);
        // A key without a rule holds its own key on the server only when it is sent there: what goes to this PC's input
        // method or stays a local shortcut is not down on the server, so a rule's target must not count it (R2 of the review
        // of 2026-11-24).
        if kind == SourceKind::Held
            && event.is_down
            && !self.remapper.has_rule(key_code)
            && !self.remapper.is_tracking(identity)
            && !self.is_sent_to_server(event, class)
        {
            return None;
        }
        // The hook reports an auto-repeat as another press: a key that is down already is repeating.
        let (is_press, is_repeat) = match kind {
            SourceKind::Held => (event.is_down, event.is_down && self.remapper.is_tracking(identity)),
            SourceKind::Tap => match self.mapper.one_shot_press(event, class, key_code, now) {
                Some(is_repeat) => (true, is_repeat),
                None => (false, false),
            },
        };
        let result = self.remapper.apply(identity, key_code, kind, is_press, is_repeat, self.mapper.flags());
        match result {
            Remapped::Pass => None,
            Remapped::Suppress => Some(Routing { events: Vec::new(), swallow: true }),
            Remapped::Send(events) => Some(Routing { events, swallow: true }),
        }
    }
}

/// A key pressed while the key mapping screen asked for one (W-87 B4): its wire code and the modifiers held with it (the
/// bits of `key_remap::RULE_MODIFIERS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CapturedKey {
    pub key_code: u16,
    pub modifiers: u64,
}

/// What a key event of `KeyCapture` is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Captured {
    /// A key a rule may use, with the modifiers held.
    Key(CapturedKey),
    /// A key no rule may use: Caps Lock, or a key the Mac has no code for.
    Unmappable,
}

/// The keys of the keyboard while the key mapping screen waits for one. It turns the events of the keyboard hook into wire
/// codes the way `KeyRouter` does (`classify`, so a rule made here is the one that is looked up when the key is sent), and
/// follows the modifiers as the servers of the tab's platform see them (`ModifierScheme::for_server`): a Ctrl is a ⌘ for a
/// Mac server, and a Windows key a right ⌘ for a Windows server.
#[derive(Debug)]
pub struct KeyCapture {
    mapper: KeyMapper,
    /// Keys that are down: a held key repeats as presses, which are not new keys.
    held: BTreeSet<u16>,
    /// A key only a Japanese keyboard has settles the layout (see `KeyRouter`). Off for "Identify Keyboard", whose keys are no
    /// evidence about the keyboard they identify, and where the user chose a layout.
    detects_japanese_keyboard: bool,
    evidence: &'static AtomicBool,
}

impl KeyCapture {
    pub fn new(platform: ServerPlatform, mapping: MacModifierMapping, layout_is_jis: bool) -> Self {
        Self {
            mapper: KeyMapper::new(ModifierScheme::for_server(platform, mapping), layout_is_jis),
            held: BTreeSet::new(),
            detects_japanese_keyboard: true,
            evidence: &JAPANESE_KEYBOARD_SEEN,
        }
    }

    /// Whether a key only a Japanese keyboard has settles the layout (true by default).
    pub fn set_detects_japanese_keyboard(&mut self, detects: bool) {
        self.detects_japanese_keyboard = detects;
    }

    #[cfg(test)]
    fn with_evidence(mut self, evidence: &'static AtomicBool) -> Self {
        self.evidence = evidence;
        self
    }

    /// What the event means: `None` for what is not a key to take (a modifier key alone, a release, a repeat).
    pub fn feed(&mut self, event: KeyEvent) -> Option<Captured> {
        self.feed_at(event, Instant::now())
    }

    fn feed_at(&mut self, event: KeyEvent, now: Instant) -> Option<Captured> {
        // A key only a Japanese keyboard has settles what the keyboard is, as when keys are sent (`KeyRouter::route`).
        if self.detects_japanese_keyboard && shows_japanese_keyboard(&event) {
            self.mapper.layout_is_jis = true;
            self.evidence.store(true, Ordering::Relaxed);
        }
        match classify(&event, self.mapper.layout_is_jis) {
            Class::Modifier(_) => {
                self.mapper.process_at(&event, now);
                None
            }
            Class::CapsLock => event.is_down.then_some(Captured::Unmappable),
            Class::Unmapped => event.is_down.then_some(Captured::Unmappable),
            class @ Class::OneShot(key_code) => {
                // No release of its own: a push soon after the last is the repeat of a held key.
                if self.mapper.one_shot_press(&event, class, key_code, now) != Some(false) {
                    return None;
                }
                Some(Captured::Key(self.captured(key_code)))
            }
            Class::Key(key_code) => {
                if !event.is_down {
                    self.held.remove(&key_code);
                    return None;
                }
                if !self.held.insert(key_code) {
                    return None;
                }
                Some(Captured::Key(self.captured(key_code)))
            }
        }
    }

    fn captured(&self, key_code: u16) -> CapturedKey {
        CapturedKey { key_code, modifiers: self.mapper.flags() & crate::key_remap::RULE_MODIFIERS }
    }
}

#[cfg(test)]
mod tests;

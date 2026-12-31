//! What the keys drawn on the screen send (`DMInput/OnScreenKeyboardInput.swift`). They go through a [`HardwareKeyboard`] of
//! their own, so that the key mapping and the JIS keys are those of a hardware keyboard, and what they are says nothing about a
//! keyboard that is attached.
//!
//! A modifier works in both ways a finger may use it: held while another key is pressed (or for [`HOLD_TIME`]) it is down on
//! the remote machine as on a real keyboard; tapped by itself it applies to the next key and, tapped twice, stays down, like the
//! key palette's ([`Up::tapped`]). A tap by itself sends nothing: a lone ⌘ would open the Start menu of a Windows machine.

use std::collections::BTreeMap;
use std::time::Duration;

use dm_core::keymap::{flags, mac};
use dm_protocol::InputEvent;

use crate::gamepad_keys::PadModifier;
use crate::hardware_keys::{HardwareKeyboard, KeyInput};
use crate::key_remap::KeyRemapRule;
use crate::on_screen_keyboard_layout::{Key, Role};

/// A modifier held for this long is down on the remote machine even with no other key.
pub const HOLD_TIME: Duration = Duration::from_millis(350);

const CAPS_LOCK_USAGE: i32 = 0x39;

/// The Linux scan code of a key by its HID usage (`hid_keyboard[]` in the kernel), for the keys the layouts have.
pub fn scan_code_for_hid_usage(usage: i32) -> Option<i32> {
    /// From a (0x04) to z.
    const LETTERS: [i32; 26] = [30, 48, 46, 32, 18, 33, 34, 35, 23, 36, 37, 38, 50, 49, 24, 25, 16, 19, 31, 20, 22, 47, 17, 45, 21, 44];
    Some(match usage {
        0x04..=0x1D => LETTERS[(usage - 0x04) as usize],
        // 1 … 9, 0.
        0x1E..=0x27 => usage - 0x1E + 2,
        0x28 => 28,  // Return
        0x29 => 1,   // Escape
        0x2A => 14,  // Backspace
        0x2B => 15,  // Tab
        0x2C => 57,  // Space
        0x2D => 12,  // -
        0x2E => 13,  // =
        0x2F => 26,  // [
        0x30 => 27,  // ]
        0x31 => 43,  // \
        0x33 => 39,  // ;
        0x34 => 40,  // '
        0x35 => 41,  // `
        0x36 => 51,  // ,
        0x37 => 52,  // .
        0x38 => 53,  // /
        0x39 => 58,  // Caps Lock
        0x3A..=0x43 => usage - 0x3A + 59, // F1 … F10
        0x44 => 87,  // F11
        0x45 => 88,  // F12
        0x4A => 102, // Home
        0x4B => 104, // Page Up
        0x4C => 111, // Delete (forward)
        0x4D => 107, // End
        0x4E => 109, // Page Down
        0x4F => 106, // →
        0x50 => 105, // ←
        0x51 => 108, // ↓
        0x52 => 103, // ↑
        0x64 => 86,  // the ISO key
        0x87 => 89,  // ろ
        0x88 => 93,  // カタカナひらがな
        0x89 => 124, // ¥
        0x8A => 92,  // 変換
        0x8B => 94,  // 無変換
        0x90 => 122, // かな
        0x91 => 123, // 英数
        0xE0 => 29,  // left Control
        0xE1 => 42,  // left Shift
        0xE2 => 56,  // left Option
        0xE3 => 125, // left ⌘
        0xE4 => 97,  // right Control
        0xE5 => 54,  // right Shift
        0xE6 => 100, // right Option
        0xE7 => 126, // right ⌘
        _ => return None,
    })
}

/// The `KeyEvent.META_*` bits of modifiers (`modifier_flags_from_meta_state` the other way).
pub fn meta_state(modifiers: u64) -> i32 {
    [(flags::SHIFT, 0x1), (flags::OPTION, 0x2), (flags::CONTROL, 0x1000), (flags::COMMAND, 0x1_0000), (flags::CAPS_LOCK, 0x10_0000)]
        .into_iter()
        .filter(|(flag, _)| modifiers & flag != 0)
        .fold(0, |sum, (_, bit)| sum | bit)
}

#[derive(Clone, Copy, Debug)]
struct HeldModifier {
    modifier: PadModifier,
    /// Down on the remote machine: the usage it was sent as. The left and the right key of a pair held together are one key
    /// there, which goes up with the last of them.
    sent_usage: Option<i32>,
    /// Applied to something (a click), so letting it go is not a tap.
    is_used: bool,
}

/// What a key that went up sends, and the modifier it was when that was a tap by itself (it applies to the next key).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Up {
    pub events: Vec<InputEvent>,
    pub tapped: Option<PadModifier>,
}

// parity: P-on-screen-keyboard-input
#[derive(Debug, Default)]
pub struct OnScreenKeyboardInput {
    keyboard: HardwareKeyboard,
    /// The keyboard drawn is a Japanese one: the key left of 1 is 半角/全角.
    is_jis: bool,
    /// The modifiers under a finger, by usage.
    held: BTreeMap<i32, HeldModifier>,
    is_caps_lock_on: bool,
    /// The key that repeats while it is held, and what the key palette added to its press.
    repeating: Option<(i32, u64)>,
}

impl OnScreenKeyboardInput {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_is_jis(&mut self, is_jis: bool) {
        self.is_jis = is_jis;
    }

    pub fn set_remap_rules(&mut self, rules: &[KeyRemapRule]) {
        self.keyboard.set_remap_rules(rules);
    }

    /// Caps Lock as this keyboard left it; it stays on in the remote machine whichever window has the keys.
    pub fn is_caps_lock_on(&self) -> bool {
        self.is_caps_lock_on
    }

    /// Whether a finger is on a modifier.
    pub fn is_holding_modifier(&self) -> bool {
        !self.held.is_empty()
    }

    /// Whether a key is held that repeats: [`repeat_tick`](Self::repeat_tick) is to be called.
    pub fn is_repeating(&self) -> bool {
        self.repeating.is_some()
    }

    /// Everything the server knows to be down, as event flags.
    fn engaged_flags(&self) -> u64 {
        let caps_lock = if self.is_caps_lock_on { flags::CAPS_LOCK } else { 0 };
        self.held.values().filter(|held| held.sent_usage.is_some()).fold(caps_lock, |sum, held| sum | held.modifier.mask())
    }

    fn send(&mut self, usage: i32, is_down: bool, is_repeat: bool, palette: impl FnOnce() -> u64) -> Vec<InputEvent> {
        let Some(scan_code) = scan_code_for_hid_usage(usage) else { return Vec::new() };
        let input = KeyInput { scan_code, key_code: 0, meta_state: meta_state(self.engaged_flags()), is_down, is_repeat };
        self.keyboard.handle_with(input, self.is_jis, |_| palette()).unwrap_or_default()
    }

    /// A key went down. `usage` is the key's, or its `function_usage` while fn is on. `palette_modifiers` gives the modifiers the
    /// key palette holds for a key that is sent now (those that apply once are spent with it).
    pub fn down(&mut self, key: &Key, usage: i32, palette_modifiers: impl FnOnce() -> u64) -> Vec<InputEvent> {
        if let Role::Modifier(modifier) = key.role {
            self.held.insert(usage, HeldModifier { modifier, sent_usage: None, is_used: false });
            return Vec::new();
        }
        let mut events = self.engage_held_modifiers();
        match key.role {
            Role::CapsLock => {
                self.is_caps_lock_on = !self.is_caps_lock_on;
                events.extend(self.send(usage, true, false, || 0));
            }
            Role::WindowsKey => {
                events.extend(self.send(usage, true, false, || 0));
                // Down at once, since a tap means something too, and then held as a modifier.
                self.held.insert(usage, HeldModifier { modifier: PadModifier::Command, sent_usage: Some(usage), is_used: false });
            }
            _ => {
                let mut palette = 0;
                let sent = self.send(usage, true, false, || {
                    palette = palette_modifiers();
                    palette
                });
                // 半角/全角 is one toggle per press, and a rule that sends more than a key press does it once.
                if let [InputEvent::Key { key_code, is_down: true, .. }] = sent[..]
                    && key_code != mac::INPUT_METHOD_TOGGLE
                {
                    self.repeating = Some((usage, palette));
                }
                events.extend(sent);
            }
        }
        events
    }

    /// A key went up; `is_cancelled` when the system took the touch, which is not a tap. `locked_modifiers` are those the key
    /// palette holds down.
    pub fn up(&mut self, usage: i32, is_cancelled: bool, locked_modifiers: u64) -> Up {
        let Some(held) = self.held.remove(&usage) else {
            if self.repeating.is_some_and(|(repeating, _)| repeating == usage) {
                self.repeating = None;
            }
            // Let go of before the finger was lifted (`release_all`): a release would be sent as a press of its own.
            if (0xE0..=0xE7).contains(&usage) {
                return Up::default();
            }
            // Caps Lock changed with its press.
            let events = if usage == CAPS_LOCK_USAGE { Vec::new() } else { self.send(usage, false, false, || locked_modifiers) };
            return Up { events, tapped: None };
        };
        if let Some(sent_usage) = held.sent_usage {
            if self.held.values().any(|other| other.sent_usage == Some(sent_usage)) {
                return Up::default();
            }
            return Up { events: self.send(sent_usage, false, false, || 0), tapped: None };
        }
        Up { events: Vec::new(), tapped: (!held.is_used && !is_cancelled).then_some(held.modifier) }
    }

    /// The modifiers under a finger go down on the remote machine: another key was pressed, or they were held for [`HOLD_TIME`].
    pub fn engage_held_modifiers(&mut self) -> Vec<InputEvent> {
        let mut events = Vec::new();
        let waiting: Vec<(i32, PadModifier)> =
            self.held.iter().filter(|(_, held)| held.sent_usage.is_none()).map(|(&usage, held)| (usage, held.modifier)).collect();
        for (usage, modifier) in waiting {
            let other = self.held.values().find(|other| other.modifier == modifier && other.sent_usage.is_some()).and_then(|other| other.sent_usage);
            if other.is_none() {
                events.extend(self.send(usage, true, false, || 0));
            }
            if let Some(held) = self.held.get_mut(&usage) {
                held.sent_usage = Some(other.unwrap_or(usage));
            }
        }
        events
    }

    /// One repeat of the key that repeats; nothing, and no more of them, when a ⌃⌥⌘ chord began meanwhile.
    pub fn repeat_tick(&mut self) -> Vec<InputEvent> {
        let Some((usage, palette)) = self.repeating else { return Vec::new() };
        let reserved = flags::CONTROL | flags::OPTION | flags::COMMAND;
        if self.engaged_flags() & reserved == reserved {
            self.repeating = None;
            return Vec::new();
        }
        self.send(usage, true, true, || palette)
    }

    /// The modifiers under a finger, for a click or a scroll of the trackpad.
    pub fn modifiers_for_pointer(&mut self) -> u64 {
        self.held.values_mut().fold(0, |sum, held| {
            held.is_used = true;
            sum | held.modifier.mask()
        })
    }

    /// Everything held is let go (the window that has the keys changes, the keyboard goes).
    pub fn release_all(&mut self) -> Vec<InputEvent> {
        self.repeating = None;
        let mut events = self.keyboard.release_keys();
        self.held.retain(|_, held| held.sent_usage.is_some());
        let usages: Vec<i32> = self.held.keys().copied().collect();
        for usage in usages {
            events.extend(self.up(usage, true, 0).events);
        }
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hardware_keys::mac_key_code_for_scan_code;
    use crate::key_remap::KeyRemapSet;
    use crate::on_screen_keyboard_layout::{Kind, OnScreenKeyboardLayout, Style};
    use dm_protocol::ServerPlatform;
    use serde_json::{json, Value};

    #[test]
    fn every_key_is_sent_as_the_code_swift_sends() {
        let table: Value =
            serde_json::from_str(include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/input/on-screen-keyboard-layout.json")).unwrap();
        for (name, keys) in table["layouts"].as_object().unwrap() {
            for key in keys.as_array().unwrap() {
                for (usage, code) in [("usage", "keyCode"), ("functionUsage", "functionKeyCode")] {
                    let Some(usage) = key[usage].as_i64().filter(|&usage| usage != 0) else { continue };
                    let sent = scan_code_for_hid_usage(usage as i32).and_then(mac_key_code_for_scan_code);
                    assert_eq!(sent.map(i64::from), key[code].as_i64(), "{name} {usage:#x}");
                }
            }
        }
    }

    /// An event in the fixture's short form: what it is, the key code and the modifiers.
    fn short(event: &InputEvent) -> Value {
        match event {
            InputEvent::FlagsChanged { key_code, modifiers } => json!(["flags", key_code, modifiers]),
            InputEvent::Key { key_code, is_down, is_repeat, modifiers } => {
                json!([if !is_down { "up" } else if *is_repeat { "repeat" } else { "down" }, key_code, modifiers])
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn every_scenario_of_the_shared_fixture() {
        let fixture: Value =
            serde_json::from_str(include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/input/on-screen-keyboard-input.json")).unwrap();
        for scenario in fixture["scenarios"].as_array().unwrap() {
            let name = scenario["name"].as_str().unwrap();
            let kind = Kind::new(serde_json::from_value(scenario["kind"].clone()).unwrap(), None, false);
            let style: Style = serde_json::from_value(scenario["style"].clone()).unwrap();
            let layout = OnScreenKeyboardLayout::new(kind, style, scenario["isWindowsServer"].as_bool().unwrap());
            let mut input = OnScreenKeyboardInput::new();
            input.set_is_jis(kind == Kind::Jis);
            if let Some(rules) = scenario.get("rules") {
                input.set_remap_rules(KeyRemapSet::from_json(&json!({ "macServer": rules }).to_string()).rules(ServerPlatform::MacOs));
            }
            for (index, step) in scenario["steps"].as_array().unwrap().iter().enumerate() {
                let usage = step["usage"].as_i64().unwrap_or(0) as i32;
                let palette = step["palette"].as_u64().unwrap_or(0);
                let mut tapped = None;
                let events = match step["do"].as_str().unwrap() {
                    "down" => {
                        let key = layout.keys.iter().find(|key| key.usage == usage || key.function_usage == Some(usage)).unwrap();
                        input.down(key, usage, || palette)
                    }
                    "up" | "cancel" => {
                        let up = input.up(usage, step["do"] == "cancel", palette);
                        tapped = up.tapped;
                        up.events
                    }
                    "hold" => input.engage_held_modifiers(),
                    "repeat" => input.repeat_tick(),
                    "releaseAll" => input.release_all(),
                    "pointer" => {
                        assert_eq!(input.modifiers_for_pointer(), step["modifiers"].as_u64().unwrap(), "{name} {index}");
                        Vec::new()
                    }
                    other => panic!("{other}"),
                };
                let events: Vec<Value> = events.iter().map(short).collect();
                assert_eq!(Value::from(events), step.get("events").cloned().unwrap_or(json!([])), "{name} {index}");
                assert_eq!(tapped.map(|modifier| modifier.english_name().to_lowercase()).as_deref(), step["tapped"].as_str(), "{name} {index}");
                if let Some(repeats) = step["repeats"].as_bool() {
                    assert_eq!(input.is_repeating(), repeats, "{name} {index}");
                }
                if let Some(is_on) = step["capsLock"].as_bool() {
                    assert_eq!(input.is_caps_lock_on(), is_on, "{name} {index}");
                }
            }
        }
    }
}

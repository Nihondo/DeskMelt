//! The keyboard drawn below the window (A-75): five rows of keys, [`UNITS_WIDE`] key widths wide, each with the HID usage a
//! hardware keyboard would report. The table is Swift's (`DMInput/OnScreenKeyboardLayout.swift`): its tests write
//! `Packages/DeskMeltKit/Tests/Fixtures/input/on-screen-keyboard-layout.json`, which this reads; there is no second copy here.

use std::collections::HashMap;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::gamepad_keys::PadModifier;
use crate::keyboard_diagram::Rect;
use crate::keys::KeyboardLayout;

pub const UNITS_WIDE: f64 = 15.0;
pub const ROW_COUNT: usize = 5;
pub const FUNCTION_KEY_USAGE: i32 = 0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Character,
    /// Return, Tab, the arrows and the like.
    Special,
    Modifier(PadModifier),
    /// The Windows key of a Windows server, which is a key of its own there: tapped, it opens the Start menu.
    WindowsKey,
    /// Changes its state with each press.
    CapsLock,
    /// fn, which stays on this device.
    Function,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Key {
    /// The HID usage, unique in a layout (0 for fn).
    pub usage: i32,
    pub role: Role,
    /// What the cap shows, and with Shift when that is another character.
    pub label: String,
    pub shifted_label: Option<String>,
    /// The usage and the label while fn is on.
    pub function_usage: Option<i32>,
    pub function_label: Option<String>,
    /// In key widths and rows; two overlapping ones for the Return key of a JIS or ISO keyboard.
    pub rects: Vec<Rect>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Jis,
    Ansi,
    Iso,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Jis, Kind::Ansi, Kind::Iso];

    fn name(self) -> &'static str {
        match self {
            Kind::Jis => "jis",
            Kind::Ansi => "ansi",
            Kind::Iso => "iso",
        }
    }

    /// The Mac keyboard type that gives these positions their characters.
    pub fn keyboard_type(self) -> u32 {
        match self {
            Kind::Ansi => 40,
            Kind::Iso => 41,
            Kind::Jis => 42,
        }
    }

    /// The one to draw: the keyboard layout setting, else what "Identify Keyboard" found, else by the device's language.
    pub fn new(setting: KeyboardLayout, identified: Option<u32>, is_japanese: bool) -> Self {
        match setting {
            KeyboardLayout::Jis => Kind::Jis,
            KeyboardLayout::Ansi => Kind::Ansi,
            KeyboardLayout::Iso => Kind::Iso,
            KeyboardLayout::Automatic => Kind::ALL
                .into_iter()
                .find(|kind| Some(kind.keyboard_type()) == identified)
                .unwrap_or(if is_japanese { Kind::Jis } else { Kind::Ansi }),
        }
    }
}

/// Whose keyboard it is: which keys there are beside the space bar, left of A and left of 1, and what is printed on them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Style {
    #[default]
    Mac,
    Windows,
}

impl Style {
    pub const ALL: [Style; 2] = [Style::Mac, Style::Windows];

    fn name(self) -> &'static str {
        match self {
            Style::Mac => "mac",
            Style::Windows => "windows",
        }
    }
}

// parity: P-on-screen-keyboard-layout
#[derive(Clone, Debug, PartialEq)]
pub struct OnScreenKeyboardLayout {
    pub kind: Kind,
    pub style: Style,
    pub keys: Vec<Key>,
}

const TABLE: &str = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/input/on-screen-keyboard-layout.json");

fn role(name: &str) -> Role {
    match name {
        "special" => Role::Special,
        "windowsKey" => Role::WindowsKey,
        "capsLock" => Role::CapsLock,
        "function" => Role::Function,
        "control" => Role::Modifier(PadModifier::Control),
        "option" => Role::Modifier(PadModifier::Option),
        "shift" => Role::Modifier(PadModifier::Shift),
        "command" => Role::Modifier(PadModifier::Command),
        _ => Role::Character,
    }
}

fn key(value: &Value) -> Key {
    let text = |name: &str| value[name].as_str().map(str::to_string);
    let rects = value["rects"].as_array().expect("rects").iter().map(|rect| {
        let side = |index: usize| rect[index].as_f64().expect("rect");
        Rect { x: side(0), y: side(1), width: side(2), height: side(3) }
    });
    Key {
        usage: value["usage"].as_i64().expect("usage") as i32,
        role: role(value["role"].as_str().expect("role")),
        label: text("label").expect("label"),
        shifted_label: text("shiftedLabel"),
        function_usage: value["functionUsage"].as_i64().map(|usage| usage as i32),
        function_label: text("functionLabel"),
        rects: rects.collect(),
    }
}

fn table_name(kind: Kind, style: Style, is_windows_server: bool) -> String {
    format!("{}-{}-{}", kind.name(), style.name(), if is_windows_server { "windowsServer" } else { "macServer" })
}

fn tables() -> &'static HashMap<String, Vec<Key>> {
    static TABLES: OnceLock<HashMap<String, Vec<Key>>> = OnceLock::new();
    TABLES.get_or_init(|| {
        let root: Value = serde_json::from_str(TABLE).expect("on-screen-keyboard-layout.json");
        let layouts = root["layouts"].as_object().expect("layouts");
        layouts.iter().map(|(name, keys)| (name.clone(), keys.as_array().expect("keys").iter().map(key).collect())).collect()
    })
}

impl OnScreenKeyboardLayout {
    /// `is_windows_server` says what types there: the key that only an ISO keyboard has is § on a Mac and \ on Windows, and the
    /// Windows key is ⌘ on a Mac.
    pub fn new(kind: Kind, style: Style, is_windows_server: bool) -> Self {
        Self { kind, style, keys: tables()[&table_name(kind, style, is_windows_server)].clone() }
    }

    /// The key at a point (key widths and rows): the one under it, else the nearest, so that the gaps between the keys and the
    /// edges press something. `None` outside the keyboard by more than half a key.
    pub fn key_at(&self, x: f64, y: f64) -> Option<&Key> {
        let distance = |key: &Key| {
            let to_rect = |rect: &Rect| {
                let dx = (rect.x - x).max(0.0).max(x - (rect.x + rect.width));
                let dy = (rect.y - y).max(0.0).max(y - (rect.y + rect.height));
                dx.hypot(dy)
            };
            key.rects.iter().map(to_rect).fold(f64::INFINITY, f64::min)
        };
        // The first of equally near keys, as Swift's `min(by:)`.
        let mut nearest: Option<(&Key, f64)> = None;
        for key in &self.keys {
            let distance = distance(key);
            if nearest.is_none_or(|(_, least)| distance < least) {
                nearest = Some((key, distance));
            }
        }
        nearest.filter(|(_, distance)| *distance <= 0.5).map(|(key, _)| key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Value {
        serde_json::from_str(TABLE).unwrap()
    }

    #[test]
    fn every_layout_is_in_the_table_and_every_role_is_known() {
        let layouts = fixture()["layouts"].as_object().unwrap().clone();
        assert_eq!(layouts.len(), Kind::ALL.len() * Style::ALL.len() * 2);
        for keys in layouts.values() {
            for value in keys.as_array().unwrap() {
                let name = value["role"].as_str().unwrap();
                assert!(name == "character" || role(name) != Role::Character, "{name}");
            }
        }
        for kind in Kind::ALL {
            for style in Style::ALL {
                for is_windows_server in [false, true] {
                    assert!(OnScreenKeyboardLayout::new(kind, style, is_windows_server).keys.len() > 50);
                }
            }
        }
    }

    #[test]
    fn touches_press_the_keys_that_swift_finds() {
        for case in fixture()["touches"].as_array().unwrap() {
            let keys = OnScreenKeyboardLayout { kind: Kind::Jis, style: Style::Mac, keys: tables()[case["layout"].as_str().unwrap()].clone() };
            let found = keys.key_at(case["x"].as_f64().unwrap(), case["y"].as_f64().unwrap()).map(|key| i64::from(key.usage));
            assert_eq!(found, case["usage"].as_i64(), "{case}");
        }
    }

    #[test]
    fn the_layout_follows_the_setting_then_the_language() {
        for case in fixture()["kinds"].as_array().unwrap() {
            let setting: KeyboardLayout = serde_json::from_value(case["setting"].clone()).unwrap();
            let kind = Kind::new(setting, case["identified"].as_u64().map(|value| value as u32), case["isJapanese"].as_bool().unwrap());
            assert_eq!(kind.name(), case["kind"].as_str().unwrap(), "{case}");
        }
    }
}

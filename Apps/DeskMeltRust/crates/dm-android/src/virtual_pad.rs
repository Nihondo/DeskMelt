//! The on-screen game pad for Kotlin (A-38, A-58): the layout, the touch-to-press logic and the fingers' tracking are
//! `dm_client_core::virtual_gamepad` and `virtual_gamepad_touches`; this turns them into what the app draws (elements with
//! their frames) and what it hands to the session (Android's own `KeyEvent.KEYCODE_BUTTON_*` and `KEYCODE_DPAD_*` codes, the
//! triggers as pressed or not, and the sticks). [`values`] makes the pad's values of it, without the dead zone of a real
//! controller: the sticks' own is applied once, in the layout (G-85).

use std::sync::{Arc, Mutex};

use dm_client_core::gamepad_channel::GamepadValues;
use dm_client_core::virtual_gamepad::{self as layout, Control, Group};
use dm_client_core::virtual_gamepad_touches::VirtualGamepadTouches;
use dm_protocol::gamepad::buttons;

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum VirtualPadKind {
    Button,
    LeftTrigger,
    RightTrigger,
    /// The whole D-pad (the direction is where it is touched).
    Dpad,
    LeftStick,
    RightStick,
}

/// One control of a group, in the group's units with its origin at the top left.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct VirtualPadElement {
    pub label: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub is_round: bool,
    pub kind: VirtualPadKind,
    /// The `KeyEvent.KEYCODE_BUTTON_*` of a button; 0 for the others.
    pub key_code: i32,
}

/// What the touches of a group press: the key codes held, whether each trigger is, and the sticks (-1…1 each axis, up and
/// right positive, the stick's dead zone already applied).
#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct VirtualPadPress {
    pub key_codes: Vec<i32>,
    pub left_trigger: bool,
    pub right_trigger: bool,
    pub left_stick_x: f64,
    pub left_stick_y: f64,
    pub right_stick_x: f64,
    pub right_stick_y: f64,
}

/// `(buttons bit, KeyEvent code)`: the controller's buttons as Android names them.
const KEY_CODES: [(u32, i32); 14] = [
    (buttons::A, 96),
    (buttons::B, 97),
    (buttons::X, 99),
    (buttons::Y, 100),
    (buttons::LEFT_SHOULDER, 102),
    (buttons::RIGHT_SHOULDER, 103),
    (buttons::START, 108),
    (buttons::BACK, 109),
    (buttons::LEFT_STICK, 106),
    (buttons::RIGHT_STICK, 107),
    (buttons::DPAD_UP, 19),
    (buttons::DPAD_DOWN, 20),
    (buttons::DPAD_LEFT, 21),
    (buttons::DPAD_RIGHT, 22),
];

fn key_codes_of(bits: u32) -> Vec<i32> {
    KEY_CODES.iter().filter(|(bit, _)| bits & bit != 0).map(|&(_, code)| code).collect()
}

fn bits_of(codes: &[i32]) -> u32 {
    KEY_CODES.iter().filter(|(_, code)| codes.contains(code)).fold(0, |bits, (bit, _)| bits | bit)
}

fn group_of(is_left: bool) -> Group {
    if is_left { Group::Left } else { Group::Right }
}

/// How wide a group is when its D-pad is `unit` across.
#[uniffi::export]
pub fn virtual_pad_width(unit: f64) -> f64 {
    layout::width(unit)
}

/// How high a group is when its D-pad is `unit` across.
#[uniffi::export]
pub fn virtual_pad_height(unit: f64) -> f64 {
    layout::height(unit)
}

/// The share of a D-pad's side a stick's square takes and the room between controls: what the app needs to fit the groups.
#[uniffi::export]
pub fn virtual_pad_stick_scale() -> f64 {
    layout::STICK_SCALE
}

#[uniffi::export]
pub fn virtual_pad_gap() -> f64 {
    layout::GAP
}

/// The controls of a group, in drawing order.
#[uniffi::export]
pub fn virtual_pad_elements(is_left: bool, unit: f64) -> Vec<VirtualPadElement> {
    layout::elements(group_of(is_left), unit)
        .into_iter()
        .map(|element| {
            let (kind, key_code) = match element.control {
                Control::Button(bit) => (VirtualPadKind::Button, key_codes_of(bit).first().copied().unwrap_or(0)),
                Control::LeftTrigger => (VirtualPadKind::LeftTrigger, 0),
                Control::RightTrigger => (VirtualPadKind::RightTrigger, 0),
                Control::Dpad => (VirtualPadKind::Dpad, 0),
                Control::LeftStick => (VirtualPadKind::LeftStick, 0),
                Control::RightStick => (VirtualPadKind::RightStick, 0),
            };
            VirtualPadElement {
                label: element.label.to_string(),
                x: element.frame.x,
                y: element.frame.y,
                width: element.frame.width,
                height: element.frame.height,
                is_round: element.is_round,
                kind,
                key_code,
            }
        })
        .collect()
}

/// The fingers on one group (`VirtualGamepadTouches`): Kotlin tells it each pointer's down, move and up by the pointer's id,
/// with the event's time in seconds (`uptimeMillis / 1000`; a double tap on a stick presses it in, G-86).
#[derive(uniffi::Object)]
pub struct VirtualPadTouches {
    state: Mutex<VirtualGamepadTouches>,
}

#[uniffi::export]
impl VirtualPadTouches {
    #[uniffi::constructor]
    pub fn new(is_left: bool, unit: f64) -> Arc<Self> {
        Arc::new(Self { state: Mutex::new(VirtualGamepadTouches::new(group_of(is_left), unit)) })
    }

    /// A finger came down at (`x`, `y`), in the group's units, at `time`.
    pub fn began(&self, id: u64, x: f64, y: f64, time: f64) {
        if let Ok(mut state) = self.state.lock() {
            state.began(id, (x, y), time);
        }
    }

    pub fn moved(&self, id: u64, x: f64, y: f64, time: f64) {
        if let Ok(mut state) = self.state.lock() {
            state.moved(id, (x, y), time);
        }
    }

    /// A finger lifted at `time`, or its touch was cancelled (`None`, never a tap).
    pub fn ended(&self, id: u64, time: Option<f64>) {
        if let Ok(mut state) = self.state.lock() {
            state.ended(id, time);
        }
    }

    pub fn reset(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.reset();
        }
    }

    /// What the group's fingers press now.
    pub fn press(&self) -> VirtualPadPress {
        let press = self.state.lock().map(|state| state.press()).unwrap_or_default();
        VirtualPadPress {
            key_codes: key_codes_of(press.buttons),
            left_trigger: press.is_left_trigger,
            right_trigger: press.is_right_trigger,
            left_stick_x: press.left_stick.0,
            left_stick_y: press.left_stick.1,
            right_stick_x: press.right_stick.0,
            right_stick_y: press.right_stick.1,
        }
    }
}

/// The pad's values of what a group presses: the buttons' bits, a trigger all the way or not at all, the sticks in XInput's
/// units as they are (no dead zone of a real controller on top of the stick's own).
pub fn values(press: &VirtualPadPress) -> GamepadValues {
    let axis = |value: f64| if value.is_finite() { (value.clamp(-1.0, 1.0) * 32767.0).round() as i16 } else { 0 };
    GamepadValues {
        buttons: bits_of(&press.key_codes),
        left_trigger: if press.left_trigger { u16::MAX } else { 0 },
        right_trigger: if press.right_trigger { u16::MAX } else { 0 },
        left_stick_x: axis(press.left_stick_x),
        left_stick_y: axis(press.left_stick_y),
        right_stick_x: axis(press.right_stick_x),
        right_stick_y: axis(press.right_stick_y),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_buttons_are_android_key_codes_and_the_dpad_gives_its_directions() {
        let elements = virtual_pad_elements(false, 160.0);
        let a = elements.iter().find(|element| element.label == "A").unwrap();
        assert_eq!((a.kind, a.key_code), (VirtualPadKind::Button, 96));
        let touches = VirtualPadTouches::new(false, 160.0);
        touches.began(1, a.x + a.width / 2.0, a.y + a.height / 2.0, 0.0);
        assert_eq!(touches.press().key_codes, [96]);
        let dpad = virtual_pad_elements(true, 160.0).into_iter().find(|element| element.kind == VirtualPadKind::Dpad).unwrap();
        let left = VirtualPadTouches::new(true, 160.0);
        left.began(7, dpad.x + dpad.width * 0.75, dpad.y + dpad.height * 0.3, 0.0);
        let mut codes = left.press().key_codes;
        codes.sort();
        assert_eq!(codes, [19, 22]);
        left.began(8, 10.0, 10.0, 0.1);
        assert!(left.press().left_trigger);
        assert_eq!(virtual_pad_height(160.0), 210.0);
        assert_eq!(virtual_pad_width(160.0), 160.0 + 10.0 + 112.0);
    }

    #[test]
    fn a_stick_follows_its_finger_and_comes_back() {
        let stick = virtual_pad_elements(true, 160.0).into_iter().find(|element| element.kind == VirtualPadKind::LeftStick).unwrap();
        let (x, y) = (stick.x + stick.width / 2.0, stick.y + stick.height / 2.0);
        let touches = VirtualPadTouches::new(true, 160.0);
        touches.began(3, x, y, 0.0);
        touches.moved(3, x, y - stick.height * 4.0, 0.1);
        let press = touches.press();
        assert!((press.left_stick_y - 1.0).abs() < 1e-9 && press.left_stick_x.abs() < 1e-9, "up, and kept inside the circle");
        touches.ended(3, Some(0.5));
        assert_eq!(touches.press(), VirtualPadPress::default());
    }

    #[test]
    fn the_stick_buttons_are_thumb_key_codes() {
        let l3 = virtual_pad_elements(true, 160.0).into_iter().find(|element| element.label == "L3").unwrap();
        assert_eq!((l3.kind, l3.key_code), (VirtualPadKind::Button, 106));
        let stick = virtual_pad_elements(false, 160.0).into_iter().find(|element| element.kind == VirtualPadKind::RightStick).unwrap();
        let (x, y) = (stick.x + stick.width / 2.0, stick.y + stick.height / 2.0);
        let touches = VirtualPadTouches::new(false, 160.0);
        touches.began(1, x, y, 10.0);
        touches.ended(1, Some(10.1));
        touches.began(2, x, y, 10.2);
        let press = touches.press();
        assert_eq!(press.key_codes, [107], "a double tap holds R3");
        assert_eq!(values(&press).buttons, buttons::RIGHT_STICK);
    }

    #[test]
    fn the_values_carry_the_stick_as_it_is() {
        let press = VirtualPadPress { key_codes: vec![96, 19], right_trigger: true, left_stick_x: 0.05, right_stick_y: -1.0, ..Default::default() };
        let values = values(&press);
        assert_eq!(values.buttons, buttons::A | buttons::DPAD_UP);
        assert_eq!((values.left_trigger, values.right_trigger), (0, u16::MAX));
        assert_eq!(values.left_stick_x, 1638, "a small push is not dead-zoned again");
        assert_eq!(values.right_stick_y, -32767);
    }
}

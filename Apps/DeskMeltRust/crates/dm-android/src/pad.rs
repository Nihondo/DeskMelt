//! A game controller on Android, for a server with a virtual controller (A-01, Phase 3).
//!
//! [`AndroidPad`] is what Kotlin reads from `KeyEvent`s and `MotionEvent`s; [`AndroidPad::to_values`] turns it into the
//! units of `GamepadPacket` (a radial dead zone, Android's down-positive Y turned up-positive as XInput has it, the
//! D-pad from the hat axes or the keys). [`merged_values`] puts several controllers together after each one went through
//! its dead zone, as the iPad and the Windows client do (A-57). [`PadPump`] sends the values through `dm_client_core::gamepad_channel` and runs
//! the little timer that channel asks for.


use dm_client_core::gamepad_channel::GamepadValues;
use dm_client_core::gamepad_merge::merged;
use crate::virtual_pad::{self, VirtualPadPress};
use dm_client_core::gamepad_pump::filter_stick;
pub use dm_client_core::gamepad_pump::PadPump;
use dm_client_core::gamepad_keys::{GamepadKeyMapper, GamepadProfile};
use dm_protocol::{InputEvent, NormalizedPoint};
use dm_protocol::gamepad::buttons;

/// What the controller holds, as Android reports it: the `KeyEvent.KEYCODE_BUTTON_*` and `KEYCODE_DPAD_*` codes of the
/// keys that are down, and the axes (`MotionEvent.AXIS_*`: X, Y the left stick; Z, RZ the right stick; HAT_X, HAT_Y the
/// D-pad; BRAKE, GAS the left and right trigger). Sticks and the hat are -1…1, triggers 0…1.
#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct AndroidPad {
    pub pressed_keys: Vec<i32>,
    pub left_x: f32,
    pub left_y: f32,
    pub right_x: f32,
    pub right_y: f32,
    pub hat_x: f32,
    pub hat_y: f32,
    pub left_trigger: f32,
    pub right_trigger: f32,
}

/// Inside this (of the stick's full travel) a stick counts as centred: the Retroid reports `flat` 0, so a worn stick
/// would otherwise drift.
const STICK_DEAD_ZONE: f32 = 0.12;
/// A trigger below this is released.
const TRIGGER_DEAD_ZONE: f32 = 0.04;
/// A direction on the hat or D-pad counts from this far.
const HAT_THRESHOLD: f32 = 0.5;

// `KeyEvent.KEYCODE_*`.
const KEYCODE_DPAD_UP: i32 = 19;
const KEYCODE_DPAD_DOWN: i32 = 20;
const KEYCODE_DPAD_LEFT: i32 = 21;
const KEYCODE_DPAD_RIGHT: i32 = 22;
const KEYCODE_BUTTON_A: i32 = 96;
const KEYCODE_BUTTON_B: i32 = 97;
const KEYCODE_BUTTON_X: i32 = 99;
const KEYCODE_BUTTON_Y: i32 = 100;
const KEYCODE_BUTTON_L1: i32 = 102;
const KEYCODE_BUTTON_R1: i32 = 103;
const KEYCODE_BUTTON_L2: i32 = 104;
const KEYCODE_BUTTON_R2: i32 = 105;
const KEYCODE_BUTTON_THUMBL: i32 = 106;
const KEYCODE_BUTTON_THUMBR: i32 = 107;
const KEYCODE_BUTTON_START: i32 = 108;
const KEYCODE_BUTTON_SELECT: i32 = 109;
const KEYCODE_BUTTON_MODE: i32 = 110;

/// A stick as 0 for the dead zone and, outside it, the share of the rest of the travel (so that it starts at 0 at the
/// edge of the dead zone, not at a jump), as XInput units; Y is turned (Android's goes down, XInput's up). The radial dead
/// zone is the Windows client's (`gamepad_pump::filter_stick`), with this client's size.
fn stick(x: f32, y: f32) -> (i16, i16) {
    let unit = |value: f32| if value.is_finite() { (value.clamp(-1.0, 1.0) * 32767.0).round() as i16 } else { 0 };
    filter_stick(unit(x), unit(-y), f64::from(STICK_DEAD_ZONE) * 32767.0)
}

fn trigger(axis: f32, is_key_down: bool) -> u16 {
    let value = if is_key_down { 1.0 } else if axis.is_finite() { axis.clamp(0.0, 1.0) } else { 0.0 };
    if value <= TRIGGER_DEAD_ZONE { 0 } else { (value * 65535.0).round() as u16 }
}

impl AndroidPad {
    pub fn to_values(&self) -> GamepadValues {
        let down = |code: i32| self.pressed_keys.contains(&code);
        let mut bits = 0u32;
        for (code, bit) in [
            (KEYCODE_BUTTON_A, buttons::A),
            (KEYCODE_BUTTON_B, buttons::B),
            (KEYCODE_BUTTON_X, buttons::X),
            (KEYCODE_BUTTON_Y, buttons::Y),
            (KEYCODE_BUTTON_L1, buttons::LEFT_SHOULDER),
            (KEYCODE_BUTTON_R1, buttons::RIGHT_SHOULDER),
            (KEYCODE_BUTTON_SELECT, buttons::BACK),
            (KEYCODE_BUTTON_START, buttons::START),
            (KEYCODE_BUTTON_MODE, buttons::GUIDE),
            (KEYCODE_BUTTON_THUMBL, buttons::LEFT_STICK),
            (KEYCODE_BUTTON_THUMBR, buttons::RIGHT_STICK),
        ] {
            if down(code) {
                bits |= bit;
            }
        }
        // The D-pad arrives as the hat axes and as DPAD keys (the system makes keys of the hat): either one counts.
        if down(KEYCODE_DPAD_UP) || self.hat_y <= -HAT_THRESHOLD {
            bits |= buttons::DPAD_UP;
        }
        if down(KEYCODE_DPAD_DOWN) || self.hat_y >= HAT_THRESHOLD {
            bits |= buttons::DPAD_DOWN;
        }
        if down(KEYCODE_DPAD_LEFT) || self.hat_x <= -HAT_THRESHOLD {
            bits |= buttons::DPAD_LEFT;
        }
        if down(KEYCODE_DPAD_RIGHT) || self.hat_x >= HAT_THRESHOLD {
            bits |= buttons::DPAD_RIGHT;
        }
        let (left_stick_x, left_stick_y) = stick(self.left_x, self.left_y);
        let (right_stick_x, right_stick_y) = stick(self.right_x, self.right_y);
        GamepadValues {
            buttons: bits,
            left_trigger: trigger(self.left_trigger, down(KEYCODE_BUTTON_L2)),
            right_trigger: trigger(self.right_trigger, down(KEYCODE_BUTTON_R2)),
            left_stick_x,
            left_stick_y,
            right_stick_x,
            right_stick_y,
        }
    }
}

/// The controllers (one `AndroidPad` per device) and the on-screen pad's groups as one: each controller goes through its own
/// dead zone first and then all are merged (`gamepad_merge`, P-gamepad-merge). Merging the raw values first would let two
/// small pushes on two pads add up to a move past the dead zone. The on-screen pad's sticks have had their own dead zone in
/// the layout, so they skip a controller's (A-58).
pub fn merged_values(pads: &[AndroidPad], virtual_pads: &[VirtualPadPress]) -> GamepadValues {
    merged(pads.iter().map(AndroidPad::to_values).chain(virtual_pads.iter().map(virtual_pad::values)))
}

/// Where clicks and wheel notches of the controller act when the window has had no pointer yet: the middle of the window.
pub const DEFAULT_KEYS_POINTER: NormalizedPoint = NormalizedPoint { x: 0.5, y: 0.5 };

/// The controller as keys: what it holds down on the remote machine.
#[derive(Default)]
pub struct PadKeys {
    mapper: GamepadKeyMapper,
}

impl PadKeys {
    /// What to send for the controller's values now, with the app's profile as it is now (it may have been edited meanwhile;
    /// what is held is let go as it was pressed). Clicks and wheel notches act at `pointer`, where the finger or the mouse
    /// was last, and `base_modifiers` (the key palette's locked ones) are put on what is sent (A-31).
    pub fn update(&mut self, values: &GamepadValues, profile: &GamepadProfile, pointer: NormalizedPoint, base_modifiers: u64) -> Vec<InputEvent> {
        self.mapper.update(values, profile, pointer, base_modifiers)
    }

    /// What lets go of everything the controller holds.
    pub fn release_all(&mut self, pointer: NormalizedPoint, base_modifiers: u64) -> Vec<InputEvent> {
        self.mapper.release_all(pointer, base_modifiers)
    }
}

#[cfg(test)]
mod tests {

    use super::*;

    fn pad() -> AndroidPad {
        AndroidPad::default()
    }

    #[test]
    fn a_resting_pad_is_neutral() {
        assert_eq!(pad().to_values(), GamepadValues::default());
    }

    #[test]
    fn the_buttons_map_to_xinput_bits() {
        let values = AndroidPad { pressed_keys: vec![96, 97, 99, 100, 102, 103, 109, 108, 106, 107], ..pad() }.to_values();
        let expected = buttons::A
            | buttons::B
            | buttons::X
            | buttons::Y
            | buttons::LEFT_SHOULDER
            | buttons::RIGHT_SHOULDER
            | buttons::BACK
            | buttons::START
            | buttons::LEFT_STICK
            | buttons::RIGHT_STICK;
        assert_eq!(values.buttons, expected);
    }

    #[test]
    fn the_dpad_comes_from_the_hat_or_the_keys() {
        assert_eq!(AndroidPad { hat_y: -1.0, ..pad() }.to_values().buttons, buttons::DPAD_UP);
        assert_eq!(AndroidPad { hat_y: 1.0, hat_x: 1.0, ..pad() }.to_values().buttons, buttons::DPAD_DOWN | buttons::DPAD_RIGHT);
        assert_eq!(AndroidPad { pressed_keys: vec![21], ..pad() }.to_values().buttons, buttons::DPAD_LEFT);
        assert_eq!(AndroidPad { hat_x: 0.3, ..pad() }.to_values().buttons, 0, "a weak hat value is not a press");
    }

    #[test]
    fn a_stick_inside_the_dead_zone_is_centred_and_outside_it_starts_from_zero() {
        assert_eq!(AndroidPad { left_x: 0.1, left_y: -0.05, ..pad() }.to_values().left_stick_x, 0);
        let just_outside = AndroidPad { left_x: 0.13, ..pad() }.to_values().left_stick_x;
        assert!((1..2000).contains(&just_outside), "{just_outside}: no jump at the edge of the dead zone");
        assert_eq!(AndroidPad { left_x: 1.0, ..pad() }.to_values().left_stick_x, 32767);
        assert_eq!(AndroidPad { left_x: -1.0, ..pad() }.to_values().left_stick_x, -32767);
    }

    #[test]
    fn android_down_is_xinput_up() {
        // Pushing the stick up is a negative Y on Android and a positive one for XInput.
        let up = AndroidPad { right_y: -1.0, ..pad() }.to_values();
        assert_eq!((up.right_stick_x, up.right_stick_y), (0, 32767));
        let down = AndroidPad { right_y: 1.0, ..pad() }.to_values();
        assert_eq!(down.right_stick_y, -32767);
    }

    #[test]
    fn a_diagonal_is_not_stronger_than_the_edge() {
        let values = AndroidPad { left_x: 1.0, left_y: 1.0, ..pad() }.to_values();
        let length = f64::from(values.left_stick_x).hypot(f64::from(values.left_stick_y));
        assert!(length <= 32767.5, "{length}: the vector stays inside the circle");
    }

    #[test]
    fn triggers_follow_the_axis_and_the_key_is_a_full_pull() {
        let half = AndroidPad { left_trigger: 0.5, ..pad() }.to_values();
        assert!((32767..=32768).contains(&half.left_trigger));
        assert_eq!(AndroidPad { right_trigger: 0.02, ..pad() }.to_values().right_trigger, 0, "inside the dead zone");
        assert_eq!(AndroidPad { pressed_keys: vec![104], ..pad() }.to_values().left_trigger, 65535);
        assert_eq!(AndroidPad { right_trigger: f32::NAN, ..pad() }.to_values().right_trigger, 0);
    }

    #[test]
    fn small_pushes_on_two_pads_stay_inside_the_dead_zone() {
        // Each is inside the dead zone (0.12); merged raw, (0.1, 0.1) would be 0.141 long and move the stick (A-57).
        let pads = [AndroidPad { left_x: 0.1, ..pad() }, AndroidPad { left_y: 0.1, ..pad() }];
        assert_eq!(merged_values(&pads, &[]), GamepadValues::default());
    }

    #[test]
    fn the_controllers_merge_after_their_own_dead_zones() {
        let physical = AndroidPad { pressed_keys: vec![KEYCODE_BUTTON_A], left_x: 1.0, right_y: 0.05, ..pad() };
        let second = AndroidPad { pressed_keys: vec![KEYCODE_BUTTON_START], right_trigger: 1.0, ..pad() };
        let values = merged_values(&[physical, second], &[]);
        assert_eq!(values.buttons, buttons::A | buttons::START);
        assert_eq!((values.left_stick_x, values.right_stick_y, values.right_trigger), (32767, 0, 65535));
        assert_eq!(merged_values(&[], &[]), GamepadValues::default());
    }

    #[test]
    fn the_on_screen_sticks_skip_a_controllers_dead_zone_and_merge_by_axis() {
        // 0.13 is inside a controller's dead zone (0.12 after rounding it would be close); the on-screen stick's own dead
        // zone was applied in the layout, so it arrives as it is.
        let on_screen = VirtualPadPress { key_codes: vec![KEYCODE_BUTTON_B], left_stick_x: 0.1, right_stick_y: 0.5, ..Default::default() };
        let physical = AndroidPad { left_y: -0.8, right_y: 0.3, ..pad() };
        let values = merged_values(&[physical], &[on_screen]);
        assert_eq!(values.buttons, buttons::B);
        assert_eq!(values.left_stick_x, 3277, "the on-screen stick's small push arrives");
        assert!(values.left_stick_y > 20000, "the controller's stick, up");
        assert_eq!(values.right_stick_y, 16384, "the on-screen stick pushed further than the controller's (down, 0.3)");
    }


}

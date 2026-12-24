//! The fingers on one group of the on-screen pad (G-85; Swift `VirtualGamepadTouches`).

use std::collections::HashMap;

use dm_protocol::gamepad::buttons;

use crate::virtual_gamepad::{self as layout, Group, Press};

/// How long a touch on the stick may last to count as a tap, in seconds (G-86).
pub const STICK_TAP_DURATION: f64 = 0.25;
/// How soon after a tap the next touch on the stick holds the stick's button, in seconds (G-86).
pub const STICK_DOUBLE_TAP_INTERVAL: f64 = 0.3;

// parity: P-virtual-gamepad-touches
/// The fingers on one group of the on-screen pad. A finger that begins on the group's stick owns it until it lifts: the stick
/// follows it even when it slides off, and a second finger that lands on an owned stick presses nothing. Any other finger
/// presses what is under it and presses something else as it slides (from one face button to the next, around the D-pad); a
/// finger that slides onto the stick lets go and presses nothing there. What the group presses is all its fingers together
/// ([`Press::merged`]). Fingers are told apart by an identifier the app chooses.
///
/// Pressing the stick in (L3 / R3, G-86): a stick finger that lifts within [`STICK_TAP_DURATION`] of coming down is a tap; a
/// finger that comes down on the free stick within [`STICK_DOUBLE_TAP_INTERVAL`] of that tap owns the stick as usual and also
/// holds the stick's button until it lifts. That finger is never a tap itself, a cancelled touch is not one, and `reset`
/// forgets the tap. Times are seconds on one steady clock; only their differences count.
#[derive(Clone, Debug)]
pub struct VirtualGamepadTouches {
    group: Group,
    unit: f64,
    stick_owner: Option<u64>,
    stick_owner_began: f64,
    stick: (f64, f64),
    last_stick_tap: Option<f64>,
    is_stick_pressed: bool,
    button_touches: HashMap<u64, Press>,
}

impl VirtualGamepadTouches {
    pub fn new(group: Group, unit: f64) -> Self {
        Self {
            group,
            unit,
            stick_owner: None,
            stick_owner_began: 0.0,
            stick: (0.0, 0.0),
            last_stick_tap: None,
            is_stick_pressed: false,
            button_touches: HashMap::new(),
        }
    }

    pub fn group(&self) -> Group {
        self.group
    }

    pub fn unit(&self) -> f64 {
        self.unit
    }

    /// Whether the stick's finger holds the stick's button (the second touch of a double tap).
    pub fn is_stick_pressed(&self) -> bool {
        self.is_stick_pressed
    }

    /// A finger came down at `point` (in the group's coordinates) at `time`.
    pub fn began(&mut self, id: u64, point: (f64, f64), time: f64) {
        self.release(id);
        if layout::is_on_stick(point, self.group, self.unit) {
            if self.stick_owner.is_none() {
                self.stick_owner = Some(id);
                self.stick_owner_began = time;
                self.stick = layout::stick_value(point, layout::stick_frame(self.group, self.unit));
                if self.last_stick_tap.is_some_and(|tap| time - tap <= STICK_DOUBLE_TAP_INTERVAL) {
                    self.is_stick_pressed = true;
                }
                self.last_stick_tap = None;
            } else {
                self.button_touches.insert(id, Press::default());
            }
            return;
        }
        self.button_touches.insert(id, layout::press_at(point, self.group, self.unit));
    }

    /// A finger moved to `point` at `time`. One that was never seen to come down counts as coming down here.
    pub fn moved(&mut self, id: u64, point: (f64, f64), time: f64) {
        if self.stick_owner == Some(id) {
            self.stick = layout::stick_value(point, layout::stick_frame(self.group, self.unit));
        } else if self.button_touches.contains_key(&id) {
            self.button_touches.insert(id, layout::press_at(point, self.group, self.unit));
        } else {
            self.began(id, point, time);
        }
    }

    /// A finger lifted at `time`, or its touch was cancelled (`None`): what it pressed is let go, a stick goes back to the
    /// middle. A stick finger that lifts soon enough is a tap.
    pub fn ended(&mut self, id: u64, time: Option<f64>) {
        let is_tap = self.stick_owner == Some(id)
            && !self.is_stick_pressed
            && time.is_some_and(|time| time - self.stick_owner_began <= STICK_TAP_DURATION);
        self.release(id);
        if is_tap {
            self.last_stick_tap = time;
        }
    }

    /// Every finger lifted, and no tap is remembered.
    pub fn reset(&mut self) {
        self.stick_owner = None;
        self.stick = (0.0, 0.0);
        self.is_stick_pressed = false;
        self.last_stick_tap = None;
        self.button_touches.clear();
    }

    /// What the group's fingers press together.
    pub fn press(&self) -> Press {
        let held = |button: u32| if self.is_stick_pressed { button } else { 0 };
        let stick = match self.group {
            Group::Left => Press { left_stick: self.stick, buttons: held(buttons::LEFT_STICK), ..Press::default() },
            Group::Right => Press { right_stick: self.stick, buttons: held(buttons::RIGHT_STICK), ..Press::default() },
        };
        self.button_touches.values().fold(stick, |result, press| result.merged(*press))
    }

    /// Lets go of what `id` pressed, without counting a tap.
    fn release(&mut self, id: u64) {
        if self.stick_owner == Some(id) {
            self.stick_owner = None;
            self.stick = (0.0, 0.0);
            self.is_stick_pressed = false;
        }
        self.button_touches.remove(&id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stick_belongs_to_the_finger_that_began_on_it() {
        let mut touches = VirtualGamepadTouches::new(Group::Left, 160.0);
        let (x, y) = layout::stick_frame(Group::Left, 160.0).mid();
        touches.began(1, (x + 40.0, y), 0.0);
        touches.began(2, (x - 40.0, y), 0.1);
        assert!(touches.press().left_stick.0 > 0.0, "the second finger does not take it");
        touches.moved(1, (x + 500.0, y), 0.2);
        assert!((touches.press().left_stick.0 - 1.0).abs() < 1e-9);
        touches.ended(1, Some(0.3));
        assert_eq!(touches.press(), Press::default());
    }

    #[test]
    fn a_double_tap_holds_the_stick_button_until_the_finger_lifts() {
        let mut touches = VirtualGamepadTouches::new(Group::Right, 160.0);
        let middle = layout::stick_frame(Group::Right, 160.0).mid();
        touches.began(1, middle, 0.0);
        touches.ended(1, Some(0.1));
        touches.began(2, middle, 0.25);
        assert_eq!(touches.press().buttons, buttons::RIGHT_STICK);
        touches.ended(2, Some(0.3));
        assert_eq!(touches.press(), Press::default());
        touches.began(3, middle, 0.35);
        assert_eq!(touches.press().buttons, 0, "the held touch is not a tap");
    }
}

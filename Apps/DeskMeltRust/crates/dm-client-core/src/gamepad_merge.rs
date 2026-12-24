//! Several game controllers as one (Swift `GamepadMerge`).

use crate::gamepad_channel::GamepadValues;

// parity: P-gamepad-merge
/// Several pads as one (the Windows client's XInput pads, Android's controllers and on-screen pad): a button is down when
/// it is down on any, a trigger is pulled as far as the farthest, and each axis of a stick goes as far as the farthest,
/// the first one winning a tie. Each source must already be dead-zoned (`gamepad_pump::filter_stick`, Android's
/// `AndroidPad::to_values`), so two small pushes on two pads never add up to a move.
pub fn merged(sources: impl IntoIterator<Item = GamepadValues>) -> GamepadValues {
    let mut result = GamepadValues::default();
    for source in sources {
        result.buttons |= source.buttons;
        result.left_trigger = result.left_trigger.max(source.left_trigger);
        result.right_trigger = result.right_trigger.max(source.right_trigger);
        for (target, value) in [
            (&mut result.left_stick_x, source.left_stick_x),
            (&mut result.left_stick_y, source.left_stick_y),
            (&mut result.right_stick_x, source.right_stick_x),
            (&mut result.right_stick_y, source.right_stick_y),
        ] {
            if value.unsigned_abs() > target.unsigned_abs() {
                *target = value;
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_farthest_source_wins_even_at_the_end_of_the_range() {
        let a = GamepadValues { buttons: 1, left_stick_x: i16::MIN, left_trigger: 100, ..Default::default() };
        let b = GamepadValues { buttons: 2, left_stick_x: 20000, right_trigger: 500, ..Default::default() };
        let both = merged([a, b]);
        assert_eq!((both.buttons, both.left_stick_x, both.left_trigger, both.right_trigger), (3, i16::MIN, 100, 500));
        assert_eq!(merged([b]), b);
        assert_eq!(merged([]), GamepadValues::default());
    }
}

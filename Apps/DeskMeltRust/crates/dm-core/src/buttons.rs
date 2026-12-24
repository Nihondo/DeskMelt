//! Mouse buttons that are down in the operating system without the connection holding them.
//!
//! Each connection of the Windows server keeps the buttons it pressed (`MouseButton as u8`: left 0, right 1, other 2), but
//! Windows has one mouse. A button that another connection pressed and never released, or a release that was lost, stays
//! down: the next press is ignored as the button is down already, and the release that follows ends a drag from the old
//! place. Letting go of such a button before a press (the same idea as `keymap::KeyTranslator::stray_releases`) keeps the
//! press a press.

use std::collections::BTreeSet;

/// The buttons in `os_down` that `held` does not hold, in the order of `os_down`.
pub fn stray_buttons(os_down: &[u8], held: &BTreeSet<u8>) -> Vec<u8> {
    os_down.iter().copied().filter(|button| !held.contains(button)).collect()
}

/// The buttons by name for the log: `left`, `left+right`, or `none`.
pub fn button_names(buttons: &[u8]) -> String {
    if buttons.is_empty() {
        return "none".into();
    }
    buttons
        .iter()
        .map(|&button| match button {
            0 => "left",
            1 => "right",
            _ => "other",
        })
        .collect::<Vec<_>>()
        .join("+")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_button_down_in_windows_but_not_held_is_stray() {
        let held: BTreeSet<u8> = [1].into();
        assert_eq!(stray_buttons(&[0], &BTreeSet::new()), [0]);
        assert_eq!(stray_buttons(&[0, 1, 2], &held), [0, 2]);
    }

    #[test]
    fn what_the_connection_holds_is_not_stray() {
        let held: BTreeSet<u8> = [0, 1].into();
        assert_eq!(stray_buttons(&[0, 1], &held), Vec::<u8>::new());
        assert_eq!(stray_buttons(&[], &held), Vec::<u8>::new());
    }

    #[test]
    fn names_for_the_log() {
        assert_eq!(button_names(&[]), "none");
        assert_eq!(button_names(&[0]), "left");
        assert_eq!(button_names(&[0, 1, 2]), "left+right+other");
    }
}

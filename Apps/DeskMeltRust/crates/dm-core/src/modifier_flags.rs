//! Whether a modifier key went down or up, from the flags of its `flagsChanged` event (`ModifierKey.isDown` in DMInput
//! does the same for the Mac server). Both pass the cases of
//! `Packages/DeskMeltKit/Tests/Fixtures/input/modifier-down.json`.

use crate::keymap::{flags, mac};

// parity: P-modifier-down
/// Whether a modifier key is down according to the flags of its `flagsChanged` event. Without the modifier's flag it is
/// up; with it, the device-dependent bits tell which of a left and right pair is down (releasing the right Shift while
/// the left one is held is a release); without them for that pair (the iPad, a remapped keyboard), the flag is all
/// there is. None for other keys.
pub fn is_down(mac_key_code: u16, modifiers: u64) -> Option<bool> {
    let mask = mask(mac_key_code)?;
    if modifiers & mask == 0 {
        return Some(false);
    }
    let (this_key, pair) = match mac_key_code {
        mac::CONTROL => (flags::DEVICE_LEFT_CONTROL, flags::DEVICE_LEFT_CONTROL | flags::DEVICE_RIGHT_CONTROL),
        mac::RIGHT_CONTROL => (flags::DEVICE_RIGHT_CONTROL, flags::DEVICE_LEFT_CONTROL | flags::DEVICE_RIGHT_CONTROL),
        mac::SHIFT => (flags::DEVICE_LEFT_SHIFT, flags::DEVICE_LEFT_SHIFT | flags::DEVICE_RIGHT_SHIFT),
        mac::RIGHT_SHIFT => (flags::DEVICE_RIGHT_SHIFT, flags::DEVICE_LEFT_SHIFT | flags::DEVICE_RIGHT_SHIFT),
        mac::OPTION => (flags::DEVICE_LEFT_OPTION, flags::DEVICE_LEFT_OPTION | flags::DEVICE_RIGHT_OPTION),
        mac::RIGHT_OPTION => (flags::DEVICE_RIGHT_OPTION, flags::DEVICE_LEFT_OPTION | flags::DEVICE_RIGHT_OPTION),
        mac::COMMAND => (flags::DEVICE_LEFT_COMMAND, flags::DEVICE_LEFT_COMMAND | flags::DEVICE_RIGHT_COMMAND),
        mac::RIGHT_COMMAND => (flags::DEVICE_RIGHT_COMMAND, flags::DEVICE_LEFT_COMMAND | flags::DEVICE_RIGHT_COMMAND),
        _ => return Some(true),
    };
    Some(modifiers & pair == 0 || modifiers & this_key != 0)
}

/// `ModifierKey.mask(forKeyCode:)`.
fn mask(mac_key_code: u16) -> Option<u64> {
    match mac_key_code {
        mac::SHIFT | mac::RIGHT_SHIFT => Some(flags::SHIFT),
        mac::CONTROL | mac::RIGHT_CONTROL => Some(flags::CONTROL),
        mac::OPTION | mac::RIGHT_OPTION => Some(flags::OPTION),
        mac::COMMAND | mac::RIGHT_COMMAND => Some(flags::COMMAND),
        mac::CAPS_LOCK => Some(flags::CAPS_LOCK),
        mac::FUNCTION => Some(flags::FUNCTION),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn shared_cases() {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/input/modifier-down.json");
        let fixture: Value = serde_json::from_str(text).unwrap();
        let cases = fixture["cases"].as_array().unwrap();
        assert!(cases.len() >= 12);
        for case in cases {
            let key_code = case["keyCode"].as_u64().unwrap() as u16;
            let modifiers = case["modifiers"].as_u64().unwrap();
            assert_eq!(is_down(key_code, modifiers), case["expected"].as_bool(), "{}", case["name"]);
        }
    }
}

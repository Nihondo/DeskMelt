//! W-99 regression (review R1 of 9b93ede..c1a8b75, `docs/tests/commit-review-9b93ede-20261130/`): the key palette's
//! one-shot modifiers ride only on the next mouse event's flags and never send `flagsChanged`, so the Windows server must
//! not keep the modifier it pressed for that click. These tests drive the real `KeyPalette` into the server's
//! `KeyTranslator` the way `deskmelt-server-win/src/server/input.rs` does: `pointer_modifiers` at a button press,
//! `pointer_released` once every button is up, `flags_changed` for modifier keys.

use dm_client_core::gamepad_keys::{PadModifier, PadMouseAction};
use dm_client_core::key_palette::{KeyPalette, PaletteKey};
use dm_core::keymap::{CommandKeyMapping, KeyTranslator};
use dm_protocol::InputEvent;

/// What the server does with the events of one palette press; returns how many key strokes went out.
fn inject(translator: &mut KeyTranslator, events: Vec<InputEvent>) -> usize {
    let mut strokes = 0;
    let mut buttons = 0;
    for event in events {
        strokes += match event {
            InputEvent::MouseDown { modifiers, .. } => {
                buttons += 1;
                translator.pointer_modifiers(modifiers).len()
            }
            InputEvent::MouseUp { .. } => {
                buttons -= 1;
                if buttons == 0 { translator.pointer_released().len() } else { 0 }
            }
            InputEvent::FlagsChanged { key_code, modifiers } => translator.flags_changed(key_code, modifiers).len(),
            InputEvent::Key { key_code, is_down, modifiers, .. } => translator.key(key_code, is_down, modifiers).len(),
            _ => 0,
        };
    }
    strokes
}

#[test]
fn a_one_shot_shift_is_let_go_after_its_click() {
    let mut palette = KeyPalette::new();
    let mut translator = KeyTranslator::new(CommandKeyMapping::Control);
    assert!(palette.press(&PaletteKey::modifier(PadModifier::Shift), 1.0, None).is_empty());
    let click = PaletteKey::mouse(PadMouseAction::LeftClick);
    // The first click carries Shift: pressed for it and let go after it.
    assert_eq!(inject(&mut translator, palette.press(&click, 2.0, None)), 2);
    assert_eq!(translator.held_modifier_names(), "none");
    // The second click is a plain one on both sides.
    assert_eq!(palette.latch.active_flags(), 0);
    assert_eq!(inject(&mut translator, palette.press(&click, 3.0, None)), 0);
    assert_eq!(translator.held_modifier_names(), "none");
}

#[test]
fn a_one_shot_control_leaves_nothing_for_the_text_that_follows() {
    let mut palette = KeyPalette::new();
    let mut translator = KeyTranslator::new(CommandKeyMapping::Control);
    palette.press(&PaletteKey::modifier(PadModifier::Control), 1.0, None);
    inject(&mut translator, palette.press(&PaletteKey::mouse(PadMouseAction::LeftClick), 2.0, None));
    // The server's text path lets go of modifiers Windows has down that this translator does not hold: it must hold none.
    assert_eq!(translator.held_modifier_names(), "none");
    assert!(!translator.is_holding_keys());
}

#[test]
fn a_physical_modifier_survives_clicks_and_a_drag_until_its_release() {
    use dm_core::keymap::{flags, mac};
    let mut translator = KeyTranslator::new(CommandKeyMapping::Control);
    let shift = flags::SHIFT | flags::DEVICE_LEFT_SHIFT;
    translator.flags_changed(mac::SHIFT, shift);
    let down = |modifiers| InputEvent::MouseDown {
        button: dm_protocol::MouseButton::Left,
        position: dm_protocol::NormalizedPoint { x: 0.5, y: 0.5 },
        click_count: 1,
        modifiers,
    };
    let up = |modifiers| InputEvent::MouseUp {
        button: dm_protocol::MouseButton::Left,
        position: dm_protocol::NormalizedPoint { x: 0.6, y: 0.5 },
        click_count: 1,
        modifiers,
    };
    // Two Shift+clicks and a Shift+drag: the client holds Shift, so nothing is pressed or let go for the buttons.
    for _ in 0..3 {
        assert_eq!(inject(&mut translator, vec![down(shift), up(shift)]), 0);
        assert_eq!(translator.held_modifier_names(), "shift");
    }
    // A finger's tap without the keyboard's flags keeps it too.
    assert_eq!(inject(&mut translator, vec![down(0), up(0)]), 0);
    assert_eq!(translator.held_modifier_names(), "shift");
    // Its release lets it go.
    assert_eq!(translator.flags_changed(mac::SHIFT, 0).len(), 1);
    assert!(!translator.is_holding_keys());
}

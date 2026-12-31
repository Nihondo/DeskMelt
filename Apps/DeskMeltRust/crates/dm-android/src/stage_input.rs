//! What the stage (the Kotlin side) sends to the remote window, and its conversion to the protocol's `InputEvent`
//! (A-02). Positions are 0…1 from the window's top-left corner (the stage shows the whole window, so a touch maps
//! straight onto it). Key codes are Mac virtual key codes, as the protocol has them.

use dm_client_core::hardware_keys::modifier_flags_from_meta_state;
use dm_client_core::wheel::lines_for_notches;
use dm_protocol::{InputEvent, MouseButton, NormalizedPoint, Scroll};

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum StageButton {
    Left,
    Right,
    /// The wheel of a mouse, pressed.
    Middle,
}

impl From<StageButton> for MouseButton {
    fn from(button: StageButton) -> Self {
        match button {
            StageButton::Left => MouseButton::Left,
            StageButton::Right => MouseButton::Right,
            StageButton::Middle => MouseButton::Other,
        }
    }
}

/// The pointer inputs carry `meta_state`: the `KeyEvent.META_*` bits of the modifier keys a hardware keyboard holds while
/// the pointer moves, clicks or scrolls (Control-click, Shift-click; A-26). 0 for a finger on its own.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum StageInput {
    MouseMove { x: f64, y: f64, #[uniffi(default = 0)] meta_state: i32 },
    MouseDown { button: StageButton, x: f64, y: f64, click_count: i64, #[uniffi(default = 0)] meta_state: i32 },
    MouseUp { button: StageButton, x: f64, y: f64, click_count: i64, #[uniffi(default = 0)] meta_state: i32 },
    MouseDrag { button: StageButton, x: f64, y: f64, #[uniffi(default = 0)] meta_state: i32 },
    /// `delta_*` are pixels (a touch scroll is continuous); the phases are CGEvent's field values (1 began, 2 changed,
    /// 4 ended; momentum 0 none, 1 begin, 2 continue, 3 end).
    Scroll {
        x: f64,
        y: f64,
        delta_x: i32,
        delta_y: i32,
        scroll_phase: i64,
        momentum_phase: i64,
        #[uniffi(default = 0)]
        meta_state: i32,
    },
    /// A mouse wheel: `notches_*` as Compose's `scrollDelta` gives them (positive towards the user); sent as lines, as the
    /// desktop clients send a notched wheel (`wheel::lines_for_notches`). A turn of no whole line sends nothing.
    Wheel {
        x: f64,
        y: f64,
        notches_x: f32,
        notches_y: f32,
        #[uniffi(default = 0)]
        meta_state: i32,
    },
    /// Text the soft keyboard committed.
    Text { text: String },
    /// A Mac virtual key code (Backspace 0x33, Return 0x24, Tab 0x30, arrows 0x7B…0x7E).
    Key { key_code: u16, is_down: bool, is_repeat: bool },
}

/// The Mac virtual key code (`kVK_*`, a physical position) for an Android `KeyEvent.KEYCODE_*`, for the keys the soft
/// keyboard sends as key events rather than as text: editing, Return, Tab, Escape, the arrows, paging. `None` for a key
/// whose character is sent as text, or that has no counterpart.
#[uniffi::export]
pub fn mac_key_code_for_android(android_key_code: i32) -> Option<u16> {
    Some(match android_key_code {
        66 | 160 => 0x24, // ENTER, NUMPAD_ENTER → Return
        67 => 0x33,       // DEL → Delete (backspace)
        112 => 0x75,      // FORWARD_DEL → Forward Delete
        61 => 0x30,       // TAB
        62 => 0x31,       // SPACE
        111 => 0x35,      // ESCAPE
        21 => 0x7B,       // DPAD_LEFT
        22 => 0x7C,       // DPAD_RIGHT
        20 => 0x7D,       // DPAD_DOWN
        19 => 0x7E,       // DPAD_UP
        122 => 0x73,      // MOVE_HOME
        123 => 0x77,      // MOVE_END
        92 => 0x74,       // PAGE_UP
        93 => 0x79,       // PAGE_DOWN
        _ => return None,
    })
}

/// A coordinate kept inside the window (a finger can slide off the stage's edge).
fn clamp(value: f64) -> f64 {
    if value.is_nan() { 0.0 } else { value.clamp(0.0, 1.0) }
}

fn point(x: f64, y: f64) -> NormalizedPoint {
    NormalizedPoint { x: clamp(x), y: clamp(y) }
}

/// A place on the server's screens, in shares of the one that is worked on: outside 0…1 on the screens beside it (A-76). The
/// trackpad's cursor (`VirtualCursor::set_areas`) has kept it on one of them.
fn place_on_screens(x: f64, y: f64) -> NormalizedPoint {
    let finite = |value: f64| if value.is_finite() { value } else { 0.0 };
    NormalizedPoint { x: finite(x), y: finite(y) }
}

impl StageInput {
    /// True for a wheel turned by less than a line: there is nothing to send.
    pub fn is_empty(&self) -> bool {
        matches!(self, Self::Wheel { notches_x, notches_y, .. } if lines_for_notches(*notches_x) == 0 && lines_for_notches(*notches_y) == 0)
    }

    pub fn to_input_event(&self) -> InputEvent {
        self.converted(point)
    }

    /// For an entire screen in "Controls Only", where the pointer goes on to the screens beside it.
    pub fn to_input_event_on_screens(&self) -> InputEvent {
        self.converted(place_on_screens)
    }

    fn converted(&self, place: fn(f64, f64) -> NormalizedPoint) -> InputEvent {
        const NO_MODIFIERS: u64 = 0;
        match self {
            Self::MouseMove { x, y, meta_state } => {
                InputEvent::MouseMove { position: place(*x, *y), modifiers: modifier_flags_from_meta_state(*meta_state) }
            }
            Self::MouseDown { button, x, y, click_count, meta_state } => InputEvent::MouseDown {
                button: (*button).into(),
                position: place(*x, *y),
                click_count: *click_count,
                modifiers: modifier_flags_from_meta_state(*meta_state),
            },
            Self::MouseUp { button, x, y, click_count, meta_state } => InputEvent::MouseUp {
                button: (*button).into(),
                position: place(*x, *y),
                click_count: *click_count,
                modifiers: modifier_flags_from_meta_state(*meta_state),
            },
            Self::MouseDrag { button, x, y, meta_state } => InputEvent::MouseDrag {
                button: (*button).into(),
                position: place(*x, *y),
                modifiers: modifier_flags_from_meta_state(*meta_state),
            },
            Self::Scroll { x, y, delta_x, delta_y, scroll_phase, momentum_phase, meta_state } => InputEvent::Scroll {
                value: Scroll {
                    position: place(*x, *y),
                    delta_x: *delta_x,
                    delta_y: *delta_y,
                    is_continuous: true,
                    scroll_phase: *scroll_phase,
                    momentum_phase: *momentum_phase,
                    modifiers: modifier_flags_from_meta_state(*meta_state),
                },
            },
            Self::Wheel { x, y, notches_x, notches_y, meta_state } => InputEvent::Scroll {
                value: Scroll {
                    position: place(*x, *y),
                    delta_x: lines_for_notches(*notches_x),
                    delta_y: lines_for_notches(*notches_y),
                    is_continuous: false,
                    scroll_phase: 0,
                    momentum_phase: 0,
                    modifiers: modifier_flags_from_meta_state(*meta_state),
                },
            },
            Self::Text { text } => InputEvent::Text { value: text.clone() },
            Self::Key { key_code, is_down, is_repeat } => {
                InputEvent::Key { key_code: *key_code, is_down: *is_down, is_repeat: *is_repeat, modifiers: NO_MODIFIERS }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_touch_down_becomes_a_left_mouse_down_at_the_same_place() {
        let event = StageInput::MouseDown { button: StageButton::Left, x: 0.25, y: 0.75, click_count: 1, meta_state: 0 }.to_input_event();
        assert_eq!(
            event,
            InputEvent::MouseDown { button: MouseButton::Left, position: NormalizedPoint { x: 0.25, y: 0.75 }, click_count: 1, modifiers: 0 }
        );
    }

    #[test]
    fn positions_outside_the_window_are_kept_on_its_edge() {
        let event = StageInput::MouseDrag { button: StageButton::Left, x: -0.2, y: 1.4, meta_state: 0 }.to_input_event();
        assert_eq!(
            event,
            InputEvent::MouseDrag { button: MouseButton::Left, position: NormalizedPoint { x: 0.0, y: 1.0 }, modifiers: 0 }
        );
        let nan = StageInput::MouseMove { x: f64::NAN, y: 0.5, meta_state: 0 }.to_input_event();
        assert_eq!(nan, InputEvent::MouseMove { position: NormalizedPoint { x: 0.0, y: 0.5 }, modifiers: 0 });
    }

    #[test]
    fn a_position_on_the_screen_beside_goes_out_as_it_is() {
        let event = StageInput::MouseMove { x: 1.25, y: -0.5, meta_state: 0 }.to_input_event_on_screens();
        assert_eq!(event, InputEvent::MouseMove { position: NormalizedPoint { x: 1.25, y: -0.5 }, modifiers: 0 });
        let nan = StageInput::MouseMove { x: f64::NAN, y: 0.5, meta_state: 0 }.to_input_event_on_screens();
        assert_eq!(nan, InputEvent::MouseMove { position: NormalizedPoint { x: 0.0, y: 0.5 }, modifiers: 0 });
    }

    #[test]
    fn the_modifier_keys_of_a_hardware_keyboard_go_with_every_pointer_event() {
        use dm_core::keymap::flags;
        // META_CTRL_ON (0x1000) | META_SHIFT_ON (0x1): Control-Shift-click.
        let meta_state = 0x1000 | 0x1;
        let expected = flags::CONTROL | flags::SHIFT;
        let events = [
            StageInput::MouseMove { x: 0.5, y: 0.5, meta_state }.to_input_event(),
            StageInput::MouseDown { button: StageButton::Left, x: 0.5, y: 0.5, click_count: 1, meta_state }.to_input_event(),
            StageInput::MouseUp { button: StageButton::Left, x: 0.5, y: 0.5, click_count: 1, meta_state }.to_input_event(),
            StageInput::MouseDrag { button: StageButton::Left, x: 0.5, y: 0.5, meta_state }.to_input_event(),
        ];
        for event in events {
            let modifiers = match event {
                InputEvent::MouseMove { modifiers, .. }
                | InputEvent::MouseDown { modifiers, .. }
                | InputEvent::MouseUp { modifiers, .. }
                | InputEvent::MouseDrag { modifiers, .. } => modifiers,
                other => panic!("{other:?}"),
            };
            assert_eq!(modifiers, expected);
        }
        let wheel = StageInput::Wheel { x: 0.5, y: 0.5, notches_x: 0.0, notches_y: 1.0, meta_state }.to_input_event();
        let InputEvent::Scroll { value } = wheel else { panic!("{wheel:?}") };
        assert!(StageInput::Wheel { x: 0.5, y: 0.5, notches_x: 0.1, notches_y: -0.1, meta_state }.is_empty());
        assert!(!StageInput::Wheel { x: 0.5, y: 0.5, notches_x: 0.0, notches_y: 1.0, meta_state }.is_empty());
        assert!(!value.is_continuous && value.delta_y == -3 && value.scroll_phase == 0 && value.momentum_phase == 0);
        assert_eq!(value.modifiers, expected);
        let scroll = StageInput::Scroll { x: 0.5, y: 0.5, delta_x: 0, delta_y: 3, scroll_phase: 0, momentum_phase: 0, meta_state }.to_input_event();
        let InputEvent::Scroll { value } = scroll else { panic!("{scroll:?}") };
        assert_eq!(value.modifiers, expected);
    }

    #[test]
    fn a_right_click_keeps_its_button() {
        let up = StageInput::MouseUp { button: StageButton::Right, x: 0.5, y: 0.5, click_count: 1, meta_state: 0 }.to_input_event();
        assert!(matches!(up, InputEvent::MouseUp { button: MouseButton::Right, .. }));
    }

    #[test]
    fn a_touch_scroll_is_continuous_with_its_phases() {
        let event = StageInput::Scroll { x: 0.5, y: 0.5, delta_x: 0, delta_y: -12, scroll_phase: 2, momentum_phase: 0, meta_state: 0 }.to_input_event();
        let InputEvent::Scroll { value } = event else { panic!("{event:?}") };
        assert!(value.is_continuous);
        assert_eq!((value.delta_x, value.delta_y, value.scroll_phase, value.momentum_phase), (0, -12, 2, 0));
    }

    #[test]
    fn text_and_keys_pass_through() {
        assert_eq!(StageInput::Text { text: "日本語".into() }.to_input_event(), InputEvent::Text { value: "日本語".into() });
        assert_eq!(
            StageInput::Key { key_code: 0x33, is_down: true, is_repeat: false }.to_input_event(),
            InputEvent::Key { key_code: 0x33, is_down: true, is_repeat: false, modifiers: 0 }
        );
    }

    #[test]
    fn the_soft_keyboards_editing_keys_map_to_mac_key_codes() {
        // What Gboard sent in the S-A5 test: DEL (67) and ENTER (66).
        assert_eq!(mac_key_code_for_android(67), Some(0x33));
        assert_eq!(mac_key_code_for_android(66), Some(0x24));
        assert_eq!(mac_key_code_for_android(61), Some(0x30));
        assert_eq!([21, 22, 20, 19].map(mac_key_code_for_android), [Some(0x7B), Some(0x7C), Some(0x7D), Some(0x7E)]);
        // A letter is sent as text, not as a key.
        assert_eq!(mac_key_code_for_android(29), None, "KEYCODE_A");
    }

    #[test]
    fn the_protocol_serializes_what_the_server_reads() {
        // The Mac server reads Swift's synthesized Codable: a text event is `{"text":{"_0":"…"}}`.
        let json = serde_json::to_string(&StageInput::Text { text: "あ".into() }.to_input_event()).unwrap();
        assert_eq!(json, r#"{"text":{"_0":"あ"}}"#);
    }
}

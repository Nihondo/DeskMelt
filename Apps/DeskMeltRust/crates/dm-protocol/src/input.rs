//! `DMInput/InputEvent.swift`. Key codes are Mac virtual key codes (`kVK_*`, physical positions) and modifiers the raw
//! value of `CGEventFlags`; the Windows server translates both (`dm_core::keymap`).

use serde::{Deserialize, Serialize};
use serde_repr::{Deserialize_repr, Serialize_repr};

/// A position in the window from its top-left corner, 0...1 on both axes.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct NormalizedPoint {
    pub x: f64,
    pub y: f64,
}

/// Encoded as Swift's `Int` raw value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize_repr, Deserialize_repr)]
#[repr(u8)]
pub enum MouseButton {
    Left = 0,
    Right = 1,
    Other = 2,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum InputEvent {
    MouseMove {
        position: NormalizedPoint,
        modifiers: u64,
    },
    MouseDown {
        button: MouseButton,
        position: NormalizedPoint,
        click_count: i64,
        modifiers: u64,
    },
    MouseUp {
        button: MouseButton,
        position: NormalizedPoint,
        click_count: i64,
        modifiers: u64,
    },
    MouseDrag {
        button: MouseButton,
        position: NormalizedPoint,
        modifiers: u64,
    },
    Scroll {
        #[serde(rename = "_0")]
        value: Scroll,
    },
    Key {
        key_code: u16,
        is_down: bool,
        is_repeat: bool,
        modifiers: u64,
    },
    FlagsChanged {
        key_code: u16,
        modifiers: u64,
    },
    /// Text composed with the client's input method (protocol 7).
    Text {
        #[serde(rename = "_0")]
        value: String,
    },
}

/// Deltas are pixels when `is_continuous`, otherwise lines. The phases are the CGEvent field values.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Scroll {
    pub position: NormalizedPoint,
    pub delta_x: i32,
    pub delta_y: i32,
    pub is_continuous: bool,
    pub scroll_phase: i64,
    pub momentum_phase: i64,
    pub modifiers: u64,
}

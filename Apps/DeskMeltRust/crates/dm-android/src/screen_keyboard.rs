//! The stage in two halves for Kotlin (A-75): where the halves are, the keyboard drawn in the lower one and the wheel beside
//! its trackpad. The rules are `dm_client_core`'s, shared with the iPad (P-stage-split, P-on-screen-keyboard-layout,
//! P-on-screen-keyboard-input, P-wheel-drag); `StageDeck.kt` and `ScreenKeyboard.kt` draw them. What the keys send goes
//! through the session (`Session::screen_key_down` and the like), which has the key palette's modifiers and the key mapping.

use std::sync::{Arc, Mutex};

use dm_client_core::fold_layout::{self, FoldLayout};
use dm_client_core::gamepad_keys::PadModifier;
use dm_client_core::on_screen_keyboard_layout::{self as layout, OnScreenKeyboardLayout, Role};
use dm_client_core::wheel::DEFAULT_LINES_PER_NOTCH;
use dm_client_core::wheel_drag::WheelDrag;
use dm_protocol::Size;

use crate::keyboard_diagram::DiagramRect;
use crate::keys::ModifierCap;
use crate::stage_input::StageInput;

/// The halves of the stage (dp from its top): the window above, the controls below, the grip between them.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct StageSplit {
    pub upper_height: f64,
    pub lower_top: f64,
    pub lower_height: f64,
}

/// Whether a stage of this size (dp) has room for two halves.
#[uniffi::export]
pub fn stage_can_split(width: f64, height: f64) -> bool {
    fold_layout::can_split(Size::new(width, height))
}

/// The halves of a stage of this size with the upper one's share, or `None` where it has no room for them.
#[uniffi::export]
pub fn stage_split(width: f64, height: f64, upper_share: f64) -> Option<StageSplit> {
    FoldLayout::new(Size::new(width, height), upper_share).map(|halves| StageSplit {
        upper_height: halves.upper.size.height,
        lower_top: halves.lower.origin.y,
        lower_height: halves.lower.size.height,
    })
}

/// The upper half's share with the grip's middle at `y` in a stage of `height`.
#[uniffi::export]
pub fn stage_split_share(y: f64, height: f64) -> f64 {
    fold_layout::share_with_grip_at(y, height)
}

/// The share of two equal halves (a double tap on the grip).
#[uniffi::export]
pub fn stage_split_default_share() -> f64 {
    fold_layout::DEFAULT_SHARE
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ScreenKeyboardKind {
    Jis,
    Ansi,
    Iso,
}

impl From<ScreenKeyboardKind> for layout::Kind {
    fn from(kind: ScreenKeyboardKind) -> Self {
        match kind {
            ScreenKeyboardKind::Jis => Self::Jis,
            ScreenKeyboardKind::Ansi => Self::Ansi,
            ScreenKeyboardKind::Iso => Self::Iso,
        }
    }
}

impl From<layout::Kind> for ScreenKeyboardKind {
    fn from(kind: layout::Kind) -> Self {
        match kind {
            layout::Kind::Jis => Self::Jis,
            layout::Kind::Ansi => Self::Ansi,
            layout::Kind::Iso => Self::Iso,
        }
    }
}

/// Whose keyboard it is (`screenKeyboardStyle`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ScreenKeyboardStyle {
    Mac,
    Windows,
}

impl From<ScreenKeyboardStyle> for layout::Style {
    fn from(style: ScreenKeyboardStyle) -> Self {
        match style {
            ScreenKeyboardStyle::Mac => Self::Mac,
            ScreenKeyboardStyle::Windows => Self::Windows,
        }
    }
}

impl From<layout::Style> for ScreenKeyboardStyle {
    fn from(style: layout::Style) -> Self {
        match style {
            layout::Style::Mac => Self::Mac,
            layout::Style::Windows => Self::Windows,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ScreenKeyRole {
    Character,
    /// Return, Tab, the arrows and the like.
    Special,
    Control,
    Option,
    Shift,
    Command,
    /// The Windows key of a Windows server.
    WindowsKey,
    CapsLock,
    /// fn, which stays on this device.
    Function,
}

impl From<Role> for ScreenKeyRole {
    fn from(role: Role) -> Self {
        match role {
            Role::Character => Self::Character,
            Role::Special => Self::Special,
            Role::Modifier(PadModifier::Control) => Self::Control,
            Role::Modifier(PadModifier::Option) => Self::Option,
            Role::Modifier(PadModifier::Shift) => Self::Shift,
            Role::Modifier(PadModifier::Command) => Self::Command,
            Role::WindowsKey => Self::WindowsKey,
            Role::CapsLock => Self::CapsLock,
            Role::Function => Self::Function,
        }
    }
}

/// A key as it is drawn. `rects` are in key widths and rows; two overlapping ones for the Return key of a JIS or ISO keyboard.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ScreenKey {
    /// The HID usage, unique in a layout (0 for fn).
    pub usage: i32,
    pub role: ScreenKeyRole,
    pub label: String,
    pub shifted_label: Option<String>,
    /// The usage and the label while fn is on.
    pub function_usage: Option<i32>,
    pub function_label: Option<String>,
    pub rects: Vec<DiagramRect>,
}

/// The keyboard to draw, and to press keys on (`Session::screen_key_down`).
#[derive(uniffi::Object)]
pub struct ScreenKeyboardLayout {
    pub(crate) layout: OnScreenKeyboardLayout,
}

#[uniffi::export]
impl ScreenKeyboardLayout {
    #[uniffi::constructor]
    pub fn new(kind: ScreenKeyboardKind, style: ScreenKeyboardStyle, is_windows_server: bool) -> Arc<Self> {
        Arc::new(Self { layout: OnScreenKeyboardLayout::new(kind.into(), style.into(), is_windows_server) })
    }

    pub fn keys(&self) -> Vec<ScreenKey> {
        let rect = |rect: &dm_client_core::keyboard_diagram::Rect| DiagramRect { x: rect.x, y: rect.y, width: rect.width, height: rect.height };
        self.layout
            .keys
            .iter()
            .map(|key| ScreenKey {
                usage: key.usage,
                role: key.role.into(),
                label: key.label.clone(),
                shifted_label: key.shifted_label.clone(),
                function_usage: key.function_usage,
                function_label: key.function_label.clone(),
                rects: key.rects.iter().map(rect).collect(),
            })
            .collect()
    }

    /// The usage of the key at a point (key widths and rows), or of the nearest one.
    pub fn key_at(&self, x: f64, y: f64) -> Option<i32> {
        self.layout.key_at(x, y).map(|key| key.usage)
    }
}

/// How many key widths the keyboard is wide.
#[uniffi::export]
pub fn screen_keyboard_units_wide() -> f64 {
    layout::UNITS_WIDE
}

#[uniffi::export]
pub fn screen_keyboard_row_count() -> u32 {
    layout::ROW_COUNT as u32
}

/// A modifier held by itself for this long is down on the remote machine (`Session::screen_keys_hold`).
#[uniffi::export]
pub fn screen_keyboard_hold_millis() -> u64 {
    dm_client_core::on_screen_keyboard_input::HOLD_TIME.as_millis() as u64
}

/// What the keyboard shows beside the keys under a finger: the modifiers that were tapped (the key palette's) and Caps Lock.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ScreenKeyboardState {
    pub control: ModifierCap,
    pub option: ModifierCap,
    pub shift: ModifierCap,
    pub command: ModifierCap,
    pub is_caps_lock_on: bool,
}

/// A finger on the wheel beside the trackpad: whole notches of its travel (`WheelDrag`).
#[derive(uniffi::Object)]
pub struct ScreenWheelDrag {
    drag: Mutex<WheelDrag>,
}

#[uniffi::export]
impl ScreenWheelDrag {
    /// A finger came down at `y` (dp).
    #[uniffi::constructor]
    pub fn new(y: f64) -> Arc<Self> {
        Arc::new(Self { drag: Mutex::new(WheelDrag::new(y)) })
    }

    /// The notches the finger turned the wheel by since the last call (positive is up).
    pub fn moved_to(&self, y: f64) -> i32 {
        self.drag.lock().map(|mut drag| drag.moved_to(y)).unwrap_or(0)
    }

    /// The finger turned nothing: lifted, it clicks the middle button.
    pub fn is_tap(&self) -> bool {
        self.drag.lock().map(|drag| drag.is_tap()).unwrap_or(false)
    }
}

/// The travel of one notch (dp), which is how far apart the ridges are drawn.
#[uniffi::export]
pub fn screen_wheel_notch_length() -> f64 {
    WheelDrag::NOTCH_LENGTH
}

/// The wheel turned by whole notches (positive is up) at a place of the window: a line for each, as the key palette's wheel keys.
#[uniffi::export]
pub fn screen_wheel_input(x: f64, y: f64, notches: i32, meta_state: i32) -> StageInput {
    // `StageInput::Wheel` counts a mouse's notches, positive toward the user, of several lines each.
    let notches_y = -(notches as f32) / DEFAULT_LINES_PER_NOTCH as f32;
    StageInput::Wheel { x, y, notches_x: 0.0, notches_y, meta_state }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_halves_and_the_grip_come_through_the_bridge() {
        // The REDMI Pad 2 upright, about 800 x 1200 dp.
        let halves = stage_split(800.0, 1200.0, stage_split_default_share()).expect("room");
        assert_eq!(halves, StageSplit { upper_height: 590.0, lower_top: 610.0, lower_height: 590.0 });
        assert_eq!(stage_split_share(600.0, 1200.0), 0.5);
        // A phone upright is too narrow, a handheld on its side too low.
        assert!(!stage_can_split(411.0, 900.0) && stage_split(411.0, 900.0, 0.5).is_none());
        assert!(!stage_can_split(890.0, 411.0));
    }

    #[test]
    fn a_notch_of_the_wheel_is_a_line() {
        for notches in [1, 3, -1, -7] {
            let StageInput::Wheel { notches_y, .. } = screen_wheel_input(0.5, 0.5, notches, 0) else { panic!("a wheel") };
            assert_eq!(dm_client_core::wheel::lines_for_notches(notches_y), notches);
        }
    }

    #[test]
    fn every_key_is_found_where_it_is_drawn() {
        for kind in [ScreenKeyboardKind::Jis, ScreenKeyboardKind::Ansi, ScreenKeyboardKind::Iso] {
            for style in [ScreenKeyboardStyle::Mac, ScreenKeyboardStyle::Windows] {
                let layout = ScreenKeyboardLayout::new(kind, style, true);
                for key in layout.keys() {
                    let rect = key.rects.last().expect("a rectangle");
                    assert_eq!(layout.key_at(rect.x + rect.width / 2.0, rect.y + rect.height / 2.0), Some(key.usage), "{}", key.label);
                }
            }
        }
    }
}

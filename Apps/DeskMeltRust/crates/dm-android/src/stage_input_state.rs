//! The stage's three input buttons for Kotlin (A-80): the rule is `dm_client_core::stage_input_state`, the same as the iPad's
//! `StageInputState` (P-stage-input-state); `StageScreen.kt` and `ControlsOnlyScreen.kt` carry out what it says.

use dm_client_core::stage_input_state as rule;

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum StageHalves {
    Whole,
    Split,
    Controls,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum StageInputButton {
    DeviceKeyboard,
    KeyboardTrackpad,
    Gamepad,
    HandheldMode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct StageInputState {
    pub layout: StageHalves,
    pub is_typing: bool,
    pub shows_gamepad: bool,
    pub returns_to_typing: bool,
}

fn to_button(button: StageInputButton) -> rule::Button {
    match button {
        StageInputButton::DeviceKeyboard => rule::Button::DeviceKeyboard,
        StageInputButton::KeyboardTrackpad => rule::Button::KeyboardTrackpad,
        StageInputButton::Gamepad => rule::Button::Gamepad,
        StageInputButton::HandheldMode => rule::Button::HandheldMode,
    }
}

fn from_button(button: rule::Button) -> StageInputButton {
    match button {
        rule::Button::DeviceKeyboard => StageInputButton::DeviceKeyboard,
        rule::Button::KeyboardTrackpad => StageInputButton::KeyboardTrackpad,
        rule::Button::Gamepad => StageInputButton::Gamepad,
        rule::Button::HandheldMode => StageInputButton::HandheldMode,
    }
}

fn to_layout(layout: StageHalves) -> rule::Layout {
    match layout {
        StageHalves::Whole => rule::Layout::Whole,
        StageHalves::Split => rule::Layout::Split,
        StageHalves::Controls => rule::Layout::Controls,
    }
}

fn to_state(state: StageInputState) -> rule::StageInputState {
    rule::StageInputState {
        layout: to_layout(state.layout),
        is_typing: state.is_typing,
        shows_gamepad: state.shows_gamepad,
        returns_to_typing: state.returns_to_typing,
    }
}

fn from_state(state: rule::StageInputState) -> StageInputState {
    StageInputState {
        layout: match state.layout {
            rule::Layout::Whole => StageHalves::Whole,
            // Android has no fold that holds the stage in two halves.
            rule::Layout::Split | rule::Layout::Fold => StageHalves::Split,
            rule::Layout::Controls => StageHalves::Controls,
        },
        is_typing: state.is_typing,
        shows_gamepad: state.shows_gamepad,
        returns_to_typing: state.returns_to_typing,
    }
}

/// The buttons in their order, for a stage `width` dp wide that is in two halves or can be.
#[uniffi::export]
pub fn stage_input_buttons(has_halves: bool, width: f64) -> Vec<StageInputButton> {
    rule::buttons(has_halves, width).into_iter().map(from_button).collect()
}

/// What is below the window, or in its place in Headless Mode.
#[uniffi::export]
pub fn stage_input_panel(state: StageInputState) -> StageInputButton {
    from_button(to_state(state).panel())
}

#[uniffi::export]
pub fn stage_input_is_on(state: StageInputState, button: StageInputButton) -> bool {
    to_state(state).is_on(to_button(button))
}

#[uniffi::export]
pub fn stage_input_pressing(state: StageInputState, button: StageInputButton) -> StageInputState {
    from_state(to_state(state).pressing(to_button(button)))
}

/// The stage came into `layout`, by a button or by itself.
#[uniffi::export]
pub fn stage_input_moved(state: StageInputState, layout: StageHalves) -> StageInputState {
    from_state(to_state(state).moved(to_layout(layout)))
}

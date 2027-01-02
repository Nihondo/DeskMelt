//! What the stage types, points and plays with on this device, and what its three buttons make of it (G-121, I-77 / A-80):
//! a lit button is what is shown now, and pressed again it goes. The Swift side is `DMInput/StageInputState.swift`; both are
//! checked against `Tests/Fixtures/stage/stage-input-state.json`.

/// How the stage is laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// The window over the whole stage.
    Whole,
    /// Handheld Mode, as the user asked: the window above, one of the three below.
    Split,
    /// Handheld Mode at the fold of the screen, which the user cannot leave.
    Fold,
    /// Headless Mode: one of the three, and no picture.
    Controls,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    /// This device's own keyboard, with the text bar.
    DeviceKeyboard,
    /// The drawn keyboard with the trackpad.
    KeyboardTrackpad,
    /// The on-screen game pad.
    Gamepad,
    /// The menu's row "Handheld Mode", which is on whatever the lower half shows.
    HandheldMode,
}

// parity: P-stage-input-state
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StageInputState {
    pub layout: Layout,
    /// This device's keyboard types.
    pub is_typing: bool,
    /// The app shows the on-screen game pad.
    pub shows_gamepad: bool,
    /// This device's keyboard was up when the two halves came, and comes back after them.
    pub returns_to_typing: bool,
}

/// The least width of a stage whose bar has the game pad's button: a phone held upright has the menu's row only.
pub const GAMEPAD_MINIMUM_WIDTH: f64 = 480.0;

/// The buttons in their order. `has_halves`: the stage is in two halves or has the room for them.
pub fn buttons(has_halves: bool, width: f64) -> Vec<Button> {
    if has_halves {
        vec![Button::DeviceKeyboard, Button::KeyboardTrackpad, Button::Gamepad]
    } else if width >= GAMEPAD_MINIMUM_WIDTH {
        vec![Button::DeviceKeyboard, Button::Gamepad]
    } else {
        vec![Button::DeviceKeyboard]
    }
}

impl StageInputState {
    /// What is below the window, or in its place in Headless Mode.
    pub fn panel(&self) -> Button {
        if self.shows_gamepad {
            Button::Gamepad
        } else if self.is_typing {
            Button::DeviceKeyboard
        } else {
            Button::KeyboardTrackpad
        }
    }

    pub fn is_on(&self, button: Button) -> bool {
        match (self.layout, button) {
            (Layout::Whole, Button::DeviceKeyboard) => self.is_typing,
            (Layout::Whole, Button::Gamepad) => self.shows_gamepad,
            (Layout::Whole, _) => false,
            (layout, Button::HandheldMode) => layout != Layout::Controls,
            _ => self.panel() == button,
        }
    }

    pub fn pressing(self, button: Button) -> Self {
        let mut next = self;
        match self.layout {
            Layout::Whole => match button {
                // Both can be over the window at once.
                Button::DeviceKeyboard => {
                    next.is_typing = !self.is_typing;
                    next.returns_to_typing = false;
                }
                Button::Gamepad => next.shows_gamepad = !self.shows_gamepad,
                Button::KeyboardTrackpad | Button::HandheldMode => {
                    next = self.moved(Layout::Split);
                    next.shows_gamepad = false;
                }
            },
            Layout::Split if self.is_on(button) => {
                // The keyboard that is put away here does not come back in one piece.
                if button == Button::DeviceKeyboard {
                    next.returns_to_typing = false;
                }
                next.show(Button::KeyboardTrackpad);
                next = next.moved(Layout::Whole);
            }
            _ if button == Button::HandheldMode => {}
            Layout::Fold if self.is_on(button) => next.show(Button::KeyboardTrackpad),
            _ => next.show(button),
        }
        next
    }

    /// The stage came into two halves or left them, by a button or by itself (a fold, a stage that got too small): a device that
    /// types with its own keyboard comes in with the drawn one, and has its own again when it leaves.
    pub fn moved(self, layout: Layout) -> Self {
        let mut next = Self { layout, ..self };
        match (self.layout == Layout::Whole, layout == Layout::Whole) {
            (true, false) => {
                next.returns_to_typing = self.returns_to_typing || self.is_typing;
                next.is_typing = false;
            }
            (false, true) => {
                next.is_typing = self.is_typing || self.returns_to_typing;
                next.returns_to_typing = false;
            }
            _ => {}
        }
        next
    }

    fn show(&mut self, panel: Button) {
        self.is_typing = panel == Button::DeviceKeyboard;
        self.shows_gamepad = panel == Button::Gamepad;
    }
}

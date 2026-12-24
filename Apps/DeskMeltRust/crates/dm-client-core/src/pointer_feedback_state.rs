//! What the ring around a finger (or the trackpad cursor) shows while the mode of a touch changes
//! (`DMInput/PointerFeedbackState.swift`): a finger resting where it might become a long press, the long press itself
//! (lifting now right-clicks, moving now drags), and the drag. Android's `StageFeedback` goes through it; both pass
//! `Tests/Fixtures/input/pointer-feedback-state.json`.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    /// Nothing to show.
    #[default]
    Idle,
    /// A finger went down and may become a long press: the ring fills up.
    Progressing,
    /// The long press happened: lifting in place right-clicks, moving drags.
    Armed,
    /// The button is held down and the ring follows.
    Dragging,
}

/// How a touch ended, which tells how the ring leaves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    /// Nothing came of it (the finger moved on to scroll, a second finger came, or it lifted before the long press).
    Cancelled,
    /// A long press lifted in place: a right click.
    RightClick,
    /// A drag ended and the button went up.
    DragEnded,
}

// parity: P-pointer-feedback-state
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PointerFeedbackState {
    pub phase: Phase,
}

impl PointerFeedbackState {
    /// A finger went down.
    pub fn touch_started(&mut self) {
        self.phase = Phase::Progressing;
    }

    /// The finger moved on (a scroll or a cursor move began) or a second finger came: it is not a long press.
    pub fn touch_moved_on(&mut self) {
        if self.phase == Phase::Progressing {
            self.phase = Phase::Idle;
        }
    }

    /// The long press was recognized.
    pub fn long_press_recognized(&mut self) {
        if matches!(self.phase, Phase::Progressing | Phase::Idle) {
            self.phase = Phase::Armed;
        }
    }

    /// The button went down: after a long press and a move, or after a tap and a drag in trackpad mode.
    pub fn drag_started(&mut self) {
        self.phase = Phase::Dragging;
    }

    /// The finger lifted or the touch was cancelled.
    pub fn touch_ended(&mut self) -> Ending {
        let ending = match self.phase {
            Phase::Armed => Ending::RightClick,
            Phase::Dragging => Ending::DragEnded,
            Phase::Idle | Phase::Progressing => Ending::Cancelled,
        };
        self.phase = Phase::Idle;
        ending
    }

    /// Everything is dropped (the mode changed, the view went away).
    pub fn reset(&mut self) {
        self.phase = Phase::Idle;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn phase_name(phase: Phase) -> &'static str {
        match phase {
            Phase::Idle => "idle",
            Phase::Progressing => "progressing",
            Phase::Armed => "armed",
            Phase::Dragging => "dragging",
        }
    }

    fn ending_name(ending: Ending) -> &'static str {
        match ending {
            Ending::Cancelled => "cancelled",
            Ending::RightClick => "rightClick",
            Ending::DragEnded => "dragEnded",
        }
    }

    /// Every sequence the Swift `PointerFeedbackStateTests` write: the phase after each call and `touch_ended`'s answer.
    #[test]
    fn the_shared_fixture() {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/input/pointer-feedback-state.json");
        let fixture: serde_json::Value = serde_json::from_str(text).unwrap();
        let cases = fixture["cases"].as_array().unwrap();
        assert_eq!(cases.len(), 6 + 36 + 216);
        for case in cases {
            let mut state = PointerFeedbackState::default();
            let steps = case["steps"].as_array().unwrap();
            for (index, step) in steps.iter().enumerate() {
                let mut ending = None;
                match step.as_str().unwrap() {
                    "touchStarted" => state.touch_started(),
                    "touchMovedOn" => state.touch_moved_on(),
                    "longPressRecognized" => state.long_press_recognized(),
                    "dragStarted" => state.drag_started(),
                    "touchEnded" => ending = Some(ending_name(state.touch_ended())),
                    "reset" => state.reset(),
                    other => panic!("unknown step {other}"),
                }
                assert_eq!(phase_name(state.phase), case["phases"][index].as_str().unwrap(), "{steps:?} at {index}");
                assert_eq!(ending, case["endings"][index].as_str(), "{steps:?} at {index}");
            }
        }
    }
}

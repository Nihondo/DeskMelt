//! The ring around a finger and the long press ring of the settings, for Kotlin (`PointerFeedback.kt`,
//! `LongPressRingPreview.kt`): the rules are `dm_client_core::pointer_feedback_state` (P-pointer-feedback-state) and
//! `dm_client_core::long_press_ring_preview` (P-long-press-ring-preview), shared with the iPad. Kotlin keeps only the
//! Compose state (the phase, where the ring is, the counters that start the animations) and the drawing.
use dm_client_core::long_press_ring_preview;
use dm_client_core::pointer_feedback_state::{Ending, Phase, PointerFeedbackState};

/// What the ring shows: nothing, a finger resting that may become a long press, the long press, the drag.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum FeedbackPhase {
    Idle,
    Progressing,
    Armed,
    Dragging,
}

/// How a touch ended, which tells how the ring leaves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum FeedbackEnding {
    Cancelled,
    RightClick,
    DragEnded,
}

/// What happened to the touch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum FeedbackStep {
    /// A finger went down.
    TouchStarted,
    /// It moved on to scroll, or a second finger came: it is not a long press.
    TouchMovedOn,
    LongPressRecognized,
    /// The button went down: after a long press and a move, or after a tap and a drag in trackpad mode.
    DragStarted,
    Reset,
}

impl From<FeedbackPhase> for Phase {
    fn from(phase: FeedbackPhase) -> Self {
        match phase {
            FeedbackPhase::Idle => Phase::Idle,
            FeedbackPhase::Progressing => Phase::Progressing,
            FeedbackPhase::Armed => Phase::Armed,
            FeedbackPhase::Dragging => Phase::Dragging,
        }
    }
}

impl From<Phase> for FeedbackPhase {
    fn from(phase: Phase) -> Self {
        match phase {
            Phase::Idle => FeedbackPhase::Idle,
            Phase::Progressing => FeedbackPhase::Progressing,
            Phase::Armed => FeedbackPhase::Armed,
            Phase::Dragging => FeedbackPhase::Dragging,
        }
    }
}

/// The phase after `step`.
#[uniffi::export]
pub fn feedback_phase_after(phase: FeedbackPhase, step: FeedbackStep) -> FeedbackPhase {
    let mut state = PointerFeedbackState { phase: phase.into() };
    match step {
        FeedbackStep::TouchStarted => state.touch_started(),
        FeedbackStep::TouchMovedOn => state.touch_moved_on(),
        FeedbackStep::LongPressRecognized => state.long_press_recognized(),
        FeedbackStep::DragStarted => state.drag_started(),
        FeedbackStep::Reset => state.reset(),
    }
    state.phase.into()
}

/// How a touch in `phase` ends when the finger lifts (the phase is idle afterwards).
#[uniffi::export]
pub fn feedback_ending(phase: FeedbackPhase) -> FeedbackEnding {
    match (PointerFeedbackState { phase: phase.into() }).touch_ended() {
        Ending::Cancelled => FeedbackEnding::Cancelled,
        Ending::RightClick => FeedbackEnding::RightClick,
        Ending::DragEnded => FeedbackEnding::DragEnded,
    }
}

/// How much of the settings' long press ring is closed (0…1) `elapsed` seconds into its animation.
#[uniffi::export]
pub fn long_press_ring_progress(elapsed: f64, duration: f64) -> f64 {
    long_press_ring_preview::progress(elapsed, duration)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_press_once_armed_stays_armed_and_lifts_as_a_right_click() {
        let phase = feedback_phase_after(FeedbackPhase::Idle, FeedbackStep::TouchStarted);
        let phase = feedback_phase_after(phase, FeedbackStep::LongPressRecognized);
        assert_eq!(phase, FeedbackPhase::Armed);
        assert_eq!(feedback_phase_after(phase, FeedbackStep::TouchMovedOn), FeedbackPhase::Armed);
        assert_eq!(feedback_ending(phase), FeedbackEnding::RightClick);
        assert_eq!(feedback_phase_after(FeedbackPhase::Dragging, FeedbackStep::LongPressRecognized), FeedbackPhase::Dragging);
        assert_eq!(feedback_ending(FeedbackPhase::Idle), FeedbackEnding::Cancelled);
        assert_eq!(long_press_ring_progress(0.25, 0.5), 0.5);
    }
}

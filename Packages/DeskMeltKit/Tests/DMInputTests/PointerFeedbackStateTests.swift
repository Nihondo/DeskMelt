import Foundation
import Testing
@testable import DMInput

@Suite struct PointerFeedbackStateTests {
    @Test func aLongPressLiftedInPlaceIsARightClick() {
        var state = PointerFeedbackState()
        #expect(state.phase == .idle)
        state.touchStarted()
        #expect(state.phase == .progressing)
        state.longPressRecognized()
        #expect(state.phase == .armed)
        #expect(state.touchEnded() == .rightClick)
        #expect(state.phase == .idle)
    }

    @Test func movingAfterALongPressDrags() {
        var state = PointerFeedbackState()
        state.touchStarted()
        state.longPressRecognized()
        state.dragStarted()
        #expect(state.phase == .dragging)
        #expect(state.touchEnded() == .dragEnded)
        #expect(state.phase == .idle)
    }

    @Test func aFingerThatMovesOnOrLiftsEarlyIsNotALongPress() {
        var state = PointerFeedbackState()
        state.touchStarted()
        state.touchMovedOn()
        #expect(state.phase == .idle)
        state.touchStarted()
        #expect(state.touchEnded() == .cancelled)
        #expect(state.phase == .idle)
    }

    @Test func movingOnDoesNotEndALongPressOrADrag() {
        var state = PointerFeedbackState()
        state.touchStarted()
        state.longPressRecognized()
        state.touchMovedOn()
        #expect(state.phase == .armed)
        state.dragStarted()
        state.touchMovedOn()
        #expect(state.phase == .dragging)
    }

    @Test func aTapThenADragInTrackpadModeIsADragWithoutALongPress() {
        var state = PointerFeedbackState()
        state.touchStarted()
        state.dragStarted()
        #expect(state.phase == .dragging)
        #expect(state.touchEnded() == .dragEnded)
    }

    @Test func aLongPressNeedsNoPriorProgress() {
        // The long press can be recognized before the ring was started (a touch that began over something else).
        var state = PointerFeedbackState()
        state.longPressRecognized()
        #expect(state.phase == .armed)
        #expect(state.touchEnded() == .rightClick)
    }

    /// `Tests/Fixtures/input/pointer-feedback-state.json` (P-pointer-feedback-state): every sequence of up to three calls
    /// from a fresh state, with the phase after each call and what `touchEnded` returned; `dm-client-core/src/
    /// pointer_feedback_state.rs` passes it too.
    @Test func theSharedFixture() throws {
        let steps = ["touchStarted", "touchMovedOn", "longPressRecognized", "dragStarted", "touchEnded", "reset"]
        var sequences: [[String]] = [[]]
        var cases: [[String: Any]] = []
        for _ in 1...3 {
            sequences = sequences.flatMap { sequence in steps.map { sequence + [$0] } }
            for sequence in sequences {
                var state = PointerFeedbackState()
                var phases: [String] = []
                var endings: [Any] = []
                for step in sequence {
                    var ending: Any = NSNull()
                    switch step {
                    case "touchStarted": state.touchStarted()
                    case "touchMovedOn": state.touchMovedOn()
                    case "longPressRecognized": state.longPressRecognized()
                    case "dragStarted": state.dragStarted()
                    case "touchEnded": ending = Self.name(state.touchEnded())
                    default: state.reset()
                    }
                    phases.append(state.phase.rawValue)
                    endings.append(ending)
                }
                cases.append(["steps": sequence, "phases": phases, "endings": endings])
            }
        }
        try VirtualGamepadFixture.check(["cases": cases], file: "pointer-feedback-state.json")
    }

    private static func name(_ ending: PointerFeedbackState.Ending) -> String {
        switch ending {
        case .cancelled: "cancelled"
        case .rightClick: "rightClick"
        case .dragEnded: "dragEnded"
        }
    }

    @Test func resetDropsEverything() {
        var state = PointerFeedbackState()
        state.touchStarted()
        state.longPressRecognized()
        state.dragStarted()
        state.reset()
        #expect(state.phase == .idle)
        #expect(state.touchEnded() == .cancelled)
    }
}

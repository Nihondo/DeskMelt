/// What the ring around a finger (or the trackpad cursor) shows while the mode of a touch changes: a finger resting where
/// it might become a long press, the long press itself (lifting now right-clicks, moving now drags), and the drag.
/// Android has the same rule in Rust (`dm-client-core/src/pointer_feedback_state.rs`); both pass `Tests/Fixtures/input/pointer-feedback-state.json`.
// parity: P-pointer-feedback-state
public struct PointerFeedbackState: Equatable, Sendable {
    public enum Phase: String, Equatable, Sendable {
        /// Nothing to show.
        case idle
        /// A finger went down and may become a long press: the ring fills up.
        case progressing
        /// The long press happened: lifting in place right-clicks, moving drags.
        case armed
        /// The button is held down and the ring follows.
        case dragging
    }

    /// How a touch ended, which tells how the ring leaves.
    public enum Ending: Equatable, Sendable {
        /// Nothing came of it (the finger moved on to scroll, a second finger came, or it lifted before the long press).
        case cancelled
        /// A long press lifted in place: a right click.
        case rightClick
        /// A drag ended and the button went up.
        case dragEnded
    }

    public private(set) var phase = Phase.idle

    public init() {}

    /// A finger went down.
    public mutating func touchStarted() { phase = .progressing }

    /// The finger moved on (a scroll or a cursor move began) or a second finger came: it is not a long press.
    public mutating func touchMovedOn() {
        if phase == .progressing { phase = .idle }
    }

    /// The long press was recognized.
    public mutating func longPressRecognized() {
        if phase == .progressing || phase == .idle { phase = .armed }
    }

    /// The button went down: after a long press and a move, or after a tap and a drag in trackpad mode.
    public mutating func dragStarted() { phase = .dragging }

    /// The finger lifted or the touch was cancelled.
    public mutating func touchEnded() -> Ending {
        defer { phase = .idle }
        switch phase {
        case .armed: return .rightClick
        case .dragging: return .dragEnded
        case .idle, .progressing: return .cancelled
        }
    }

    /// Everything is dropped (the mode changed, the view went away).
    public mutating func reset() { phase = .idle }
}

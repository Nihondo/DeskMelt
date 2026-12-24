/// The ring that closes while a finger stays down (`PointerFeedbackView` on the iPad, `PointerFeedback.kt` on Android), as the
/// settings show it for the chosen long press time: it fills over `duration`, stays full for a moment and starts again.
/// Android has the same rule in Rust (`dm-client-core/src/long_press_ring_preview.rs`); both pass `Tests/Fixtures/input/long-press-ring-preview.json`.
// parity: P-long-press-ring-preview
public enum LongPressRingPreview {
    /// How long the full ring stays before it empties again, in seconds.
    public static let pause = 0.7

    /// How much of the ring is closed (0…1) `elapsed` seconds into the animation, which repeats every `duration + pause`.
    public static func progress(elapsed: Double, duration: Double) -> Double {
        guard duration > 0, elapsed >= 0 else { return 0 }
        let position = elapsed.truncatingRemainder(dividingBy: duration + pause)
        return min(position / duration, 1)
    }
}

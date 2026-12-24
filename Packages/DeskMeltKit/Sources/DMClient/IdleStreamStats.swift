// parity: P-stats-idle
/// What the overlay shows once the server says it sent no frame of the stream during its last second (`serverStats`,
/// every second, also while nothing moves): no frames, no bits, no latency, the last picture size. `StreamRenderer`
/// measures only when packets arrive, so without this a still or hidden window kept its last frame rate on screen (G-78).
/// The Rust side is `dm-client-core/src/stats_idle.rs` `idle_stats`; both pass `Tests/Fixtures/client/stats-idle.json`.
enum IdleStreamStats {
    /// nil when nothing is to change: frames were sent, nothing was measured yet, or the overlay already shows the idle values.
    static func stats(previous: StreamStats?, serverSentFrames: Int) -> StreamStats? {
        guard serverSentFrames == 0, let previous else { return nil }
        let idle = StreamStats(framesPerSecond: 0, megabitsPerSecond: 0, latencyMilliseconds: nil,
                               pixelWidth: previous.pixelWidth, pixelHeight: previous.pixelHeight)
        return previous == idle ? nil : idle
    }
}

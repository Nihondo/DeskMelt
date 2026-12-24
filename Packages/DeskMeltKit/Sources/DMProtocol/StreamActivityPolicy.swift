import Foundation

// parity: P-stream-activity
/// What a server does with the frames of a stream at each `StreamActivity` level. Pure functions, so that the Mac server
/// (`StreamPipeline`) and its tests share one rule; the Windows server's `stream_activity.rs` has the same one and both
/// pass `Tests/Fixtures/server/stream-policy.json` (`activity`).
extension StreamActivity {
    /// A background stream sends a frame at most this often (seconds).
    public static let backgroundFrameInterval: TimeInterval = 0.5
    /// A suspended stream still takes a capture this often, so that the picture to send on the way back is recent.
    public static let suspendedCaptureInterval: TimeInterval = 1.0

    /// The capture interval to ask for at this level, or nil for the stream's own frame rate.
    public var captureInterval: TimeInterval? {
        switch self {
        case .active: nil
        case .background: Self.backgroundFrameInterval
        case .suspended: Self.suspendedCaptureInterval
        }
    }

    /// The level a stream runs at: a minimized window sends nothing, whatever the client asked.
    public func effective(isMinimized: Bool) -> StreamActivity {
        isMinimized ? .suspended : self
    }

    /// Whether a captured frame is kept for later instead of being encoded. A key frame that was asked for (or the first
    /// one of the stream) always goes out, so a stream that nobody watches can still be given a picture on request.
    /// - Parameters:
    ///   - secondsSinceLastSent: time since a frame last went to the encoder.
    ///   - backgroundInterval: the least time between two frames of a background stream.
    ///   - needsKeyFrame: a key frame is due.
    public func holdsFrame(secondsSinceLastSent: TimeInterval, backgroundInterval: TimeInterval = backgroundFrameInterval,
                           needsKeyFrame: Bool) -> Bool {
        guard !needsKeyFrame else { return false }
        switch self {
        case .active: return false
        case .background: return secondsSinceLastSent < backgroundInterval
        case .suspended: return true
        }
    }
}

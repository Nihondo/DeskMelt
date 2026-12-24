import Foundation

/// Decides when a stream whose capture has started but delivered nothing is given up (G-81). When replayd (the system side of
/// ScreenCaptureKit) has used up its file descriptors, `SCStream.startCapture` still succeeds but no sample ever comes: the
/// client got `streamStarted` and kept a black window. A stream fails once the screen could be captured for `timeout` seconds
/// without a sample of any status. While the screen is locked, the session is not on the console or the display sleeps, the
/// time does not count, so a window opened then is not closed.
struct CaptureStartWatch {
    /// How long the capture may stay silent while the screen can be captured.
    static let timeout: TimeInterval = 5
    /// How often the pipeline asks.
    static let checkInterval: TimeInterval = 1

    enum Verdict: Equatable {
        /// A sample came: nothing more to watch.
        case delivered
        /// Ask again after `checkInterval`.
        case waiting
        /// Give the stream up.
        case failed
    }

    /// Since when the screen could be captured without interruption; nil while it cannot.
    private var capturableSince: TimeInterval?

    /// `now` in seconds on any steady clock. The first call starts the time.
    mutating func check(hasDeliveredSample: Bool, canCapture: Bool, now: TimeInterval) -> Verdict {
        if hasDeliveredSample { return .delivered }
        guard canCapture else {
            capturableSince = nil
            return .waiting
        }
        let since = capturableSince ?? now
        capturableSince = since
        return now - since >= Self.timeout ? .failed : .waiting
    }
}

import Foundation

/// Decides when queued remote sound starts playing and which packets are dropped, so that the delay follows how
/// evenly packets arrive. `margin` is the sound that should still be queued when a packet arrives: one packet at
/// first (20 ms from ScreenCaptureKit, 10 ms from a process tap), one more after each underrun, one less after
/// `relaxSeconds` without one. Sound that stays queued beyond it
/// by a whole packet for `trimWindow` (left over from a burst after a stall) is cut one packet at a time, and more
/// than `headroom` beyond it is dropped at once, so that a hiccup does not keep the delay up.
// parity: P-audio-jitter
public struct AudioJitterPolicy: Sendable {
    public enum Decision: Sendable, Equatable {
        case schedule
        /// Schedule the packet and start (or resume) playback.
        case scheduleAndStart
        case drop
    }

    public static let maximumMargin = 0.1
    /// Sound played without an underrun before the margin shrinks by one step (30 s kept a margin raised by a few
    /// underruns at the start for minutes).
    public static let relaxSeconds = 10.0
    /// How long the queue must stay a whole packet above the margin before one packet is cut.
    public static let trimWindow = 2.0
    /// Queued sound beyond the margin and the new packet at which packets are dropped down to the margin.
    public static let headroom = 0.08
    /// Running dry and then waiting at least this long for the next packet is a pause in the sound, not an underrun.
    public static let pauseSeconds = 0.5
    /// Queued durations come from frame counts; compare them with some slack.
    private static let tolerance = 0.001

    /// Nil until the first packet tells how long packets are.
    public private(set) var margin: Double?
    public private(set) var isPlaying = false
    public private(set) var droppedPackets = 0
    public private(set) var underruns = 0
    private var isDraining = false
    /// Ran dry; counted as an underrun when the next packet arrives soon enough.
    private var ranDry = false
    private var stableSeconds = 0.0
    private var windowSeconds = 0.0
    private var windowLowest = Double.infinity

    public init(margin: Double? = nil) {
        self.margin = margin
    }

    /// `queuedSeconds`: audio scheduled but not yet played; `packetSeconds`: duration of the new packet;
    /// `sincePrevious`: time since the previous packet arrived.
    public mutating func decide(queuedSeconds: Double, packetSeconds: Double, sincePrevious: Double = 0) -> Decision {
        var margin = self.margin ?? packetSeconds
        defer { self.margin = margin }
        if ranDry {
            ranDry = false
            if sincePrevious < Self.pauseSeconds {
                underruns += 1
                margin = min(max(Self.maximumMargin, packetSeconds), margin + packetSeconds)
                stableSeconds = 0
            }
        }
        guard isPlaying else {
            guard queuedSeconds >= margin - Self.tolerance else { return .schedule }
            isPlaying = true
            startWindow()
            return .scheduleAndStart
        }
        if relax(after: packetSeconds) { margin = max(packetSeconds, margin - packetSeconds) }
        if queuedSeconds > margin + Self.headroom + Self.tolerance { isDraining = true }
        if isDraining {
            if queuedSeconds > margin + Self.tolerance {
                droppedPackets += 1
                return .drop
            }
            isDraining = false
            startWindow()
        }
        windowLowest = min(windowLowest, queuedSeconds)
        windowSeconds += packetSeconds
        if windowSeconds >= Self.trimWindow - Self.tolerance {
            let excess = windowLowest - margin
            startWindow()
            if excess >= packetSeconds - Self.tolerance {
                droppedPackets += 1
                return .drop
            }
        }
        return .schedule
    }

    /// Everything scheduled has been played.
    public mutating func underrun() {
        guard isPlaying else { return }
        isPlaying = false
        isDraining = false
        ranDry = true
    }

    /// Starts filling again; keeps the margin learned so far.
    public mutating func reset() {
        self = AudioJitterPolicy(margin: margin)
    }

    /// True when the margin may shrink by a step.
    private mutating func relax(after seconds: Double) -> Bool {
        stableSeconds += seconds
        guard stableSeconds >= Self.relaxSeconds - Self.tolerance else { return false }
        stableSeconds = 0
        return true
    }

    private mutating func startWindow() {
        windowSeconds = 0
        windowLowest = .infinity
    }
}

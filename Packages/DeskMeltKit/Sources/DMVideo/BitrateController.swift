import DMProtocol

// parity: P-bitrate
/// Adapts the encoder's bit rate to the network. Frame acknowledgements from the client give the round trip of each
/// frame; the part above the smallest recent round trip is time spent waiting in queues (Wi-Fi, a slow uplink, the
/// TCP send buffer). When that waiting grows, the bit rate drops; when it stays small, the bit rate climbs back.
/// An interval between the two thresholds neither counts towards a step up nor undoes the clear ones before it: bursty
/// content on a slow path (a changed screen every few seconds) gives such intervals now and then, and resetting on them
/// held the bit rate below its ceiling for good (W-23).
public struct BitrateController: Sendable, Equatable {
    static let congestedMilliseconds = 40.0
    private static let clearMilliseconds = 10.0
    private static let decreaseFactor = 0.7
    private static let increaseFactor = 1.15
    /// Below `minimumBitRate` (only reached on a path slower than 1 Mbps) the rate climbs back faster: at 250 kbps the
    /// encoder dropped most frames of a busy window (2 or 3 a second in a macOS VM), and steps of 1.15 took 30 s to get back
    /// to 1 Mbps after the path was free again (M-09).
    private static let increaseFactorBelowMinimum = 1.5
    private static let clearIntervalsBeforeIncrease = 3
    public static let minimumBitRate = 1_000_000
    /// The lowest the rate drops under congestion. Below `minimumBitRate`: on a path slower than 1 Mbps a floor of 1 Mbps
    /// still sent more than the path carried, and the delay grew to 8 s at 96 KiB/s (M-09).
    public static let floorBitRate = 250_000

    public private(set) var bitRate: Int
    /// Upper bound: the recommended rate for the current resolution.
    public private(set) var maximumBitRate: Int
    private var clearIntervals = 0

    /// The ceiling for a stream: the rate recommended for its resolution, halved for low quality.
    public static func maximum(recommended: Int, priority: StreamPriority) -> Int {
        priority == .lowQuality ? max(minimumBitRate, recommended / 2) : recommended
    }

    public init(maximumBitRate: Int) {
        self.maximumBitRate = maximumBitRate
        bitRate = maximumBitRate
    }

    /// A new resolution changes the ceiling; the current rate is kept unless it is above it.
    public mutating func setMaximum(_ maximum: Int) {
        maximumBitRate = maximum
        bitRate = min(bitRate, maximum)
    }

    /// Feeds one interval's queueing delay (milliseconds, `AckTracker.takeQueueDelay`). Returns true when the bit rate changed.
    public mutating func update(queueDelayMilliseconds delay: Double?) -> Bool {
        guard let delay else { return false }
        let previous = bitRate
        if delay > Self.congestedMilliseconds {
            clearIntervals = 0
            bitRate = max(Self.floorBitRate, Int(Double(bitRate) * Self.decreaseFactor))
        } else if delay < Self.clearMilliseconds {
            clearIntervals += 1
            if clearIntervals >= Self.clearIntervalsBeforeIncrease {
                clearIntervals = 0
                let factor = bitRate < Self.minimumBitRate ? Self.increaseFactorBelowMinimum : Self.increaseFactor
                bitRate = min(maximumBitRate, Int(Double(bitRate) * factor))
            }
        }
        return bitRate != previous
    }
}

/// Keeps the smallest round trip seen recently (the path's base delay) and the frames not yet acknowledged.
/// Times are seconds on any monotonic clock.
///
/// The queueing delay of a frame is its round trip above the base, less the time the frame itself takes on the path:
/// a large frame (a changed screen, a key frame) needs `bytes / speed` on a slow path even when nothing else waits, and
/// counting that as congestion pulled the bit rate down to its floor on an idle 8 Mbps path (W-23). The path's speed is
/// the fastest a large frame went during the last ten seconds; time spent behind other frames is left in, so a path that
/// cannot carry what is sent still lowers the bit rate. A large frame's speed is worked out against the current base
/// each time, not the base when it was acknowledged: at the start of a stream the first key frame is the only round
/// trip known, and measured against it the second key frame looked like 13 Mbps on an 8 Mbps path for ten seconds. Frames sent with `isSample` false (refinements) teach the base
/// and the speed but are no delay samples.
///
/// An interval's queueing delay is its smallest sample: a path that cannot carry what is sent (more video than it
/// takes, or other traffic) delays every frame, while a small frame that only waited behind one large frame sent just
/// before it is not congestion; on windows-pc a 45-byte frame 16 ms after an 89 KB one waited 90 ms and the average of the
/// two still pulled the bit rate down (W-23).
public struct AckTracker: Sendable {
    private static let baseWindow: Double = 10
    private static let lostAfter: Double = 1
    /// Smaller frames say little about the path's speed (their time is mostly the base round trip).
    public static let speedSampleBytes = 16_384
    /// When the base is a large frame's round trip (no small frame got through faster during the last ten seconds), a
    /// large frame closer to it than this (seconds) gives no speed: the difference is jitter, and dividing by it made the
    /// path look like gigabits per second for ten seconds. Below the clear threshold of `BitrateController` it could not
    /// tell queueing from serialization anyway.
    private static let minimumSpeedGap: Double = 0.010
    /// When the base is a small frame's round trip, a large frame's time above it is its own time on the path, also
    /// below 10 ms: a 50 KB frame takes 8 ms at 50 Mbps, and leaving it out left the path's speed unknown until a delayed
    /// frame measured itself and its delay was taken for its own time (review of f1bbcef..f1c51b2, 2026-12-04). Only a
    /// rounding difference (the same round trip twice) is left out.
    private static let minimumSpeedGapAboveSmallFrame: Double = 0.000_1

    private struct SentFrame: Sendable {
        var time: Double
        var bytes: Int
        var isSample: Bool
    }

    private var sent: [UInt32: SentFrame] = [:]
    /// The frames acknowledged during the last ten seconds.
    private var roundTrips: [(time: Double, value: Double, isSmall: Bool)] = []
    /// The large frames acknowledged during the last ten seconds.
    private var speeds: [(time: Double, bits: Double, roundTrip: Double)] = []
    /// The smallest delay sample (milliseconds) since `takeQueueDelay`.
    private var smallestDelay: Double?
    /// When the last acknowledgement arrived, of any frame.
    private var lastAcknowledgement: Double?

    public init() {}

    public var unacknowledged: Int { sent.count }

    /// Smallest round trip (seconds) during the last ten seconds.
    public var baseRoundTrip: Double? { roundTrips.map(\.value).min() }

    /// The path's speed (bits per second): the fastest large frame of the last ten seconds, nil without one.
    public var pathBitsPerSecond: Double? {
        guard let base = baseRoundTrip else { return nil }
        // The base is a small frame's round trip (below `speedSampleBytes`).
        let isBaseSmallFrame = roundTrips.contains { $0.isSmall && $0.value == base }
        let minimumGap = isBaseSmallFrame ? Self.minimumSpeedGapAboveSmallFrame : Self.minimumSpeedGap
        return speeds.filter { $0.roundTrip - base >= minimumGap }.map { $0.bits / ($0.roundTrip - base) }.max()
    }

    public mutating func didSend(_ sequence: UInt32, at time: Double, bytes: Int = 0, isSample: Bool = true) {
        sent[sequence] = SentFrame(time: time, bytes: bytes, isSample: isSample)
    }

    /// Records an acknowledgement; frames sent before it that were never acknowledged count as handled too. Returns the
    /// frame's delay sample (milliseconds), nil when it is none (unknown frame, no base yet, a refinement).
    @discardableResult
    public mutating func didAcknowledge(_ sequence: UInt32, at time: Double) -> Double? {
        lastAcknowledgement = time
        guard let frame = sent.removeValue(forKey: sequence) else { return nil }
        sent = sent.filter { $0.value.time > frame.time }
        let roundTrip = time - frame.time
        roundTrips.append((time, roundTrip, frame.bytes < Self.speedSampleBytes))
        roundTrips.removeAll { time - $0.time > Self.baseWindow }
        speeds.removeAll { time - $0.time > Self.baseWindow }
        if frame.bytes >= Self.speedSampleBytes {
            speeds.append((time, Double(frame.bytes) * 8, roundTrip))
        }
        guard let base = baseRoundTrip else { return nil }
        let aboveBase = roundTrip - base
        guard frame.isSample else { return nil }
        let ownTime = pathBitsPerSecond.map { Double(frame.bytes) * 8 / $0 } ?? 0
        let delay = max(0, aboveBase - ownTime) * 1000
        smallestDelay = min(smallestDelay ?? delay, delay)
        return delay
    }

    /// Drops frames that were never acknowledged within a second and their own time on the path, so a lost
    /// acknowledgement cannot stall the stream; but only when no acknowledgement at all came during that second and the
    /// time the largest frame on its way needs on the path, counted from the later of the last acknowledgement and the
    /// oldest frame on its way (after a pause the last acknowledgement is old, and before the first there is none). On a
    /// path slower than the video every frame takes more than a second while acknowledgements keep coming (one 175 KB
    /// frame takes 1.8 s at 96 KiB/s), and dropping those frames let the stream send past its window into the TCP
    /// buffer: the delay grew to 11 s at 96 KiB/s (M-09).
    public mutating func expire(at time: Double) {
        guard let oldest = sent.values.map(\.time).min() else { return }
        let speed = pathBitsPerSecond
        let ownTime = { (bytes: Int) in speed.map { Double(bytes) * 8 / $0 } ?? 0 }
        let largest = sent.values.map(\.bytes).max() ?? 0
        let silentSince = lastAcknowledgement.map { max($0, oldest) } ?? oldest
        if time - silentSince < Self.lostAfter + ownTime(largest) { return }
        sent = sent.filter { time - $0.value.time < Self.lostAfter + ownTime($0.value.bytes) }
    }

    /// Frames allowed on the way: enough to cover the base round trip at `frameRate`, plus two, and at least four.
    public func limit(frameRate: Int) -> Int {
        let roundTrip = baseRoundTrip ?? 0.05
        return max(4, Int((roundTrip * Double(frameRate)).rounded(.up)) + 2)
    }

    /// The queueing delay (milliseconds) since the last call: the smallest sample. Without a sample, the oldest frame
    /// still on its way gives a lower bound when it has waited longer than congestion: on a slow path a frame can take more
    /// than the whole interval, and an interval without a sample changed nothing, so the bit rate stayed where it was
    /// (M-09). A shorter wait proves nothing and is no sample: counted as a clear interval it would raise the rate.
    public mutating func takeQueueDelay(at time: Double) -> Double? {
        defer { smallestDelay = nil }
        return smallestDelay ?? pendingDelay(at: time)
    }

    /// The oldest frame on its way that is a sample: its wait beyond the base and its own time on the path
    /// (milliseconds), nil unless it is above the congestion threshold.
    private func pendingDelay(at time: Double) -> Double? {
        guard let base = baseRoundTrip,
              let oldest = sent.values.filter(\.isSample).min(by: { $0.time < $1.time }) else { return nil }
        let ownTime = pathBitsPerSecond.map { Double(oldest.bytes) * 8 / $0 } ?? 0
        let delay = (time - oldest.time - base - ownTime) * 1000
        return delay > BitrateController.congestedMilliseconds ? delay : nil
    }
}

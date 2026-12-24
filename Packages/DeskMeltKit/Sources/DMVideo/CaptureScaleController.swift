import DMProtocol

// parity: P-capture-scale
/// Chooses the capture scale (pixels per point) of a stream. Encoding time grows with the pixel count, so large
/// Retina windows can outrun the encoder (Phase 4 measurements: about 2.2 ms per megapixel on M4 HEVC low-latency).
///
/// - The scale never exceeds `limit`: the smallest of the client display's scale, the server display's scale and
///   the server's own cap (Intel Macs encode at 1x).
/// - Scales come in steps (2x, 1.5x, 1x) so that changes, which restart the encoder with a key frame, stay rare. The
///   server display's own scale between them (`nativeScale`: a 125 % or 175 % Windows monitor; a Mac display is 1x or
///   2x) is a step too, so that the picture can be the window's own pixels without any scaling (W-124).
/// - With `.smoothness`, the scale drops a step when encoding takes longer than 1.2 frames for two seconds, and rises
///   a step when the next step is predicted to take under 0.75 frames for five seconds. With `.sharpness` the scale
///   stays at the limit, with `.lowQuality` at 1x.
public struct CaptureScaleController: Sendable, Equatable {
    public static let steps: [Double] = [2, 1.5, 1]

    private static let overloadRatio = 1.2
    private static let headroomRatio = 0.75
    private static let intervalsBeforeDown = 2
    private static let intervalsBeforeUp = 5
    private static let settlingIntervals = 2
    /// Intervals with fewer encoded frames say little about encoding time (the window is mostly idle).
    private static let minimumFrames = 10

    public private(set) var scale: Double
    public private(set) var limit: Double
    public private(set) var priority: StreamPriority
    /// The scale of the display the server captures from.
    public let nativeScale: Double
    private let frameMilliseconds: Double
    private var overloadedIntervals = 0
    private var headroomIntervals = 0
    private var settling = 0

    public init(limit: Double, priority: StreamPriority, frameRate: Int, nativeScale: Double = 1) {
        self.limit = limit
        self.priority = priority
        self.nativeScale = nativeScale
        frameMilliseconds = 1000 / Double(max(frameRate, 1))
        scale = Self.highestStep(in: Self.steps(including: nativeScale), atMost: Self.effectiveLimit(limit, priority: priority))
    }

    /// Updates the limit or priority. Returns true when the scale changed.
    /// A new limit starts again from its highest step; switching to smoothness keeps the current scale, except from low
    /// quality.
    public mutating func setLimit(_ limit: Double, priority: StreamPriority) -> Bool {
        let limitChanged = limit != self.limit
        let leavesLowQuality = self.priority == .lowQuality && priority != .lowQuality
        self.limit = limit
        self.priority = priority
        guard limitChanged || leavesLowQuality || priority != .smoothness else { return false }
        return change(to: Self.highestStep(in: availableSteps, atMost: Self.effectiveLimit(limit, priority: priority)))
    }

    /// Feeds one statistics interval. Returns true when the scale changed.
    public mutating func update(averageEncodeMilliseconds: Double, encodedFrames: Int) -> Bool {
        guard priority == .smoothness else { return false }
        if settling > 0 {
            settling -= 1
            return false
        }
        guard encodedFrames >= Self.minimumFrames else { return false }

        if averageEncodeMilliseconds > frameMilliseconds * Self.overloadRatio {
            overloadedIntervals += 1
            headroomIntervals = 0
            if overloadedIntervals >= Self.intervalsBeforeDown, let lower = availableSteps.first(where: { $0 < scale }) {
                return change(to: lower)
            }
            return false
        }
        overloadedIntervals = 0
        if let higher = availableSteps.last(where: { $0 > scale }), higher <= limit + 0.01 {
            let predicted = averageEncodeMilliseconds * (higher / scale) * (higher / scale)
            if predicted < frameMilliseconds * Self.headroomRatio {
                headroomIntervals += 1
                if headroomIntervals >= Self.intervalsBeforeUp { return change(to: higher) }
                return false
            }
        }
        headroomIntervals = 0
        return false
    }

    private mutating func change(to newScale: Double) -> Bool {
        overloadedIntervals = 0
        headroomIntervals = 0
        guard newScale != scale else { return false }
        scale = newScale
        settling = Self.settlingIntervals
        return true
    }

    private static func effectiveLimit(_ limit: Double, priority: StreamPriority) -> Double {
        priority == .lowQuality ? min(limit, 1) : limit
    }

    /// The steps, highest first: `steps`, and the native scale when it lies between them.
    private var availableSteps: [Double] { Self.steps(including: nativeScale) }

    static func steps(including native: Double) -> [Double] {
        let isBetween = native > 1 + 0.01 && native < 2 - 0.01
        guard isBetween, steps.allSatisfy({ abs($0 - native) > 0.01 }) else { return steps }
        return (steps + [native]).sorted(by: >)
    }

    static func highestStep(in steps: [Double], atMost limit: Double) -> Double {
        steps.first { $0 <= limit + 0.01 } ?? steps[steps.count - 1]
    }
}

import Darwin

/// Monotonic clock in nanoseconds. Same time base as `mach_absolute_time` and the CoreMedia host clock,
/// so ScreenCaptureKit presentation times can be compared with it directly.
public enum HostClock {
    public static func now() -> UInt64 {
        clock_gettime_nsec_np(CLOCK_UPTIME_RAW)
    }
}

/// Estimates `serverClock - clientClock` from ping/pong exchanges.
/// The sample with the shortest round trip is trusted most, because its midpoint error is the smallest.
public struct ClockOffsetEstimator: Sendable {
    private struct Sample {
        var roundTrip: Int64
        var offset: Int64
    }

    private var samples: [Sample] = []
    private let capacity: Int

    public init(capacity: Int = 16) {
        self.capacity = capacity
    }

    public mutating func add(clientSent: UInt64, serverTime: UInt64, clientReceived: UInt64) {
        guard clientReceived >= clientSent else { return }
        let roundTrip = Int64(clientReceived - clientSent)
        let midpoint = Int64(clientSent) + roundTrip / 2
        samples.append(Sample(roundTrip: roundTrip, offset: Int64(serverTime) - midpoint))
        if samples.count > capacity { samples.removeFirst(samples.count - capacity) }
    }

    /// `serverClock - clientClock` in nanoseconds, or nil before the first sample.
    public var offset: Int64? {
        samples.min { $0.roundTrip < $1.roundTrip }?.offset
    }

    /// Most recent round trip in nanoseconds.
    public var lastRoundTrip: Int64? {
        samples.last?.roundTrip
    }

    /// Converts a server timestamp to the client clock.
    public func clientTime(fromServerTime serverTime: UInt64) -> Int64? {
        offset.map { Int64(serverTime) - $0 }
    }
}

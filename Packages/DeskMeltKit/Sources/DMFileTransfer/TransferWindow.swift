import DMProtocol
import Foundation

/// How many bytes of a file transfer may be on their way at once. Video shares the connection, so the window is
/// what keeps a transfer from queueing frames behind it: it grows while acknowledgements come back as fast as
/// they ever did, and is halved when they get slower (the queue is ours), like the video bit rate does.
public struct TransferWindow: Sendable, Equatable {
    // Measured in spike S18 (2026-11-01, Windows over Wi-Fi at 1.7–3 MB/s): with the old 128 KiB floor the window sat
    // at the floor and queued 128 KiB / speed = 40–80 ms in front of the video's acknowledgements and the input
    // (round trip 48 ms median, fps 42–48 on the slow stretches). The floor is two chunks now.
    /// Bytes per file packet. The receiver takes up to `FilePacket.maxChunkSize`; small packets are what let the window
    /// be small.
    public static let chunkSize = 16 << 10
    public static let initialLimit = 128 << 10
    public static let minimumLimit = 32 << 10
    public static let maximumLimit = 8 << 20
    /// Round trips this much above the best seen mean that the data is queueing.
    public static let queueingThreshold: TimeInterval = 0.020

    public private(set) var limit: Int
    public private(set) var smallestRoundTrip: TimeInterval?
    private var isSlowStart = true
    private var lastDecrease: TimeInterval = -.infinity

    public init(limit: Int = TransferWindow.initialLimit) {
        self.limit = min(max(limit, Self.minimumLimit), Self.maximumLimit)
    }

    /// An acknowledgement of `bytes` arrived `roundTrip` seconds after the data was sent; `now` is any monotonic clock.
    public mutating func acknowledged(bytes: Int, roundTrip: TimeInterval, now: TimeInterval) {
        smallestRoundTrip = min(smallestRoundTrip ?? roundTrip, roundTrip)
        let smallest = smallestRoundTrip ?? roundTrip
        if roundTrip > smallest + Self.queueingThreshold {
            isSlowStart = false
            // Once per round trip: the acknowledgements of the queue we already had would halve it again.
            guard now - lastDecrease >= roundTrip else { return }
            lastDecrease = now
            limit = max(Self.minimumLimit, limit / 2)
        } else if isSlowStart {
            limit = min(Self.maximumLimit, limit + bytes)
        } else {
            limit = min(Self.maximumLimit, limit + Self.chunkSize)
        }
    }

    /// Whether `inFlight` more bytes may be sent.
    public func allows(inFlight: Int) -> Bool { inFlight < limit }
}

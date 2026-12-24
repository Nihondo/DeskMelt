// parity: P-decode-recovery
/// When a stream's decoder has to start over, and when to ask the server for a key frame: the policy of the Rust clients'
/// `dm_client_core::decode_recovery` (decided 2026-11-30, G-75 2-5), which both pass with
/// `Tests/Fixtures/client/decode-recovery.json`. Frames are shown in decode order (no B-frames), so a delta frame after a
/// gap would reference a frame that never arrived: the decoder starts over, a key frame is asked for at once, and delta
/// frames are skipped until one has been decoded. At most one request per `keyFrameRequestInterval`, whatever the reason.
/// Times are `HostClock` nanoseconds.
public struct StreamRecovery: Sendable {
    /// What to do with one packet.
    public struct Decision: Equatable, Sendable {
        /// Throw away what the decoder holds before the packet.
        public var resetsDecoder: Bool
        /// Feed the packet to the decoder. False while waiting for a key frame.
        public var decodes: Bool
        /// Ask for a key frame now, and why (for the log); nil when none is due.
        public var requestsKeyFrame: String?
    }

    public static let keyFrameRequestInterval: UInt64 = 500_000_000

    private var hasDecodedKeyFrame = false
    private var expectedSequence: UInt32?
    private var lastRequest: UInt64?

    public init() {}

    /// The stream is another one now (a reattach after a reconnect): the sequence starts over and a key frame is needed.
    public mutating func rebind() {
        hasDecodedKeyFrame = false
        expectedSequence = nil
    }

    /// Judges a packet by its sequence number and kind, before it is converted or decoded.
    public mutating func packet(frameSequence: UInt32, isKeyFrame: Bool, now: UInt64) -> Decision {
        var resetsDecoder = false
        var request: String?
        if let expected = expectedSequence, frameSequence != expected, !isKeyFrame {
            // A frame is missing; later delta frames would reference it.
            hasDecodedKeyFrame = false
            resetsDecoder = true
            request = self.request("a gap in the frames", now: now)
        }
        expectedSequence = frameSequence &+ 1
        if !hasDecodedKeyFrame && !isKeyFrame {
            return Decision(resetsDecoder: resetsDecoder, decodes: false,
                            requestsKeyFrame: request ?? self.request("the stream starts with a delta frame", now: now))
        }
        return Decision(resetsDecoder: resetsDecoder, decodes: true, requestsKeyFrame: request)
    }

    /// The key frame went into the decoder: delta frames may follow.
    public mutating func decodedKeyFrame() {
        hasDecodedKeyFrame = true
    }

    /// The packet could not be converted (its NAL units do not parse): only a key frame request.
    public mutating func unreadable(now: UInt64) -> String? {
        request("a frame that cannot be read", now: now)
    }

    /// The decoder refused or failed on a frame: start over from the next key frame (the caller flushes the decoder).
    public mutating func decodingFailed(now: UInt64) -> String? {
        hasDecodedKeyFrame = false
        return request("a decoding error", now: now)
    }

    private mutating func request(_ why: String, now: UInt64) -> String? {
        // A clock that went back counts as no time passed, as Rust's `saturating_duration_since` (review P3).
        if let last = lastRequest, (now >= last ? now - last : 0) < Self.keyFrameRequestInterval { return nil }
        lastRequest = now
        return why
    }
}

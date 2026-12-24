/// Audio codecs (named so as not to clash with AudioToolbox's `AudioCodec`). Opus is preferred; 16-bit PCM is the fallback where the system cannot encode Opus.
public enum AudioCodecKind: String, Codable, Sendable, CaseIterable {
    case opus
    case pcm16

    /// Identifier used in the binary audio packet header.
    public var wireValue: UInt8 {
        switch self {
        case .opus: 1
        case .pcm16: 2
        }
    }

    public init?(wireValue: UInt8) {
        guard let codec = Self.allCases.first(where: { $0.wireValue == wireValue }) else { return nil }
        self = codec
    }
}

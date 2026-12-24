/// Codecs negotiated through `hello` capabilities.
/// H.264 is the fallback for servers without hardware HEVC encoding.
public enum VideoCodec: String, Codable, Sendable, CaseIterable {
    case hevc
    case h264

    /// Identifier used in the binary video packet header.
    public var wireValue: UInt8 {
        switch self {
        case .hevc: 1
        case .h264: 2
        }
    }

    public init?(wireValue: UInt8) {
        guard let codec = Self.allCases.first(where: { $0.wireValue == wireValue }) else { return nil }
        self = codec
    }
}

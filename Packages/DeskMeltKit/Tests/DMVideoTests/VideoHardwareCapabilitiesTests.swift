import DMProtocol
import DMVideo
import Testing

struct VideoHardwareCapabilitiesTests {
    @Test func decodeSupportReturnsValidStateForAllCodecs() {
        for codec in VideoCodec.allCases {
            let support = VideoHardwareCapabilities.decodeSupport(for: codec)
            #expect(support == .hardware || support == .software)
        }
    }

    #if os(macOS)
    @Test func encodeSupportReturnsValidStateForAllCodecs() {
        for codec in VideoCodec.allCases {
            let support = VideoHardwareCapabilities.encodeSupport(for: codec)
            #expect(support == .hardwareLowLatency || support == .hardware || support == .unavailable)
        }
    }
    #endif
}

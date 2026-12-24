import DMProtocol
import Foundation
import Testing
@testable import DMVideo

/// The cases of `Tests/Fixtures/server/sps-color.json`, which `dm_core::sps_color` runs too (P-sps-color): the Mac and
/// Windows servers write the same VUI.
@Suite struct SPSColorTests {
    private static let declared = SPSColor.VideoSignal(fullRange: false, colour: SPSColor.bt709)

    private static func bytes(_ hex: String) -> [UInt8] {
        let characters = Array(hex)
        return stride(from: 0, to: characters.count, by: 2).map { UInt8(String(characters[$0...$0 + 1]), radix: 16)! }
    }

    @Test func theCasesSharedWithRust() throws {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/server/sps-color.json")
        let object = try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any]
        let cases = try #require(object?["cases"] as? [[String: Any]])
        #expect(cases.count >= 12)
        for item in cases {
            let name = item["name"] as? String ?? "?"
            let codec: VideoCodec = item["codec"] as? String == "hevc" ? .hevc : .h264
            let nal = Self.bytes(try #require(item["nal"] as? String))
            let signal = (item["signal"] as? [String: Any]).map {
                SPSColor.VideoSignal(fullRange: $0["fullRange"] as? Bool,
                                     colour: ($0["colour"] as? [Int])?.map { UInt8($0) })
            }
            #expect(SPSColor.videoSignal(codec: codec, sps: nal) == signal, "\(name)")
            let declared = (item["declared"] as? String).map(Self.bytes)
            #expect(SPSColor.declaredBT709(codec: codec, sps: nal) == declared, "\(name)")
            if let declared {
                #expect(SPSColor.videoSignal(codec: codec, sps: declared) == Self.declared, "\(name)")
                #expect(SPSColor.declaredBT709(codec: codec, sps: declared) == declared, "\(name): again")
            }
        }
    }

    @Test func declaresTheSPSAmongTheParameterSets() throws {
        let sps = Data(Self.bytes("27640014ac1316281419b000c0c0017700005dc17bdf07c22118a8"))
        let pps = Data(Self.bytes("28ee3cb0"))
        let sets = try #require(SPSColor.declareBT709ParameterSets(codec: .h264, [sps, pps]))
        #expect(SPSColor.videoSignal(codec: .h264, sps: [UInt8](sets[0])) == Self.declared)
        #expect(sets[1] == pps)
        #expect(SPSColor.declareBT709ParameterSets(codec: .h264, [pps]) == nil)
        #expect(SPSColor.declaredBT709(codec: .h264, sps: Array([UInt8](sps).prefix(6))) == nil)
    }
}

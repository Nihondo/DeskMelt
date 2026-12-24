import DMProtocol
import Foundation
import Testing

/// The cases of `Tests/Fixtures/server/capabilities.json` are run by `dm-core/src/capabilities.rs` too (P-capabilities):
/// both servers list the same capabilities for the same platform and settings.
@Suite struct ServerCapabilitiesTests {
    @Test func theCasesSharedWithRust() throws {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/server/capabilities.json")
        let object = try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any]
        let cases = try #require(object?["cases"] as? [[String: Any]])
        #expect(cases.count == 8)
        for item in cases {
            let platform = try #require(ServerPlatform(rawValue: item["platform"] as? String ?? ""))
            let offered = ServerCapability.offered(by: platform, allowsFileTransfer: item["allowsFileTransfer"] as? Bool ?? false,
                                                   hasVirtualGamepad: item["hasVirtualGamepad"] as? Bool ?? false)
            #expect(offered.map(\.rawValue) == item["expected"] as? [String], "\(item)")
        }
    }
}

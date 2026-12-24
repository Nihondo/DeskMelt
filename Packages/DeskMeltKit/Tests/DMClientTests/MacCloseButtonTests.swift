import CoreGraphics
import Foundation
import Testing
@testable import DMClient

/// The cases of `Tests/Fixtures/client/mac-close-button.json` (P-mac-close-button), run by `dm-client-core/src/mac_close_button.rs` too.
@Suite struct MacCloseButtonTests {
    @Test func theCasesSharedWithRust() throws {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/client/mac-close-button.json")
        let fixture = try #require(try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
        let cases = try #require(fixture["cases"] as? [[String: Any]])
        #expect(cases.count == 8)
        for item in cases {
            let name = item["name"] as? String ?? "?"
            let point = try #require(item["point"] as? [Double])
            let origin = (item["origin"] as? [Double]).map { CGPoint(x: $0[0], y: $0[1]) }
            let expected = try #require(item["expected"] as? Bool)
            #expect(MacCloseButton.contains(CGPoint(x: point[0], y: point[1]), origin: origin) == expected, "\(name)")
        }
    }
}

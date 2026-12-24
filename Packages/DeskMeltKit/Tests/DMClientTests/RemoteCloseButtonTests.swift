import CoreGraphics
import DMProtocol
import Foundation
import Testing
@testable import DMClient

/// The cases of `Tests/Fixtures/client/close-button.json` (P-close-button), run by `dm-client-core/src/window_controls.rs` too.
@Suite struct RemoteCloseButtonTests {
    @Test func theCasesSharedWithRust() throws {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/client/close-button.json")
        let fixture = try #require(try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
        let cases = try #require(fixture["cases"] as? [[String: Any]])
        #expect(cases.count == 10)
        for item in cases {
            let name = item["name"] as? String ?? "?"
            let bounds = (item["bounds"] as? [Double]).map { CGRect(x: $0[0], y: $0[1], width: $0[2], height: $0[3]) }
            let size = try #require(item["size"] as? [Double])
            let target = RemoteCloseButton.target(bounds: bounds, windowSize: CGSize(width: size[0], height: size[1]),
                                                  serverPlatform: item["windows"] as? Bool == true ? .windows : .macOS,
                                                  isDisplay: item["display"] as? Bool ?? false, isChild: item["child"] as? Bool ?? false)
            guard let expected = item["expected"] as? [Double] else {
                #expect(target == nil, "\(name)")
                continue
            }
            let got = try #require(target, "\(name)")
            #expect(zip([got.minX, got.minY, got.width, got.height], expected).allSatisfy { abs($0 - $1) < 1e-9 }, "\(name): \(got)")
        }
    }
}

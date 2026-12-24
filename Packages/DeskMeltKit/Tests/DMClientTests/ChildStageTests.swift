import CoreGraphics
import Foundation
import Testing
@testable import DMClient

/// The cases of `Tests/Fixtures/client/child-stage.json` (P-child-stage), run by `dm-client-core/src/child_stage.rs` too.
@Suite struct ChildStageTests {
    @Test func theCasesSharedWithRust() throws {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/client/child-stage.json")
        let fixture = try #require(try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
        let cases = try #require(fixture["cases"] as? [[String: Any]])
        #expect(cases.count == 5)
        for item in cases {
            let name = item["name"] as? String ?? "?"
            let origin = (item["closeButtonOrigin"] as? [Double]).map { CGPoint(x: $0[0], y: $0[1]) }
            let isChild = try #require(item["isChild"] as? Bool)
            let isDisplay = try #require(item["isDisplay"] as? Bool)
            let expected = try #require(item["expected"] as? Bool)
            #expect(ChildStage.isStaged(isChild: isChild, isDisplay: isDisplay, closeButtonOrigin: origin) == expected, "\(name)")
        }
    }
}

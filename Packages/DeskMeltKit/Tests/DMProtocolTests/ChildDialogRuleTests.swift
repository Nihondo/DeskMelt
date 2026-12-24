import CoreGraphics
import DMProtocol
import Foundation
import Testing

/// The cases of `Tests/Fixtures/server/child-dialog.json` are run by `dm-core/src/child_dialog.rs` too (P-child-dialog).
@Suite struct ChildDialogRuleTests {
    private static func fixture() throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/server/child-dialog.json")
        return try #require(try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
    }

    private static func rect(_ value: Any?) throws -> CGRect {
        let v = try #require(value as? [Double])
        return CGRect(x: v[0], y: v[1], width: v[2], height: v[3])
    }

    @Test func theSizeCasesSharedWithRust() throws {
        let cases = try #require(try Self.fixture()["size"] as? [[String: Any]])
        #expect(cases.count == 4)
        for item in cases {
            let size = try #require(item["size"] as? [Double])
            #expect(ChildDialogRule.isLargeEnough(CGSize(width: size[0], height: size[1])) == item["large"] as? Bool, "\(item)")
        }
    }

    @Test func theOutsideCasesSharedWithRust() throws {
        let cases = try #require(try Self.fixture()["outside"] as? [[String: Any]])
        #expect(cases.count == 7)
        for item in cases {
            let outside = ChildDialogRule.reachesOutside(try Self.rect(item["child"]), owner: try Self.rect(item["owner"]))
            #expect(outside == item["outside"] as? Bool, "\(item["name"] ?? "?")")
        }
    }
}

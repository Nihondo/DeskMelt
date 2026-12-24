import Foundation
import Testing
import DMProtocol

/// The cases of `Tests/Fixtures/server/menu-path.json` are run by `dm-core/src/menu_path.rs` too (P-menu-path), so
/// the Mac and the Windows server press the same item for the same path.
@Suite struct MenuPathMatcherTests {
    @Test func theCasesSharedWithRustFindTheSameItem() throws {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/server/menu-path.json")
        let object = try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any]
        let cases = try #require(object?["cases"] as? [[String: Any]])
        #expect(cases.count >= 10)
        for item in cases {
            let name = item["name"] as? String ?? "?"
            let pairs = try #require(item["items"] as? [[Any]])
            let items = try pairs.map { pair in
                (index: try #require(pair[0] as? Int), title: try #require(pair[1] as? String))
            }
            let step = try #require(item["step"] as? [Any])
            let element = MenuPathElement(index: try #require(step[0] as? Int), title: try #require(step[1] as? String))
            #expect(MenuPathMatcher.position(of: element, in: items) == item["expected"] as? Int, "\(name)")
        }
    }
}

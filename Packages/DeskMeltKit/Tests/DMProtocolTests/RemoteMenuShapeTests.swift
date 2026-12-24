import Foundation
import Testing
@testable import DMProtocol

/// The cases of `Tests/Fixtures/client/menu-shape.json` are run by `dm-client-core/src/menu_shape.rs` too (P-menu-shape):
/// the Mac and Windows clients update an open remote menu in place under the same rule.
@Suite struct RemoteMenuShapeTests {
    private struct Fixture: Decodable {
        struct Case: Decodable {
            var name: String
            var current: [RemoteMenuItem]
            var new: [RemoteMenuItem]
            var same: Bool
        }
        var cases: [Case]
    }

    @Test func theCasesSharedWithRustGiveTheSameAnswer() throws {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/client/menu-shape.json")
        let fixture = try JSONDecoder().decode(Fixture.self, from: Data(contentsOf: url))
        #expect(fixture.cases.count >= 10)
        for item in fixture.cases {
            #expect(RemoteMenuShape.matches(item.current.map(RemoteMenuShape.Entry.init), item.new) == item.same, "\(item.name)")
        }
    }
}

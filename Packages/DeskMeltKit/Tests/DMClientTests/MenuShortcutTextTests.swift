import Foundation
import Testing
import DMProtocol
@testable import DMClient

/// The cases of `Tests/Fixtures/client/menu-shortcut-text.json` are run by `dm-client-core/src/menu.rs` too
/// (P-menu-shortcut-text): the iPad and Android write a remote Mac's shortcuts with the same symbols.
@Suite struct MenuShortcutTextTests {
    @Test func theCasesSharedWithRustGiveTheSameText() throws {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/client/menu-shortcut-text.json")
        let object = try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any]
        let cases = try #require(object?["cases"] as? [[String: Any]])
        #expect(cases.count >= 20)
        for item in cases {
            let menuItem = RemoteMenuItem(index: 0, title: "Item", isEnabled: true, isSeparator: false, isChecked: false,
                                          keyEquivalent: try #require(item["keyEquivalent"] as? String),
                                          keyModifiers: try #require(item["keyModifiers"] as? Int), children: nil)
            #expect(menuItem.shortcutDescription == item["expected"] as? String, "\(item["name"] ?? "?")")
        }
    }
}

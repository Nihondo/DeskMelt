import Foundation
import Testing
@testable import DMInput

/// The cases of `Tests/Fixtures/input/local-ime-ownership.json` are run by `dm-client-core/src/local_ime_keys.rs` too
/// (P-local-ime): the iPad, Android, the Mac and the Windows client give a key to the local input method or the remote
/// window by one rule, with the differences of their systems as named variants.
@Suite struct LocalIMEOwnershipFixtureTests {
    private static func fixture() throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/input/local-ime-ownership.json")
        let object = try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any]
        return try #require(object)
    }

    @Test func typingKeys() throws {
        for item in try #require(try Self.fixture()["typingKeys"] as? [[String: Any]]) {
            let keyCode = UInt16(item["keyCode"] as? Int ?? -1)
            #expect(LocalIMEKeyOwner.isTypingKey(keyCode) == item["isTyping"] as? Bool, "\(item["key"] ?? "?")")
        }
    }

    @Test func theThreeRules() throws {
        let cases = try #require(try Self.fixture()["cases"] as? [[String: Any]])
        #expect(cases.count > 200)
        for item in cases {
            let keyCode = UInt16(item["keyCode"] as? Int ?? 0)
            let modifiers = UInt64(item["modifiers"] as? Int ?? 0)
            let composing = item["isComposing"] as? Bool ?? false
            for (rule, column) in [(LocalIMEKeyRule.mobile, "mobile"), (.mac, "mac"), (.windows, "windows")] {
                let owner = LocalIMEKeyOwner.ownerOfPress(keyCode: keyCode, modifiers: modifiers, isComposing: composing, rule: rule)
                #expect((owner == .ime ? "ime" : "remote") == item[column] as? String,
                        "\(column) \(item["key"] ?? "?") \(item["modifierNames"] ?? "?") composing=\(composing)")
            }
        }
    }
}

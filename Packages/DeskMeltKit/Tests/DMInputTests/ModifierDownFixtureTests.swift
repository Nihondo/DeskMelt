import Foundation
import Testing
import DMInput

/// The cases of `Tests/Fixtures/input/modifier-down.json` are run by `dm-core/src/modifier_flags.rs` too
/// (P-modifier-down): the Mac and the Windows server read a left or right modifier key's press the same way.
@Suite struct ModifierDownFixtureTests {
    @Test func theCasesSharedWithRustReadTheSamePress() throws {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/input/modifier-down.json")
        let object = try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any]
        let cases = try #require(object?["cases"] as? [[String: Any]])
        #expect(cases.count >= 12)
        for item in cases {
            let keyCode = UInt16(try #require(item["keyCode"] as? Int))
            let modifiers = UInt64(try #require(item["modifiers"] as? Int))
            // Swift answers false for a key that is not a modifier, where Rust answers None (null in the file).
            let expected = item["expected"] as? Bool ?? false
            #expect(ModifierKey.isDown(keyCode: keyCode, modifiers: modifiers) == expected, "\(item["name"] ?? "?")")
            if item["expected"] is NSNull { #expect(ModifierKey.mask(forKeyCode: keyCode) == nil) }
        }
    }
}

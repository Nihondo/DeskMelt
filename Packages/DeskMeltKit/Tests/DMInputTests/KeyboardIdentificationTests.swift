import Foundation
import Testing
@testable import DMInput

/// The cases of `Tests/Fixtures/keyboard-identification/` are run by `dm-client-core/src/keyboard_identification.rs` too: the
/// same presses give the same results and the same evidence the same layout on both sides.
@Suite struct KeyboardIdentificationTests {
    private static func fixture(_ name: String) throws -> [[String: Any]] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/keyboard-identification/\(name).json")
        let object = try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any]
        return try #require(object?["cases"] as? [[String: Any]])
    }

    private static func describe(_ outcome: KeyboardIdentification.Outcome) -> String {
        switch outcome {
        case .next: "next"
        case .identified(let type): "identified:\(type)"
        case .wrongKey: "wrongKey"
        case .ignored: "ignored"
        }
    }

    @Test func theScenariosSharedWithRustGiveTheSameResults() throws {
        for scenario in try Self.fixture("scenarios") {
            let name = scenario["name"] as? String ?? "?"
            let presses = try #require(scenario["presses"] as? [Int])
            let expected = try #require(scenario["outcomes"] as? [String])
            var identification = KeyboardIdentification()
            let got = presses.map { Self.describe(identification.press(wireKeyCode: UInt16($0))) }
            #expect(got == expected, "\(name)")
        }
    }

    @Test func theResolutionsSharedWithRustGiveTheSameLayouts() throws {
        for item in try Self.fixture("resolve") {
            let name = item["name"] as? String ?? "?"
            let setting = try #require(KeyboardLayout(rawValue: item["setting"] as? String ?? ""))
            let evidence = KeyboardEvidence(japaneseKeySeen: item["japaneseKeySeen"] as? Bool ?? false,
                                            inferredType: (item["inferred"] as? Int).map(UInt32.init))
            let identified = (item["identified"] as? Int).map(UInt32.init)
            let resolved = setting.resolved(identified: identified, evidence: evidence)
            #expect(resolved.keyboardType == (item["keyboardType"] as? Int).map(UInt32.init), "\(name): type")
            #expect(resolved.isJIS == (item["isJIS"] as? Bool), "\(name): isJIS")
        }
    }

    @Test func resetStartsOver() {
        var identification = KeyboardIdentification()
        #expect(identification.press(wireKeyCode: 0x06) == .next)
        #expect(identification.step == .leftOfRightShift)
        identification.reset()
        #expect(identification.step == .rightOfLeftShift)
        #expect(identification.press(wireKeyCode: 0x0A) == .identified(41))
        #expect(identification.step == .finished(41))
        identification.reset()
        #expect(identification.step == .rightOfLeftShift)
    }

    @Test func theKeysOfTheScreenAreTheOnesTheKeyMapGivesToTheHIDUsages() {
        // 0x64 (the ISO key), Z, 0x87 (ろ) and the slash key: the usages of the physical positions the screen asks for.
        #expect(HIDKeyMap.macKeyCode(forHIDUsage: 0x64) == KeyboardIdentification.isoKey)
        #expect(HIDKeyMap.macKeyCode(forHIDUsage: 0x1D) == KeyboardIdentification.keyZ)
        #expect(HIDKeyMap.macKeyCode(forHIDUsage: 0x87) == KeyboardIdentification.roKey)
        #expect(HIDKeyMap.macKeyCode(forHIDUsage: 0x38) == KeyboardIdentification.slashKey)
    }
}

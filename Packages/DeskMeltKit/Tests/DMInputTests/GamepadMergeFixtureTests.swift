import DMInput
import Foundation
import Testing

/// `Tests/Fixtures/input/gamepad-merge.json` is read by `dm-client-core/tests/gamepad_merge.rs` too (P-gamepad-merge): every
/// client puts several pads together by the same rule.
@Suite struct GamepadMergeFixtureTests {
    private static func fixture() throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/input/gamepad-merge.json")
        return try #require(try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
    }

    private static func number(_ value: Any?) -> Float {
        (value as? NSNumber)?.floatValue ?? 0
    }

    private static func stick(_ value: Any?) -> GamepadStick {
        let axes = value as? [Any] ?? []
        return GamepadStick(x: number(axes.first), y: number(axes.dropFirst().first))
    }

    private static func state(_ value: Any?) -> GamepadState {
        let fields = value as? [String: Any] ?? [:]
        return GamepadState(
            buttons: GamepadButtons(rawValue: (fields["buttons"] as? NSNumber)?.uint32Value ?? 0),
            leftTrigger: number(fields["leftTrigger"]),
            rightTrigger: number(fields["rightTrigger"]),
            leftStick: stick(fields["leftStick"]),
            rightStick: stick(fields["rightStick"]))
    }

    @Test func theCasesSharedWithRust() throws {
        let cases = try #require(try Self.fixture()["cases"] as? [[String: Any]])
        #expect(!cases.isEmpty)
        for entry in cases {
            let sources = (entry["sources"] as? [Any] ?? []).map(Self.state)
            #expect(GamepadMerge.merged(sources) == Self.state(entry["expected"]), "\(entry["name"] ?? "")")
            if let first = sources.first {
                let pairwise = sources.dropFirst().reduce(first) { $0.merged(with: $1) }
                #expect(pairwise == Self.state(entry["expected"]), "merged(with:): \(entry["name"] ?? "")")
            }
        }
    }
}

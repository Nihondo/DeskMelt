import CoreGraphics
import DMInput
import Foundation
import Testing

/// What the on-screen pad's fixtures share (`virtual-gamepad-layout.json`, `virtual-gamepad-touches.json`): a state in the
/// units of `gamepad-merge.json`, and writing a fixture with `DM_UPDATE_FIXTURES=1`.
enum VirtualGamepadFixture {
    static func json(_ state: GamepadState) -> [String: Any] {
        [
            "buttons": Int(state.buttons.rawValue),
            "leftTrigger": Double(state.leftTrigger),
            "rightTrigger": Double(state.rightTrigger),
            "leftStick": [Double(state.leftStick.x), Double(state.leftStick.y)],
            "rightStick": [Double(state.rightStick.x), Double(state.rightStick.y)],
        ]
    }

    static func name(_ group: VirtualGamepadLayout.Group) -> String {
        group == .left ? "left" : "right"
    }

    /// Writes `object` to `Tests/Fixtures/input/<file>` when asked to, then expects the stored file to hold it.
    static func check(_ object: [String: Any], file: String, sourcePath: String = #filePath) throws {
        let data = try JSONSerialization.data(withJSONObject: object, options: [.prettyPrinted, .sortedKeys])
        let url = URL(fileURLWithPath: sourcePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/input/\(file)")
        if ProcessInfo.processInfo.environment["DM_UPDATE_FIXTURES"] == "1" {
            try (data + Data("\n".utf8)).write(to: url)
        }
        let stored = try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? NSDictionary
        #expect(stored == (try JSONSerialization.jsonObject(with: data) as? NSDictionary),
                "run with DM_UPDATE_FIXTURES=1 after changing the on-screen pad")
    }
}

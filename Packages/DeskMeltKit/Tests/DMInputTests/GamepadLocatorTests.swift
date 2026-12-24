import Foundation
import Testing
@testable import DMInput

/// The controller picture of the profile rows: every control has a place of its own, inside the grid, and lights only itself; the
/// table is the one Rust (Android) draws.
@Suite struct GamepadLocatorTests {
    @Test(arguments: GamepadControl.allCases)
    func everyControlLightsExactlyItsOwnPlaceInsideTheGrid(control: GamepadControl) {
        let shapes = GamepadLocator.shapes(highlighting: control)
        for shape in shapes {
            #expect(shape.x >= 0 && shape.y >= 0 && shape.x + shape.width <= SettingsThumbnail.width && shape.y + shape.height <= SettingsThumbnail.height,
                    "\(control)")
        }
        // One lit piece (with its ring): the accent fill appears once.
        #expect(shapes.filter { $0.fill == .accent }.count == 1, "\(control)")
    }

    @Test func noTwoControlsShareAPlace() {
        func lit(_ control: GamepadControl) -> [Double] {
            let shape = GamepadLocator.shapes(highlighting: control).first { $0.fill == .accent }!
            return [shape.x, shape.y, shape.width, shape.height]
        }
        let places = GamepadControl.allCases.map(lit)
        for (index, place) in places.enumerated() {
            #expect(!places[(index + 1)...].contains(place), "\(GamepadControl.allCases[index])")
        }
    }

    @Test func theTableSharedWithRustIsUnchanged() throws {
        var controls: [String: Any] = [:]
        // "none" is the controller with nothing lit (the picture one taps).
        for control in [nil] + GamepadControl.allCases.map(Optional.some) {
            controls[control?.rawValue ?? "none"] = GamepadLocator.shapes(highlighting: control).map { shape -> [String: Any] in
                var entry: [String: Any] = [
                    "kind": shape.kind.rawValue, "x": shape.x, "y": shape.y, "width": shape.width, "height": shape.height,
                    "cornerRadius": shape.cornerRadius, "strokeWidth": shape.strokeWidth, "isDashed": shape.isDashed,
                ]
                if let fill = shape.fill { entry["fill"] = fill.rawValue }
                if let stroke = shape.stroke { entry["stroke"] = stroke.rawValue }
                return entry
            }
        }
        let data = try JSONSerialization.data(withJSONObject: ["controls": controls], options: [.prettyPrinted, .sortedKeys])
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/gamepad-locator/locators.json")
        if ProcessInfo.processInfo.environment["DM_UPDATE_FIXTURES"] == "1" {
            try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            try (data + Data("\n".utf8)).write(to: url)
        }
        let stored = try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? NSDictionary
        #expect(stored == (try JSONSerialization.jsonObject(with: data) as? NSDictionary), "run with DM_UPDATE_FIXTURES=1 after changing the table")
    }

    /// Touches on the picture: on a control, near a small one, and away from all. Rust (`gamepad_locator::control_at`) checks the
    /// same points.
    @Test func aTouchPicksTheControlItIsOnOrTheNearestClose() {
        #expect(GamepadLocator.control(atX: 40, y: 42) == .leftStickButton)
        #expect(GamepadLocator.control(atX: 122, y: 53) == .a)
        #expect(GamepadLocator.control(atX: 52, y: 58) == .dpadUp)
        #expect(GamepadLocator.control(atX: 110, y: 68) == .rightStickButton)
        #expect(GamepadLocator.control(atX: 30, y: 12) == .leftShoulder)
        #expect(GamepadLocator.control(atX: 40, y: 24) == .leftStickUp)   // just above it, closer to the stick than to the shoulder
        #expect(GamepadLocator.control(atX: 150, y: 98) == nil)
        #expect(GamepadLocator.control(atX: 0, y: 0) == nil)
    }

    @Test func everyControlIsPickedByItsOwnCenter() {
        for control in GamepadControl.allCases {
            let shape = GamepadLocator.shapes(highlighting: control).first { $0.fill == .accent }!
            #expect(GamepadLocator.control(atX: shape.x + shape.width / 2, y: shape.y + shape.height / 2) == control, "\(control)")
        }
    }
}

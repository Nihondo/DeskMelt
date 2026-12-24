import CoreGraphics
import DMInput
import Foundation
import Testing

/// `Tests/Fixtures/input/virtual-gamepad-layout.json` (P-virtual-gamepad) is written here and read by
/// `dm-client-core/tests/virtual_gamepad.rs`: the iPad and Android place the pad's controls alike and a touch presses the
/// same thing on both.
@Suite struct VirtualGamepadLayoutFixtureTests {
    private static let units: [CGFloat] = [160, 120]

    private static func control(_ control: VirtualGamepadLayout.Control) -> [String: Any] {
        switch control {
        case .button(let buttons): ["control": "button", "buttons": Int(buttons.rawValue)]
        case .leftTrigger: ["control": "leftTrigger"]
        case .rightTrigger: ["control": "rightTrigger"]
        case .dpad: ["control": "dpad"]
        case .leftStick: ["control": "leftStick"]
        case .rightStick: ["control": "rightStick"]
        }
    }

    private static func frame(_ frame: CGRect) -> [Double] {
        [frame.minX, frame.minY, frame.width, frame.height].map(Double.init)
    }

    /// Points to try: the middle of every element, around the D-pad, between and beside the face buttons, the edges of the
    /// sticks and outside the group.
    private static func probes(_ group: VirtualGamepadLayout.Group, unit: CGFloat) -> [CGPoint] {
        let elements = VirtualGamepadLayout.elements(group, unit: unit)
        var points = elements.map { CGPoint(x: $0.frame.midX, y: $0.frame.midY) }
        if let button = elements.first(where: { $0.label == "L3" || $0.label == "R3" })?.frame {
            points += [CGPoint(x: button.minX, y: button.minY), CGPoint(x: button.maxX, y: button.maxY),
                       CGPoint(x: button.minX - 1, y: button.midY)]
        }
        let top = VirtualGamepadLayout.shoulderHeight + VirtualGamepadLayout.gap
        let stick = VirtualGamepadLayout.stickFrame(group, unit: unit)
        points += [
            CGPoint(x: stick.minX + 1, y: stick.minY + 1), CGPoint(x: stick.maxX - 1, y: stick.maxY - 1),
            CGPoint(x: stick.minX - 2, y: stick.midY), CGPoint(x: stick.maxX + 2, y: stick.midY),
            // G-86: between the L3 / R3 button and the stick, and the button's corners.
            CGPoint(x: stick.midX, y: stick.minY - 1),
            CGPoint(x: -1, y: 10), CGPoint(x: 10, y: VirtualGamepadLayout.height(unit: unit) + 1),
            CGPoint(x: VirtualGamepadLayout.width(unit: unit) + 1, y: top),
        ]
        switch group {
        case .left:
            let mid = CGPoint(x: unit / 2, y: top + unit / 2)
            for (dx, dy) in [(0.0, -0.4), (0.4, 0), (0, 0.4), (-0.4, 0), (0.3, -0.3), (-0.3, 0.3), (0.05, 0.05), (0.2, -0.05)] {
                points.append(CGPoint(x: mid.x + dx * unit, y: mid.y + dy * unit))
            }
        case .right:
            let origin = unit * VirtualGamepadLayout.stickScale + VirtualGamepadLayout.gap
            for (x, y) in [(0.5, 0.5), (0.65, 0.55), (0.3, 0.3), (0.98, 0.98), (0.02, 0.6), (-0.03, 0.5)] {
                points.append(CGPoint(x: origin + x * unit, y: top + y * unit))
            }
        }
        return points
    }

    private static func stickProbes(_ frame: CGRect) -> [CGPoint] {
        let radius = frame.width / 2
        return [(0.0, 0.0), (0.1, 0), (0.15, 0), (0.16, 0), (0.5, 0), (1, 0), (0, -1), (0, 1), (-0.6, -0.6), (2, 0), (-3, 4), (0.3, -0.4)]
            .map { CGPoint(x: frame.midX + $0.0 * radius, y: frame.midY + $0.1 * radius) }
    }

    private static func table() -> [String: Any] {
        var layouts: [[String: Any]] = []
        var presses: [[String: Any]] = []
        var sticks: [[String: Any]] = []
        for unit in units {
            var groups: [String: Any] = [:]
            for group in [VirtualGamepadLayout.Group.left, .right] {
                let name = VirtualGamepadFixture.name(group)
                groups[name] = VirtualGamepadLayout.elements(group, unit: unit).map { element -> [String: Any] in
                    control(element.control).merging(
                        ["frame": frame(element.frame), "isRound": element.isRound, "label": element.label]) { $1 }
                }
                for point in probes(group, unit: unit) {
                    presses.append([
                        "group": name, "unit": Double(unit), "point": [Double(point.x), Double(point.y)],
                        "state": VirtualGamepadFixture.json(VirtualGamepadLayout.state(at: point, in: group, unit: unit)),
                    ])
                }
                let stick = VirtualGamepadLayout.stickFrame(group, unit: unit)
                for point in stickProbes(stick) {
                    let value = VirtualGamepadLayout.stickValue(at: point, in: stick)
                    sticks.append([
                        "frame": frame(stick), "point": [Double(point.x), Double(point.y)],
                        "value": [Double(value.x), Double(value.y)],
                    ])
                }
            }
            layouts.append([
                "unit": Double(unit), "width": Double(VirtualGamepadLayout.width(unit: unit)),
                "height": Double(VirtualGamepadLayout.height(unit: unit)), "groups": groups,
            ])
        }
        return [
            "about": "P-virtual-gamepad, written by Swift VirtualGamepadLayoutFixtureTests (DM_UPDATE_FIXTURES=1), read by Rust dm-client-core/tests/virtual_gamepad.rs. Frames are [x, y, width, height] in the group's coordinates; states are in gamepad-merge.json's units.",
            "shoulderHeight": Double(VirtualGamepadLayout.shoulderHeight), "gap": Double(VirtualGamepadLayout.gap),
            "stickScale": Double(VirtualGamepadLayout.stickScale), "stickDeadZone": Double(VirtualGamepadLayout.stickDeadZone),
            "layouts": layouts, "presses": presses, "stickValues": sticks,
        ]
    }

    @Test func theTableSharedWithRustIsUnchanged() throws {
        try VirtualGamepadFixture.check(Self.table(), file: "virtual-gamepad-layout.json")
    }

    @Test func theButtonsKeepTheirPlaceOnTheScreenAndTheSticksSitInside() {
        let unit: CGFloat = 160
        let width = VirtualGamepadLayout.width(unit: unit)
        // Anchored to the right edge, the right group's buttons are where they were before the stick came.
        let a = VirtualGamepadLayout.elements(.right, unit: unit).first { $0.label == "A" }!.frame
        #expect(abs((width - a.midX) - (unit - 0.5 * unit)) < 0.001)
        let left = VirtualGamepadLayout.stickFrame(.left, unit: unit)
        let right = VirtualGamepadLayout.stickFrame(.right, unit: unit)
        #expect(left.minX > unit && left.maxX <= width + 0.001)
        #expect(right.minX == 0 && right.maxX < unit * VirtualGamepadLayout.stickScale + VirtualGamepadLayout.gap)
        #expect(left.maxY == VirtualGamepadLayout.height(unit: unit) && right.maxY == left.maxY)
        // G-86: L3 / R3 sit above their stick, inside the group, and press their button.
        for (group, label, button) in [(VirtualGamepadLayout.Group.left, "L3", GamepadButtons.leftStickButton),
                                       (.right, "R3", .rightStickButton)] {
            let stick = VirtualGamepadLayout.stickFrame(group, unit: unit)
            let frame = VirtualGamepadLayout.elements(group, unit: unit).first { $0.label == label }!.frame
            #expect(abs(frame.midX - stick.midX) < 0.001 && frame.maxY < stick.minY)
            #expect(frame.minY > VirtualGamepadLayout.shoulderHeight + VirtualGamepadLayout.gap)
            #expect(VirtualGamepadLayout.state(at: CGPoint(x: frame.midX, y: frame.midY), in: group, unit: unit)
                    == GamepadState(buttons: button))
        }
    }

    @Test func aStickIsPushedFromItsMiddleAndStaysInTheCircle() {
        let frame = CGRect(x: 0, y: 0, width: 100, height: 100)
        #expect(VirtualGamepadLayout.stickValue(at: CGPoint(x: 50, y: 50), in: frame) == .center)
        #expect(VirtualGamepadLayout.stickValue(at: CGPoint(x: 57, y: 50), in: frame) == .center, "inside the dead zone")
        let right = VirtualGamepadLayout.stickValue(at: CGPoint(x: 100, y: 50), in: frame)
        #expect(abs(right.x - 1) < 0.0001 && right.y == 0)
        let up = VirtualGamepadLayout.stickValue(at: CGPoint(x: 50, y: 0), in: frame)
        #expect(abs(up.y - 1) < 0.0001, "up is positive")
        let far = VirtualGamepadLayout.stickValue(at: CGPoint(x: 400, y: -250), in: frame)
        #expect(abs((far.x * far.x + far.y * far.y).squareRoot() - 1) < 0.0001, "off the stick, still inside the circle")
        let stick = VirtualGamepadLayout.stickFrame(.right, unit: 160)
        #expect(VirtualGamepadLayout.state(at: CGPoint(x: stick.midX, y: stick.midY), in: .right, unit: 160) == .neutral,
                "a touch on the stick presses no button")
    }
}

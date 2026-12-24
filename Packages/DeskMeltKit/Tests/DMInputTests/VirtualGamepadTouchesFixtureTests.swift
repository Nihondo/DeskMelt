import CoreGraphics
import DMInput
import Foundation
import Testing

/// `Tests/Fixtures/input/virtual-gamepad-touches.json` (P-virtual-gamepad-touches) is written here and read by
/// `dm-client-core/tests/virtual_gamepad_touches.rs`: the fingers on the on-screen pad act alike on the iPad and Android.
@Suite struct VirtualGamepadTouchesFixtureTests {
    private enum Step {
        case began(Int, CGFloat, CGFloat)
        case moved(Int, CGFloat, CGFloat)
        case ended(Int)
        /// A touch cancelled by the system (G-86: not a tap).
        case cancelled(Int)
        case reset
    }

    private struct Scenario {
        var name: String
        var group: VirtualGamepadLayout.Group
        var steps: [Step]
        /// When each step happens, in seconds; one tenth of a second apart when not given.
        var times: [TimeInterval]?

        var stepTimes: [TimeInterval] {
            times ?? steps.indices.map { TimeInterval($0) / 10 }
        }
    }

    private static let unit: CGFloat = 160

    private static func center(_ group: VirtualGamepadLayout.Group) -> CGPoint {
        let frame = VirtualGamepadLayout.stickFrame(group, unit: unit)
        return CGPoint(x: frame.midX, y: frame.midY)
    }

    private static func middle(of label: String, _ group: VirtualGamepadLayout.Group) -> CGPoint {
        let frame = VirtualGamepadLayout.elements(group, unit: unit).first { $0.label == label }!.frame
        return CGPoint(x: frame.midX, y: frame.midY)
    }

    private static var scenarios: [Scenario] {
        let left = center(.left)
        let right = center(.right)
        let radius = unit * VirtualGamepadLayout.stickScale / 2
        let lt = middle(of: "LT", .left)
        let a = middle(of: "A", .right)
        let dpad = middle(of: "D-pad", .left)
        let l3 = middle(of: "L3", .left)
        return [
            Scenario(name: "the stick follows its finger and stays in the circle", group: .left, steps: [
                .began(1, left.x, left.y), .moved(1, left.x + radius / 2, left.y), .moved(1, left.x + radius * 4, left.y),
                .moved(1, left.x, left.y - radius), .moved(1, left.x - radius * 0.6, left.y + radius * 0.6), .ended(1),
            ]),
            Scenario(name: "the stick and a button together", group: .left, steps: [
                .began(1, left.x, left.y - radius * 0.7), .began(2, lt.x, lt.y), .ended(2), .ended(1),
            ]),
            Scenario(name: "a second finger on an owned stick presses nothing", group: .left, steps: [
                .began(1, left.x + radius * 0.7, left.y), .began(2, left.x - radius * 0.7, left.y), .moved(2, left.x - radius, left.y),
                .ended(1), .moved(2, left.x + radius, left.y), .moved(2, dpad.x, dpad.y - unit * 0.4), .ended(2),
            ]),
            Scenario(name: "a button finger that slides onto the stick lets go", group: .right, steps: [
                .began(1, a.x, a.y), .moved(1, right.x, right.y), .moved(1, right.x + radius, right.y), .ended(1),
            ]),
            Scenario(name: "the D-pad presses around as the finger slides", group: .left, steps: [
                .began(1, dpad.x, dpad.y - unit * 0.4), .moved(1, dpad.x + unit * 0.4, dpad.y),
                .moved(1, dpad.x + unit * 0.3, dpad.y + unit * 0.3), .moved(1, dpad.x, dpad.y), .ended(1),
            ]),
            Scenario(name: "reset lets go of everything", group: .right, steps: [
                .began(1, right.x, right.y + radius * 0.9), .began(2, a.x, a.y), .reset, .moved(1, right.x, right.y - radius),
            ]),
            Scenario(name: "a finger first seen moving counts as coming down", group: .right, steps: [
                .moved(5, a.x, a.y), .moved(5, right.x - radius * 0.5, right.y), .ended(5), .moved(6, right.x, right.y + radius * 0.5),
            ]),
            Scenario(name: "the stick is let go when its finger comes down again elsewhere", group: .left, steps: [
                .began(1, left.x + radius, left.y), .began(1, lt.x, lt.y), .ended(1),
            ]),
            // G-86: pressing the stick in.
            Scenario(name: "a double tap holds the stick button until the finger lifts", group: .left, steps: [
                .began(1, left.x, left.y), .ended(1), .began(2, left.x + radius * 0.5, left.y), .moved(2, left.x + radius, left.y),
                .ended(2),
            ], times: [0, 0.1, 0.25, 0.35, 0.6]),
            Scenario(name: "a slow second tap does not press the stick button", group: .left, steps: [
                .began(1, left.x, left.y), .ended(1), .began(2, left.x, left.y),
            ], times: [0, 0.1, 0.5]),
            Scenario(name: "a long first touch is not a tap", group: .left, steps: [
                .began(1, left.x, left.y), .ended(1), .began(2, left.x, left.y),
            ], times: [0, 0.4, 0.5]),
            Scenario(name: "the touch that holds the stick button is not a tap", group: .left, steps: [
                .began(1, left.x, left.y), .ended(1), .began(2, left.x, left.y), .ended(2), .began(3, left.x, left.y),
            ], times: [0, 0.1, 0.25, 0.3, 0.4]),
            Scenario(name: "a cancelled touch is not a tap", group: .left, steps: [
                .began(1, left.x, left.y), .cancelled(1), .began(2, left.x, left.y),
            ], times: [0, 0.1, 0.2]),
            Scenario(name: "a double tap on the right stick presses R3", group: .right, steps: [
                .began(1, right.x, right.y), .ended(1), .began(2, right.x, right.y - radius), .ended(2),
            ], times: [0, 0.1, 0.2, 0.3]),
            Scenario(name: "the L3 button and a double tap press one L3", group: .left, steps: [
                .began(1, l3.x, l3.y), .began(2, left.x, left.y), .ended(2), .began(3, left.x, left.y), .ended(1), .ended(3),
            ], times: [0, 0.05, 0.1, 0.2, 0.3, 0.4]),
            Scenario(name: "reset forgets the tap", group: .left, steps: [
                .began(1, left.x, left.y), .ended(1), .reset, .began(2, left.x, left.y),
            ], times: [0, 0.1, 0.15, 0.2]),
        ]
    }

    private static func run(_ scenario: Scenario) -> [(Step, GamepadState)] {
        var touches = VirtualGamepadTouches(group: scenario.group, unit: unit)
        return zip(scenario.steps, scenario.stepTimes).map { step, time in
            switch step {
            case .began(let id, let x, let y): touches.began(id, at: CGPoint(x: x, y: y), time: time)
            case .moved(let id, let x, let y): touches.moved(id, to: CGPoint(x: x, y: y), time: time)
            case .ended(let id): touches.ended(id, time: time)
            case .cancelled(let id): touches.ended(id, time: nil)
            case .reset: touches.reset()
            }
            return (step, touches.state)
        }
    }

    private static func json(_ step: Step, time: TimeInterval) -> [String: Any] {
        switch step {
        case .began(let id, let x, let y): ["op": "began", "id": id, "point": [Double(x), Double(y)], "time": time]
        case .moved(let id, let x, let y): ["op": "moved", "id": id, "point": [Double(x), Double(y)], "time": time]
        case .ended(let id): ["op": "ended", "id": id, "time": time]
        case .cancelled(let id): ["op": "cancelled", "id": id]
        case .reset: ["op": "reset"]
        }
    }

    @Test func theScenariosSharedWithRustAreUnchanged() throws {
        let cases = Self.scenarios.map { scenario -> [String: Any] in
            [
                "name": scenario.name, "group": VirtualGamepadFixture.name(scenario.group), "unit": Double(Self.unit),
                "steps": zip(Self.run(scenario), scenario.stepTimes).map { result, time in
                    Self.json(result.0, time: time).merging(["state": VirtualGamepadFixture.json(result.1)]) { $1 }
                },
            ]
        }
        try VirtualGamepadFixture.check(
            ["about": "P-virtual-gamepad-touches, written by Swift VirtualGamepadTouchesFixtureTests (DM_UPDATE_FIXTURES=1), read by Rust dm-client-core/tests/virtual_gamepad_touches.rs. Each step's state is what the group presses after it, in gamepad-merge.json's units; times are in seconds, and a cancelled touch ends with no time.",
             "stickTapDuration": VirtualGamepadTouches.stickTapDuration,
             "stickDoubleTapInterval": VirtualGamepadTouches.stickDoubleTapInterval,
             "cases": cases],
            file: "virtual-gamepad-touches.json")
    }

    /// What the scenarios must show, said outright (the fixture only records what Swift does).
    @Test func theScenariosDoWhatTheirNamesSay() {
        let states = Self.scenarios.map { Self.run($0).map(\.1) }
        // 1: half way out, all the way (off the stick), up, back to the middle.
        #expect(states[0][0] == .neutral)
        #expect(abs(states[0][1].leftStick.x - (0.5 - 0.15) / 0.85) < 0.0001)
        #expect(abs(states[0][2].leftStick.x - 1) < 0.0001)
        #expect(abs(states[0][3].leftStick.y - 1) < 0.0001)
        #expect(states[0][5] == .neutral)
        // 2: both at once, then each lets go.
        #expect(states[1][1].leftTrigger == 1 && states[1][1].leftStick.y > 0.5)
        #expect(states[1][2].leftTrigger == 0 && states[1][2].leftStick.y > 0.5)
        // 3: the second finger never moves the stick; once on the D-pad it presses up.
        #expect(states[2][1].leftStick.x > 0 && states[2][2].leftStick.x == states[2][1].leftStick.x)
        #expect(states[2][3] == .neutral && states[2][4] == .neutral)
        #expect(states[2][5] == GamepadState(buttons: .dpadUp))
        // 4: A, then nothing, and the stick stays put.
        #expect(states[3][0] == GamepadState(buttons: .a))
        #expect(states[3][1] == .neutral && states[3][2] == .neutral)
        // 5: up, right, down and right, nothing in the middle.
        #expect(states[4].map(\.buttons) == [.dpadUp, .dpadRight, [.dpadDown, .dpadRight], [], []])
        // 6: reset lets go of both; a finger still down that moves afterwards counts as coming down again.
        #expect(states[5][1].buttons == .a && states[5][1].rightStick.y < -0.5)
        #expect(states[5][2] == .neutral)
        #expect(states[5][3].buttons.isEmpty && states[5][3].rightStick.y > 0.9)
        // 7: a finger first seen moving presses A; one first seen on the stick takes it.
        #expect(states[6][0] == GamepadState(buttons: .a))
        #expect(states[6][1] == .neutral)
        #expect(states[6][3].rightStick.y < 0)
        // 8: the same finger landing elsewhere lets the stick go.
        #expect(states[7][0].leftStick.x > 0.9)
        #expect(states[7][1] == GamepadState(leftTrigger: 1))
        // 9: the second touch presses L3 and moves the stick; lifting lets go of both.
        #expect(states[8][1] == .neutral)
        #expect(states[8][2].buttons == .leftStickButton && states[8][2].leftStick.x > 0)
        #expect(states[8][3].buttons == .leftStickButton && abs(states[8][3].leftStick.x - 1) < 0.0001)
        #expect(states[8][4] == .neutral)
        // 10, 11, 13: too slow, too long, a cancelled touch: no L3.
        for index in [9, 10, 12] {
            #expect(states[index].allSatisfy { !$0.buttons.contains(.leftStickButton) }, "scenario \(index + 1)")
        }
        // 12: the touch that held L3 does not start another hold.
        #expect(states[11][2].buttons == .leftStickButton && states[11][4] == .neutral)
        // 14: R3, and the stick up at the same time.
        #expect(states[13][2].buttons == .rightStickButton && states[13][2].rightStick.y > 0.9)
        #expect(states[13][3] == .neutral)
        // 15: the button and the double tap together are one L3, kept until both let go.
        #expect(states[14][0].buttons == .leftStickButton)
        #expect(states[14][3].buttons == .leftStickButton && states[14][4].buttons == .leftStickButton)
        #expect(states[14][5] == .neutral)
        // 16: no L3 after reset.
        #expect(states[15][3] == .neutral)
    }
}

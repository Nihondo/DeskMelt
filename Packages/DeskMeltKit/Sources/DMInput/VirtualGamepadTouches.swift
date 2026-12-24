import CoreGraphics
import Foundation

// parity: P-virtual-gamepad-touches
/// The fingers on one group of the on-screen pad (G-85). A finger that begins on the group's stick owns it until it lifts:
/// the stick follows it even when it slides off, and a second finger that lands on an owned stick presses nothing. Any
/// other finger presses what is under it and presses something else as it slides (from one face button to the next,
/// around the D-pad); a finger that slides onto the stick lets go and presses nothing there. What the group presses is
/// all its fingers together (`GamepadMerge`). Fingers are told apart by an identifier the app chooses.
///
/// Pressing the stick in (L3 / R3, G-86): a stick finger that lifts within `stickTapDuration` of coming down is a tap; a
/// finger that comes down on the free stick within `stickDoubleTapInterval` of that tap owns the stick as usual and also
/// holds the stick's button until it lifts. That finger is never a tap itself, a cancelled touch is not one, and `reset`
/// forgets the tap. Times are seconds on one steady clock; only their differences count. Rust:
/// `dm_client_core::virtual_gamepad_touches::VirtualGamepadTouches`.
public struct VirtualGamepadTouches: Sendable {
    /// How long a touch on the stick may last to count as a tap.
    public static let stickTapDuration: TimeInterval = 0.25
    /// How soon after a tap the next touch on the stick holds the stick's button.
    public static let stickDoubleTapInterval: TimeInterval = 0.3

    public let group: VirtualGamepadLayout.Group
    public let unit: CGFloat
    private var stickOwner: Int?
    private var stickOwnerBegan: TimeInterval = 0
    private var stick = GamepadStick.center
    private var lastStickTap: TimeInterval?
    /// Whether the stick's finger holds the stick's button (the second touch of a double tap).
    public private(set) var isStickPressed = false
    private var buttonTouches: [Int: GamepadState] = [:]

    public init(group: VirtualGamepadLayout.Group, unit: CGFloat) {
        self.group = group
        self.unit = unit
    }

    /// A finger came down at `point` (in the group's coordinates) at `time`.
    public mutating func began(_ id: Int, at point: CGPoint, time: TimeInterval) {
        release(id)
        if VirtualGamepadLayout.isOnStick(point, in: group, unit: unit) {
            if stickOwner == nil {
                stickOwner = id
                stickOwnerBegan = time
                stick = VirtualGamepadLayout.stickValue(at: point, in: VirtualGamepadLayout.stickFrame(group, unit: unit))
                if let tap = lastStickTap, time - tap <= Self.stickDoubleTapInterval {
                    isStickPressed = true
                }
                lastStickTap = nil
            } else {
                buttonTouches[id] = .neutral
            }
            return
        }
        buttonTouches[id] = VirtualGamepadLayout.state(at: point, in: group, unit: unit)
    }

    /// A finger moved to `point` at `time`. One that was never seen to come down counts as coming down here.
    public mutating func moved(_ id: Int, to point: CGPoint, time: TimeInterval) {
        if id == stickOwner {
            stick = VirtualGamepadLayout.stickValue(at: point, in: VirtualGamepadLayout.stickFrame(group, unit: unit))
        } else if buttonTouches[id] != nil {
            buttonTouches[id] = VirtualGamepadLayout.state(at: point, in: group, unit: unit)
        } else {
            began(id, at: point, time: time)
        }
    }

    /// A finger lifted at `time`, or its touch was cancelled (`nil`): what it pressed is let go, a stick goes back to the
    /// middle. A stick finger that lifts soon enough is a tap.
    public mutating func ended(_ id: Int, time: TimeInterval?) {
        let isTap = id == stickOwner && !isStickPressed && time.map { $0 - stickOwnerBegan <= Self.stickTapDuration } == true
        release(id)
        if isTap { lastStickTap = time }
    }

    /// Every finger lifted, and no tap is remembered.
    public mutating func reset() {
        stickOwner = nil
        stick = .center
        isStickPressed = false
        lastStickTap = nil
        buttonTouches.removeAll()
    }

    /// What the group's fingers press together.
    public var state: GamepadState {
        var stickState = GamepadState.neutral
        switch group {
        case .left:
            stickState.leftStick = stick
            if isStickPressed { stickState.buttons.insert(.leftStickButton) }
        case .right:
            stickState.rightStick = stick
            if isStickPressed { stickState.buttons.insert(.rightStickButton) }
        }
        return GamepadMerge.merged([stickState] + Array(buttonTouches.values))
    }

    /// Lets go of what `id` pressed, without counting a tap.
    private mutating func release(_ id: Int) {
        if id == stickOwner {
            stickOwner = nil
            stick = .center
            isStickPressed = false
        }
        buttonTouches[id] = nil
    }
}

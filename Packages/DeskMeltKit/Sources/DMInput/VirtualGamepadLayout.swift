import CoreGraphics

// parity: P-virtual-gamepad
/// The on-screen game pad of the iPad, the iPhone and Android (I-34, A-38): two groups of controls at the bottom corners,
/// the D-pad with View under the left thumb and A, B, X, Y with Menu under the right one, each with its shoulder button and
/// trigger above, and an analog stick on the inner side of each, in the lower row (G-85). This holds where each control is,
/// which control a touch presses and how far a stick is pushed; the app draws them and follows the touches
/// (`VirtualGamepadTouches`). The sizes come from `unit`, the side of the D-pad (and of the face buttons' square): a group
/// is `width(unit:)` wide and `height(unit:)` high, with its origin at the top left. Rust: `dm_client_core::virtual_gamepad`.
public enum VirtualGamepadLayout {
    public enum Group: Sendable {
        case left, right
    }

    /// What one element of a group stands for.
    public enum Control: Equatable, Sendable {
        case button(GamepadButtons)
        case leftTrigger
        case rightTrigger
        /// The whole D-pad: the direction depends on where it is touched (eight ways).
        case dpad
        /// A stick: the finger that begins on it moves it until it lifts (`VirtualGamepadTouches`).
        case leftStick
        case rightStick
    }

    public struct Element: Equatable, Sendable {
        public var control: Control
        public var frame: CGRect
        /// Drawn as a circle (face buttons, sticks), else a rounded rectangle.
        public var isRound: Bool
        /// The English label, which the app may translate (most are names of buttons: A, LB, RT).
        public var label: String
    }

    /// The row of the shoulder button and the trigger, and the space under it.
    public static let shoulderHeight: CGFloat = 40
    public static let gap: CGFloat = 10
    /// The side of a stick's square, as a share of `unit`.
    public static let stickScale: CGFloat = 0.7
    /// Inside this share of a stick's radius the stick counts as centred; outside, the value starts from 0 at the edge.
    public static let stickDeadZone: CGFloat = 0.15

    public static func width(unit: CGFloat) -> CGFloat {
        unit + gap + unit * stickScale
    }

    public static func height(unit: CGFloat) -> CGFloat {
        unit + shoulderHeight + gap
    }

    /// The elements of a group, in drawing order.
    public static func elements(_ group: Group, unit: CGFloat) -> [Element] {
        let half = (unit - gap) / 2
        let top = shoulderHeight + gap
        let small = unit * 0.2
        switch group {
        case .left:
            return [
                Element(control: .leftTrigger, frame: CGRect(x: 0, y: 0, width: half, height: shoulderHeight), isRound: false, label: "LT"),
                Element(control: .button(.leftShoulder), frame: CGRect(x: half + gap, y: 0, width: half, height: shoulderHeight),
                        isRound: false, label: "LB"),
                Element(control: .dpad, frame: CGRect(x: 0, y: top, width: unit, height: unit), isRound: true, label: "D-pad"),
                Element(control: .button(.back), frame: CGRect(x: unit - small, y: top, width: small, height: small),
                        isRound: true, label: "View"),
                Element(control: .button(.leftStickButton), frame: stickButtonFrame(.left, unit: unit), isRound: true, label: "L3"),
                Element(control: .leftStick, frame: stickFrame(.left, unit: unit), isRound: true, label: "Left Stick"),
            ]
        case .right:
            // The buttons keep their place on the screen: the group grows inward, to the left.
            let origin = unit * stickScale + gap
            let size = unit * 0.32
            func face(_ button: GamepadButtons, _ label: String, _ x: CGFloat, _ y: CGFloat) -> Element {
                Element(control: .button(button),
                        frame: CGRect(x: origin + x * unit - size / 2, y: top + y * unit - size / 2, width: size, height: size),
                        isRound: true, label: label)
            }
            return [
                Element(control: .button(.rightShoulder), frame: CGRect(x: origin, y: 0, width: half, height: shoulderHeight),
                        isRound: false, label: "RB"),
                Element(control: .rightTrigger, frame: CGRect(x: origin + half + gap, y: 0, width: half, height: shoulderHeight),
                        isRound: false, label: "RT"),
                Element(control: .button(.start), frame: CGRect(x: origin, y: top, width: small, height: small), isRound: true, label: "Menu"),
                face(.y, "Y", 0.5, 0.18),
                face(.x, "X", 0.18, 0.5),
                face(.b, "B", 0.82, 0.5),
                face(.a, "A", 0.5, 0.82),
                Element(control: .button(.rightStickButton), frame: stickButtonFrame(.right, unit: unit), isRound: true, label: "R3"),
                Element(control: .rightStick, frame: stickFrame(.right, unit: unit), isRound: true, label: "Right Stick"),
            ]
        }
    }

    /// The square of the group's stick.
    public static func stickFrame(_ group: Group, unit: CGFloat) -> CGRect {
        let stick = unit * stickScale
        let top = shoulderHeight + gap
        switch group {
        case .left: return CGRect(x: unit + gap, y: top + unit - stick, width: stick, height: stick)
        case .right: return CGRect(x: 0, y: top + unit - stick, width: stick, height: stick)
        }
    }

    /// The small L3 / R3 button (G-86): the size of View / Menu, in the middle of the room above the group's stick.
    private static func stickButtonFrame(_ group: Group, unit: CGFloat) -> CGRect {
        let stick = stickFrame(group, unit: unit)
        let small = unit * 0.2
        let top = shoulderHeight + gap
        return CGRect(x: stick.minX + (stick.width - small) / 2, y: top + (stick.minY - top - small) / 2, width: small, height: small)
    }

    /// Whether `point` (in the group's coordinates) is on the group's stick, its edges included.
    public static func isOnStick(_ point: CGPoint, in group: Group, unit: CGFloat) -> Bool {
        contains(stickFrame(group, unit: unit), point)
    }

    /// What a finger at `point` (in the group's coordinates) presses of the buttons, the triggers and the D-pad: one
    /// control, or two D-pad directions on a diagonal. Nothing outside the group, in the middle of the D-pad or on the stick
    /// (a stick follows the finger that began on it: `VirtualGamepadTouches`).
    public static func state(at point: CGPoint, in group: Group, unit: CGFloat) -> GamepadState {
        guard unit > 0, point.x >= 0, point.x <= width(unit: unit), point.y >= 0, point.y <= height(unit: unit),
              !isOnStick(point, in: group, unit: unit) else { return .neutral }
        let elements = elements(group, unit: unit)
        // The shoulder row and View / Menu first: the small buttons sit in the corners of the D-pad's and the face
        // buttons' squares.
        for element in elements where isSmallControl(element) && contains(element.frame, point) {
            return state(of: element.control, at: point, in: element.frame)
        }
        switch group {
        case .left:
            guard let dpad = elements.first(where: { $0.control == .dpad }), contains(dpad.frame, point) else { return .neutral }
            return state(of: .dpad, at: point, in: dpad.frame)
        case .right:
            // The nearest face button, within a reach a little larger than the button.
            let faces = elements.filter(isFaceButton)
            guard let nearest = faces.min(by: { distance($0.frame, point) < distance($1.frame, point) }),
                  distance(nearest.frame, point) <= nearest.frame.width * 0.75 else { return .neutral }
            return state(of: nearest.control, at: point, in: nearest.frame)
        }
    }

    /// How far a finger at `point` pushes the stick whose square is `frame`: the offset from the middle over the radius,
    /// up and right positive, kept inside the circle (the finger may have slid off the stick), 0 inside the dead zone and
    /// from 0 at its edge outside it.
    public static func stickValue(at point: CGPoint, in frame: CGRect) -> GamepadStick {
        let radius = frame.width / 2
        guard radius > 0 else { return .center }
        var x = (point.x - frame.midX) / radius
        var y = (frame.midY - point.y) / radius
        let length = (x * x + y * y).squareRoot()
        guard length > stickDeadZone else { return .center }
        let scale = (min(length, 1) - stickDeadZone) / (1 - stickDeadZone) / length
        x *= scale
        y *= scale
        return GamepadStick(x: Float(x), y: Float(y))
    }

    private static func state(of control: Control, at point: CGPoint, in frame: CGRect) -> GamepadState {
        switch control {
        case .button(let button): return GamepadState(buttons: button)
        case .leftTrigger: return GamepadState(leftTrigger: 1)
        case .rightTrigger: return GamepadState(rightTrigger: 1)
        case .leftStick, .rightStick: return .neutral
        case .dpad:
            let dx = point.x - frame.midX
            let dy = point.y - frame.midY
            // A dead zone in the middle, so that resting a thumb there presses nothing.
            guard (dx * dx + dy * dy).squareRoot() >= frame.width * 0.12 else { return .neutral }
            // Eight ways: a direction is pressed within 67.5° of it (tan 22.5° ≈ 0.414).
            var buttons: GamepadButtons = []
            if -dy > abs(dx) * 0.414 { buttons.insert(.dpadUp) }
            if dy > abs(dx) * 0.414 { buttons.insert(.dpadDown) }
            if -dx > abs(dy) * 0.414 { buttons.insert(.dpadLeft) }
            if dx > abs(dy) * 0.414 { buttons.insert(.dpadRight) }
            return GamepadState(buttons: buttons)
        }
    }

    /// The shoulder row, View / Menu and L3 / R3.
    private static func isSmallControl(_ element: Element) -> Bool {
        switch element.control {
        case .dpad, .leftStick, .rightStick: false
        default: !isFaceButton(element)
        }
    }

    private static func isFaceButton(_ element: Element) -> Bool {
        guard case .button(let button) = element.control else { return false }
        return [GamepadButtons.a, .b, .x, .y].contains(button)
    }

    /// `frame` with all its edges (`CGRect.contains` leaves out the right and bottom ones; Rust's `Rect::contains` does not).
    private static func contains(_ frame: CGRect, _ point: CGPoint) -> Bool {
        point.x >= frame.minX && point.x <= frame.maxX && point.y >= frame.minY && point.y <= frame.maxY
    }

    private static func distance(_ frame: CGRect, _ point: CGPoint) -> CGFloat {
        let dx = point.x - frame.midX
        let dy = point.y - frame.midY
        return (dx * dx + dy * dy).squareRoot()
    }
}

import DMClientUI
import DMGamepad
import DMInput
import DMLocalization
import SwiftUI
import UIKit

/// The on-screen game pad over the window, for apps that show it (`KeyPaletteController.showsVirtualGamepad`): the
/// D-pad group with the left stick in the bottom-left corner and the face buttons with the right stick in the
/// bottom-right one (`VirtualGamepadLayout`, G-85 / I-56), above the text bar in text mode. What it presses joins the game
/// controllers' input (`GamepadMonitor.setVirtualState`) and is sent as the keys of the app's profile, or as a pad where
/// the app gets one (its triggers are either let go or fully pressed). It covers only its two groups: touches elsewhere
/// reach the window.
struct VirtualGamepadOverlay: View {
    let stage: WindowStage
    /// On a half of its own below the fold: as large as it allows, halfway up, where the thumbs of two hands are.
    var hasOwnArea = false

    var body: some View {
        GeometryReader { geometry in
            let area = geometry.size
            // The text bar and the software keyboard cover the area from the bottom (global coordinates).
            let visibleHeight = min(area.height, (stage.textBarTop ?? .infinity) - geometry.frame(in: .global).minY)
            let unit = Self.unit(for: area, hasOwnArea: hasOwnArea)
            let width = VirtualGamepadLayout.width(unit: unit)
            let height = VirtualGamepadLayout.height(unit: unit)
            let y = hasOwnArea ? area.height / 2 : max(visibleHeight - Self.margin - height / 2, height / 2)
            ZStack {
                VirtualGamepadGroup(group: .left, unit: unit)
                    .frame(width: width, height: height)
                    .position(x: Self.margin + width / 2, y: y)
                VirtualGamepadGroup(group: .right, unit: unit)
                    .frame(width: width, height: height)
                    .position(x: area.width - Self.margin - width / 2, y: y)
            }
        }
        // The home indicator's swipe waits for a second one, so that the D-pad near the bottom is not taken by it.
        .defersSystemGestures(on: .bottom)
        // Shown, it counts as a pad even while nothing is touched: the server can show its controller before the first
        // press.
        .onAppear { GamepadMonitor.shared.setVirtualPadShown(true) }
        .onDisappear {
            VirtualGamepadInput.shared.reset()
            GamepadMonitor.shared.setVirtualPadShown(false)
        }
    }

    private static let margin: CGFloat = 16
    /// The least room between the two groups.
    private static let middle: CGFloat = 20

    /// The side of the D-pad (`VirtualGamepadLayout`'s unit): about a thumb's reach, smaller on a phone, and small enough
    /// that the two groups leave room between them and take at most half the height.
    private static func unit(for area: CGSize, hasOwnArea: Bool) -> CGFloat {
        let preferred: CGFloat = UIDevice.current.userInterfaceIdiom == .phone && !hasOwnArea ? 120 : 160
        let fitting = (area.width / 2 - margin - middle / 2 - VirtualGamepadLayout.gap) / (1 + VirtualGamepadLayout.stickScale)
        // Its height is linear in the unit.
        let base = VirtualGamepadLayout.height(unit: 0)
        let high = hasOwnArea ? (area.height - margin - base) / (VirtualGamepadLayout.height(unit: 1) - base) : area.height / 2
        return max(min(preferred, fitting, high), 60)
    }
}

/// The two groups of the on-screen pad as one pad.
@MainActor
final class VirtualGamepadInput {
    static let shared = VirtualGamepadInput()

    private var left = GamepadState.neutral
    private var right = GamepadState.neutral

    func set(_ state: GamepadState, for group: VirtualGamepadLayout.Group) {
        switch group {
        case .left: left = state
        case .right: right = state
        }
        GamepadMonitor.shared.setVirtualState(left.merged(with: right))
    }

    /// The pad went away: nothing of it is pressed.
    func reset() {
        left = .neutral
        right = .neutral
        GamepadMonitor.shared.setVirtualState(.neutral)
    }
}

private struct VirtualGamepadGroup: UIViewRepresentable {
    let group: VirtualGamepadLayout.Group
    let unit: CGFloat

    func makeUIView(context: Context) -> VirtualGamepadGroupView {
        VirtualGamepadGroupView(group: group, unit: unit)
    }

    func updateUIView(_ view: VirtualGamepadGroupView, context: Context) {
        view.unit = unit
    }
}

/// One group of the pad. A finger that begins on the stick moves it until it lifts; any other finger presses what is under
/// it and follows it as it slides (from one face button to the next, around the D-pad); several fingers press together
/// (`VirtualGamepadTouches`). L3 / R3 are the small buttons above the sticks, or a double tap on a stick whose second touch
/// stays down (G-86, I-57).
final class VirtualGamepadGroupView: UIView {
    private let group: VirtualGamepadLayout.Group
    private var touches: VirtualGamepadTouches
    /// The number `VirtualGamepadTouches` knows each finger by.
    private var touchNumbers: [ObjectIdentifier: Int] = [:]
    private var nextTouchNumber = 0
    private var pressed = GamepadState.neutral

    /// The side of the D-pad; a new size lets go of every finger.
    var unit: CGFloat {
        didSet {
            guard unit != oldValue else { return }
            touches = VirtualGamepadTouches(group: group, unit: unit)
            touchNumbers.removeAll()
            publish()
            setNeedsDisplay()
        }
    }

    init(group: VirtualGamepadLayout.Group, unit: CGFloat) {
        self.group = group
        self.unit = unit
        touches = VirtualGamepadTouches(group: group, unit: unit)
        super.init(frame: .zero)
        isMultipleTouchEnabled = true
        isOpaque = false
        backgroundColor = .clear
        contentMode = .redraw
        isAccessibilityElement = true
        accessibilityLabel = L10n.text("On-Screen Game Pad")
        accessibilityIdentifier = group == .left ? "VirtualGamepadLeft" : "VirtualGamepadRight"
        accessibilityTraits = .allowsDirectInteraction
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    // The video view keeps the first responder (keys mode); the pad never takes it.
    override var canBecomeFirstResponder: Bool { false }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        for touch in touches {
            nextTouchNumber += 1
            touchNumbers[ObjectIdentifier(touch)] = nextTouchNumber
            self.touches.began(nextTouchNumber, at: touch.location(in: self), time: touch.timestamp)
        }
        publish()
    }

    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
        for touch in touches {
            guard let number = touchNumbers[ObjectIdentifier(touch)] else { continue }
            self.touches.moved(number, to: touch.location(in: self), time: touch.timestamp)
        }
        publish()
    }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) { lift(touches, isCancelled: false) }
    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) { lift(touches, isCancelled: true) }

    /// A cancelled touch is never a tap on the stick.
    private func lift(_ touches: Set<UITouch>, isCancelled: Bool) {
        for touch in touches {
            guard let number = touchNumbers.removeValue(forKey: ObjectIdentifier(touch)) else { continue }
            self.touches.ended(number, time: isCancelled ? nil : touch.timestamp)
        }
        publish()
    }

    private func publish() {
        let state = touches.state
        guard state != pressed else { return }
        pressed = state
        setNeedsDisplay()
        VirtualGamepadInput.shared.set(state, for: group)
    }

    override func draw(_ rect: CGRect) {
        let elements = VirtualGamepadLayout.elements(group, unit: unit)
        for element in elements {
            if let stick = stickValue(element.control) {
                drawStick(in: element.frame, value: stick, isPressedIn: isPressedIn(element.control))
                continue
            }
            let isPressed = isPressed(element.control)
            let path = element.isRound
                ? UIBezierPath(ovalIn: element.frame.insetBy(dx: 1, dy: 1))
                : UIBezierPath(roundedRect: element.frame.insetBy(dx: 1, dy: 1), cornerRadius: 10)
            UIColor.black.withAlphaComponent(isPressed ? 0.55 : 0.3).setFill()
            path.fill()
            UIColor.white.withAlphaComponent(isPressed ? 0.9 : 0.45).setStroke()
            path.lineWidth = 1.5
            path.stroke()
            if element.control == .dpad {
                drawDpad(in: element.frame)
            } else {
                drawLabel(label(for: element), in: element.frame, isPressed: isPressed)
            }
        }
    }

    private func isPressed(_ control: VirtualGamepadLayout.Control) -> Bool {
        switch control {
        case .button(let button): pressed.buttons.contains(button)
        case .leftTrigger: pressed.leftTrigger > 0
        case .rightTrigger: pressed.rightTrigger > 0
        case .dpad: !pressed.buttons.isDisjoint(with: [.dpadUp, .dpadDown, .dpadLeft, .dpadRight])
        case .leftStick: pressed.leftStick != .center
        case .rightStick: pressed.rightStick != .center
        }
    }

    private func stickValue(_ control: VirtualGamepadLayout.Control) -> GamepadStick? {
        switch control {
        case .leftStick: pressed.leftStick
        case .rightStick: pressed.rightStick
        default: nil
        }
    }

    /// Whether the stick is pressed in (L3 / R3, from its button or a double tap).
    private func isPressedIn(_ control: VirtualGamepadLayout.Control) -> Bool {
        switch control {
        case .leftStick: pressed.buttons.contains(.leftStickButton)
        case .rightStick: pressed.buttons.contains(.rightStickButton)
        default: false
        }
    }

    /// The stick's base and its knob, moved as far as the stick is pushed (up is up on the screen); the base is dark and its
    /// edge bright while the stick is pressed in.
    private func drawStick(in frame: CGRect, value: GamepadStick, isPressedIn: Bool) {
        let isPushed = value != .center
        let base = UIBezierPath(ovalIn: frame.insetBy(dx: 1, dy: 1))
        UIColor.black.withAlphaComponent(isPressedIn ? 0.55 : 0.3).setFill()
        base.fill()
        UIColor.white.withAlphaComponent(isPushed || isPressedIn ? 0.9 : 0.45).setStroke()
        base.lineWidth = 1.5
        base.stroke()
        let knob = frame.width * 0.45
        let reach = (frame.width - knob) / 2
        let center = CGPoint(x: frame.midX + CGFloat(value.x) * reach, y: frame.midY - CGFloat(value.y) * reach)
        let path = UIBezierPath(ovalIn: CGRect(x: center.x - knob / 2, y: center.y - knob / 2, width: knob, height: knob))
        UIColor.white.withAlphaComponent(isPushed ? 0.75 : 0.45).setFill()
        path.fill()
    }

    /// The four arrows of the D-pad, the pressed ones bright.
    private func drawDpad(in frame: CGRect) {
        let arm = frame.width * 0.13
        let reach = frame.width * 0.36
        let directions: [(GamepadButtons, CGFloat, CGFloat)] = [(.dpadUp, 0, -1), (.dpadDown, 0, 1), (.dpadLeft, -1, 0), (.dpadRight, 1, 0)]
        for (button, x, y) in directions {
            let tip = CGPoint(x: frame.midX + x * reach, y: frame.midY + y * reach)
            let base = CGPoint(x: frame.midX + x * (reach - arm * 1.4), y: frame.midY + y * (reach - arm * 1.4))
            let path = UIBezierPath()
            path.move(to: tip)
            path.addLine(to: CGPoint(x: base.x + y * arm, y: base.y + x * arm))
            path.addLine(to: CGPoint(x: base.x - y * arm, y: base.y - x * arm))
            path.close()
            UIColor.white.withAlphaComponent(pressed.buttons.contains(button) ? 0.95 : 0.5).setFill()
            path.fill()
        }
    }

    private func label(for element: VirtualGamepadLayout.Element) -> String {
        switch element.control {
        case .button(.back): "⧉"
        case .button(.start): "≡"
        default: element.label
        }
    }

    private func drawLabel(_ text: String, in frame: CGRect, isPressed: Bool) {
        let font = UIFont.systemFont(ofSize: min(frame.height * 0.42, 20), weight: .bold)
        let attributes: [NSAttributedString.Key: Any] = [
            .font: font,
            .foregroundColor: UIColor.white.withAlphaComponent(isPressed ? 1 : 0.75),
        ]
        let size = (text as NSString).size(withAttributes: attributes)
        (text as NSString).draw(at: CGPoint(x: frame.midX - size.width / 2, y: frame.midY - size.height / 2), withAttributes: attributes)
    }
}

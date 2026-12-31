import DMInput
import DMLocalization
import SwiftUI
import UIKit

/// The trackpad below the fold: fingers on it move the cursor of the window above (`RemotePointerInput.attach(trackpad:)`).
struct DeckTrackpad: UIViewRepresentable {
    let canvas: RemoteCanvasView

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeUIView(context: Context) -> UIView {
        let view = UIView()
        view.isMultipleTouchEnabled = true
        view.backgroundColor = .secondarySystemFill
        view.layer.cornerRadius = 14
        view.layer.cornerCurve = .continuous
        view.isAccessibilityElement = true
        view.accessibilityLabel = L10n.text("Trackpad")
        view.accessibilityIdentifier = "DeckTrackpad"
        view.accessibilityTraits = .allowsDirectInteraction
        return view
    }

    func updateUIView(_ view: UIView, context: Context) {
        // Once for each window: an update of a trackpad that is on its way out does not take the window back from the new one.
        guard context.coordinator.canvas !== canvas else { return }
        context.coordinator.canvas?.detach(trackpad: view)
        context.coordinator.canvas = canvas
        canvas.attach(trackpad: view)
    }

    /// Another panel's trackpad may be attached already: SwiftUI makes the new view before it takes the old one down.
    static func dismantleUIView(_ view: UIView, coordinator: Coordinator) { coordinator.canvas?.detach(trackpad: view) }

    @MainActor final class Coordinator {
        weak var canvas: RemoteCanvasView?
    }
}

/// A mouse button or the wheel beside the trackpad, at the cursor of the window above.
struct DeckMouseControl: UIViewRepresentable {
    enum Kind: Equatable {
        case button(MouseButton)
        case wheel
    }
    let kind: Kind
    let canvas: RemoteCanvasView

    func makeUIView(context: Context) -> DeckMouseControlView { DeckMouseControlView(kind: kind) }

    func updateUIView(_ view: DeckMouseControlView, context: Context) { view.canvas = canvas }

    static func dismantleUIView(_ view: DeckMouseControlView, coordinator: ()) { view.letGo() }
}

/// A button is down for as long as a finger is on it. The wheel turns with the finger, a notch at a time, as a mouse's does: down
/// is toward the user and scrolls down. A tap on it clicks the middle button.
final class DeckMouseControlView: UIView {
    private let kind: DeckMouseControl.Kind
    private var finger: UITouch?
    private var wheel = WheelDrag()
    /// The button this view holds down now.
    private var heldButton: MouseButton?
    /// How far the ridges of the wheel are shifted.
    private var ridgeOffset: CGFloat = 0
    private let click = UIImpactFeedbackGenerator(style: .light)
    private let notch = UISelectionFeedbackGenerator()

    weak var canvas: RemoteCanvasView? {
        willSet { if newValue !== canvas { letGo() } }
    }

    init(kind: DeckMouseControl.Kind) {
        self.kind = kind
        super.init(frame: .zero)
        isOpaque = false
        backgroundColor = .clear
        contentMode = .redraw
        isAccessibilityElement = true
        switch kind {
        case .button(.right):
            accessibilityLabel = L10n.text("Right Mouse Button")
            accessibilityIdentifier = "DeckRightButton"
            accessibilityTraits = .button
        case .button:
            accessibilityLabel = L10n.text("Left Mouse Button")
            accessibilityIdentifier = "DeckLeftButton"
            accessibilityTraits = .button
        case .wheel:
            accessibilityLabel = L10n.text("Mouse Wheel")
            accessibilityIdentifier = "DeckWheel"
            accessibilityTraits = .adjustable
        }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    /// The finger lifted or the control goes: what it holds is let go.
    func letGo() {
        if let heldButton { canvas?.releasePadButton(heldButton) }
        heldButton = nil
        finger = nil
        setNeedsDisplay()
    }

    private func press(_ button: MouseButton) {
        click.impactOccurred()
        heldButton = button
        canvas?.pressPadButton(button)
    }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard finger == nil, let touch = touches.first else { return }
        finger = touch
        switch kind {
        case .button(let button): press(button)
        case .wheel: wheel = WheelDrag(start: touch.location(in: self).y)
        }
        setNeedsDisplay()
    }

    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard kind == .wheel, let finger, touches.contains(finger) else { return }
        let y = finger.location(in: self).y
        ridgeOffset += y - finger.previousLocation(in: self).y
        let notches = wheel.moved(to: y)
        if notches != 0 {
            notch.selectionChanged()
            canvas?.turnPadWheel(notches: notches)
        }
        setNeedsDisplay()
    }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard let finger, touches.contains(finger) else { return }
        if kind == .wheel, wheel.isTap { press(.other) }
        letGo()
    }

    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard let finger, touches.contains(finger) else { return }
        letGo()
    }

    // VoiceOver: a double tap clicks, a swipe up or down turns the wheel.
    override func accessibilityActivate() -> Bool {
        switch kind {
        case .button(let button): press(button)
        case .wheel: press(.other)
        }
        letGo()
        return true
    }

    override func accessibilityIncrement() { canvas?.turnPadWheel(notches: 1) }
    override func accessibilityDecrement() { canvas?.turnPadWheel(notches: -1) }

    override func draw(_ rect: CGRect) {
        let shape = UIBezierPath(roundedRect: bounds, cornerRadius: 14)
        (finger == nil ? UIColor.systemGray4 : .systemGray2).setFill()
        shape.fill()
        guard kind == .wheel else { return }
        shape.addClip()
        UIColor.secondaryLabel.withAlphaComponent(0.35).setFill()
        let spacing = WheelDrag.notchLength
        var y = ridgeOffset.truncatingRemainder(dividingBy: spacing) - spacing
        while y < bounds.height {
            UIBezierPath(roundedRect: CGRect(x: bounds.width * 0.25, y: y, width: bounds.width * 0.5, height: 3), cornerRadius: 1.5).fill()
            y += spacing
        }
    }
}

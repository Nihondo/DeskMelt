import DMInput
import UIKit

/// A ring around the finger (the cursor, in trackpad mode) that shows when a touch changes what it does: it fills up while
/// the finger rests and may become a long press, closes with a pulse when it did, stays while lifting would right-click,
/// turns heavy while the button is held and the finger drags, and leaves differently for a right click and for the end of
/// a drag. Drawn on the canvas at a fixed size (it does not zoom with the video) and never takes a touch.
final class PointerFeedbackView: UIView {
    /// The ring's radius in points: wider than a fingertip, so that it shows around the finger.
    static let radius: CGFloat = 32
    /// How long a finger rests before the ring starts to fill up: a tap or a scroll never shows it.
    static let progressDelay: TimeInterval = 0.2

    private let ring = CAShapeLayer()
    private(set) var state = PointerFeedbackState()

    override init(frame: CGRect) {
        super.init(frame: frame)
        isUserInteractionEnabled = false
        backgroundColor = .clear
        let path = UIBezierPath(arcCenter: .zero, radius: Self.radius, startAngle: -.pi / 2, endAngle: 3 * .pi / 2, clockwise: true)
        ring.path = path.cgPath
        ring.fillColor = UIColor.clear.cgColor
        ring.strokeColor = UIColor.white.cgColor
        ring.lineWidth = 3
        ring.lineCap = .round
        ring.shadowColor = UIColor.black.cgColor
        ring.shadowOpacity = 0.55
        ring.shadowRadius = 2
        ring.shadowOffset = .zero
        ring.opacity = 0
        layer.addSublayer(ring)
        #if DEBUG
        // UI tests and probes read the phase from here.
        accessibilityIdentifier = "PointerFeedback"
        #endif
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    #if DEBUG
    override var accessibilityValue: String? {
        get { state.phase.rawValue }
        set {}
    }
    override var isAccessibilityElement: Bool {
        get { DemoWindow.isRequested }
        set {}
    }
    #endif

    private var reducesMotion: Bool { UIAccessibility.isReduceMotionEnabled }

    // MARK: Phases

    /// A finger went down at `point` (canvas coordinates): after `progressDelay` the ring fills up over `duration`.
    func beginProgress(at point: CGPoint, duration: TimeInterval) {
        reset()
        state.touchStarted()
        place(point)
        let fill = max(duration - Self.progressDelay, 0.05)
        let start = CACurrentMediaTime() + Self.progressDelay
        ring.lineWidth = 3
        ring.strokeEnd = 1
        ring.opacity = 1
        let stroke = CABasicAnimation(keyPath: "strokeEnd")
        stroke.fromValue = 0
        stroke.toValue = 1
        let appear = CABasicAnimation(keyPath: "opacity")
        appear.fromValue = 0
        appear.toValue = 1
        let group = CAAnimationGroup()
        group.animations = [stroke, appear]
        group.beginTime = start
        group.duration = fill
        group.fillMode = .backwards
        ring.add(group, forKey: "progress")
    }

    /// The long press happened (at `point` when the ring was not there yet): the ring is closed, with a pulse.
    func markArmed(at point: CGPoint) {
        if state.phase == .idle { place(point) }
        state.longPressRecognized()
        ring.removeAllAnimations()
        ring.strokeEnd = 1
        ring.opacity = 1
        ring.lineWidth = 3
        if reducesMotion {
            let flash = CABasicAnimation(keyPath: "opacity")
            flash.fromValue = 0.4
            flash.toValue = 1
            flash.duration = 0.15
            ring.add(flash, forKey: "armed")
        } else {
            let pulse = CAKeyframeAnimation(keyPath: "transform.scale")
            pulse.values = [1.0, 1.3, 1.0]
            pulse.keyTimes = [0, 0.4, 1]
            pulse.duration = 0.25
            pulse.timingFunction = CAMediaTimingFunction(name: .easeOut)
            ring.add(pulse, forKey: "armed")
        }
    }

    /// The button went down: a heavy ring that follows the finger or the cursor.
    func markDragging(at point: CGPoint) {
        if state.phase == .idle || state.phase == .progressing {
            ring.removeAllAnimations()
            place(point)
        }
        state.dragStarted()
        ring.strokeEnd = 1
        ring.opacity = 1
        ring.lineWidth = 6
    }

    /// Follows the finger or the cursor while the ring is closed or heavy.
    func move(to point: CGPoint) {
        guard state.phase == .armed || state.phase == .dragging else { return }
        place(point)
    }

    /// The finger lifted: a right click spreads out, the end of a drag shrinks, anything else just goes.
    func finish() {
        switch state.touchEnded() {
        case .cancelled: fade(duration: 0.12)
        case .rightClick: leave(scale: 1.7)
        case .dragEnded: leave(scale: 0.6)
        }
    }

    /// The finger moved on to scroll, or a second finger came: it is not a long press. A ring that is closed or heavy stays
    /// until the finger lifts.
    func cancelProgress() {
        guard state.phase == .progressing else { return }
        state.touchMovedOn()
        fade(duration: 0.12)
    }

    /// Drops the ring at once (a mode change, a new touch).
    func reset() {
        state.reset()
        ring.removeAllAnimations()
        ring.opacity = 0
    }

    // MARK: Drawing

    private func place(_ point: CGPoint) {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        ring.position = point
        CATransaction.commit()
    }

    private func fade(duration: TimeInterval) {
        let current = ring.presentation()?.opacity ?? ring.opacity
        ring.removeAllAnimations()
        ring.opacity = 0
        let fade = CABasicAnimation(keyPath: "opacity")
        fade.fromValue = current
        fade.toValue = 0
        fade.duration = duration
        ring.add(fade, forKey: "fade")
    }

    private func leave(scale: CGFloat) {
        guard !reducesMotion else {
            fade(duration: 0.2)
            return
        }
        ring.removeAllAnimations()
        ring.opacity = 0
        let group = CAAnimationGroup()
        let size = CABasicAnimation(keyPath: "transform.scale")
        size.fromValue = 1
        size.toValue = scale
        let fade = CABasicAnimation(keyPath: "opacity")
        fade.fromValue = 1
        fade.toValue = 0
        group.animations = [size, fade]
        group.duration = 0.25
        group.timingFunction = CAMediaTimingFunction(name: .easeOut)
        ring.add(group, forKey: "leave")
    }
}

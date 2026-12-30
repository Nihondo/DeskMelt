import DMClientUI
import DMInput
import DMLocalization
import SwiftUI
import UIKit

/// The keys of the keyboard below the fold, sent as a hardware keyboard's (`OnScreenKeyboardInput`): the timers for the
/// repeats and for a modifier that is held by itself, and which keyboard type a Mac server is to read the keys with.
@MainActor
final class ScreenKeyboard {
    let input = OnScreenKeyboardInput()
    var send: ((InputEvent) -> Void)?
    /// The widgets or a sheet are over the stage: a held key stops, as on `HardwareKeyboard`.
    var keepsKeysOnDevice: () -> Bool = { false }
    /// The keyboard type of the keys that were typed last, when they were typed here.
    private(set) var keyboardType: UInt32?
    private var repeatTask: Task<Void, Never>?
    private var holdTask: Task<Void, Never>?

    func down(_ key: OnScreenKeyboardLayout.Key, usage: Int, kind: OnScreenKeyboardLayout.Kind) {
        guard !keepsKeysOnDevice() else { return }
        keyboardType = kind.keyboardType
        handle(input.down(key, usage: usage))
        guard case .modifier = key.role else { return }
        holdTask?.cancel()
        holdTask = Task { [weak self] in
            try? await Task.sleep(for: .seconds(OnScreenKeyboardInput.holdTime))
            // Watched for as long as it is held: a modifier by itself has no repeat that would notice the widgets or a sheet.
            while !Task.isCancelled, let self, input.isHoldingModifier {
                if keepsKeysOnDevice() {
                    releaseAll()
                    return
                }
                input.engageHeldModifiers().forEach { self.send?($0) }
                try? await Task.sleep(for: .milliseconds(200))
            }
        }
    }

    func up(usage: Int, isCancelled: Bool = false) {
        handle(input.up(usage: usage, isCancelled: isCancelled))
    }

    /// A key of an attached keyboard was pressed, or the keyboard here has gone: its type no longer applies.
    func noteHardwareKey() { keyboardType = nil }

    func releaseAll() {
        repeatTask?.cancel()
        holdTask?.cancel()
        input.releaseAll().forEach { send?($0) }
    }

    private func handle(_ outcome: HardwareKeyRouter.Outcome) {
        outcome.events.forEach { send?($0) }
        switch outcome.repeatChange {
        case .start: startRepeating()
        case .stop: repeatTask?.cancel()
        case .none: break
        }
    }

    private func startRepeating() {
        repeatTask?.cancel()
        repeatTask = Task { [weak self] in
            try? await Task.sleep(for: HardwareKeyboard.repeatDelay)
            while !Task.isCancelled {
                guard let self else { return }
                if keepsKeysOnDevice() {
                    releaseAll()
                    return
                }
                let outcome = input.router.handle(HardwareKeyInput(phase: .repeat))
                guard outcome.handled else { return }
                outcome.events.forEach { self.send?($0) }
                try? await Task.sleep(for: HardwareKeyboard.repeatInterval)
            }
        }
    }
}

/// `ScreenKeyboardView` with the state of the modifiers that were tapped (they are the key palette's).
struct ScreenKeyboardPanel: UIViewRepresentable {
    let keyboard: ScreenKeyboard
    let kind: OnScreenKeyboardLayout.Kind
    let latch: ModifierLatch

    func makeUIView(context: Context) -> ScreenKeyboardView { ScreenKeyboardView(keyboard: keyboard, kind: kind) }

    func updateUIView(_ view: ScreenKeyboardView, context: Context) {
        view.kind = kind
        view.latch = latch
    }

    static func dismantleUIView(_ view: ScreenKeyboardView, coordinator: ()) { view.releaseAll() }
}

/// The keys, each pressed for as long as a finger is on it, with as many fingers as there are. A finger that slides stays on
/// the key it went down on, as on a real keyboard. fn turns the number row into F1 … F12 while it is held, or for the next key
/// when it is tapped.
final class ScreenKeyboardView: UIView {
    private let keyboard: ScreenKeyboard
    private var layout: OnScreenKeyboardLayout
    private var caps: [KeyCapView] = []
    /// The key and the usage it was sent as, by finger.
    private var pressed: [ObjectIdentifier: (key: OnScreenKeyboardLayout.Key, usage: Int)] = [:]
    /// fn: held by a finger, whether a key was pressed meanwhile, or on for the next key.
    private var isFunctionHeld = false
    private var isFunctionUsed = false
    private var isFunctionLatched = false
    private let feedback = UIImpactFeedbackGenerator(style: .light)

    var kind: OnScreenKeyboardLayout.Kind {
        didSet {
            guard kind != oldValue else { return }
            releaseAll()
            layout = OnScreenKeyboardLayout(kind)
            makeCaps()
        }
    }
    var latch = ModifierLatch() {
        didSet { updateCaps() }
    }

    init(keyboard: ScreenKeyboard, kind: OnScreenKeyboardLayout.Kind) {
        self.keyboard = keyboard
        self.kind = kind
        layout = OnScreenKeyboardLayout(kind)
        super.init(frame: .zero)
        isMultipleTouchEnabled = true
        accessibilityIdentifier = "ScreenKeyboard"
        makeCaps()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    // The video view keeps the first responder, for the keys of an attached keyboard.
    override var canBecomeFirstResponder: Bool { false }

    private var isFunctionOn: Bool { isFunctionHeld || isFunctionLatched }

    private func makeCaps() {
        caps.forEach { $0.removeFromSuperview() }
        caps = layout.keys.map { key in
            let cap = KeyCapView(key: key)
            cap.onActivate = { [weak self] in self?.activate(key) }
            addSubview(cap)
            return cap
        }
        updateCaps()
        setNeedsLayout()
    }

    private var unit: CGSize {
        CGSize(width: bounds.width / OnScreenKeyboardLayout.unitsWide, height: bounds.height / CGFloat(OnScreenKeyboardLayout.rowCount))
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        let unit = unit
        for cap in caps {
            let rects = cap.key.rects.map {
                CGRect(x: $0.minX * unit.width, y: $0.minY * unit.height, width: $0.width * unit.width, height: $0.height * unit.height)
            }
            let frame = rects.reduce(CGRect.null) { $0.union($1) }
            cap.frame = frame
            cap.rects = rects.map { $0.offsetBy(dx: -frame.minX, dy: -frame.minY) }
        }
    }

    private func updateCaps() {
        let down = Set(pressed.values.map(\.key.usage))
        var isShifted = latch.activeFlags & ModifierKey.shiftMask != 0
        for (key, _) in pressed.values { if key.role == .modifier(.shift) { isShifted = true } }
        for cap in caps {
            let state: ModifierLatch.State = switch cap.key.role {
            case .modifier(let modifier): latch.state(of: modifier)
            case .function: isFunctionLatched ? .once : .off
            case .character, .special: .off
            }
            cap.look = KeyCapView.Look(isPressed: down.contains(cap.key.usage), state: state, isShifted: isShifted, isFunctionOn: isFunctionOn)
        }
    }

    private func press(_ key: OnScreenKeyboardLayout.Key) -> Int {
        feedback.impactOccurred()
        if key.role == .function {
            isFunctionHeld = true
            isFunctionUsed = false
            return key.usage
        }
        let usage = isFunctionOn ? key.functionUsage ?? key.usage : key.usage
        keyboard.down(key, usage: usage, kind: kind)
        if key.role == .character || key.role == .special {
            isFunctionUsed = true
            isFunctionLatched = false
        }
        return usage
    }

    private func release(_ key: OnScreenKeyboardLayout.Key, usage: Int, isCancelled: Bool) {
        guard key.role == .function else {
            keyboard.up(usage: usage, isCancelled: isCancelled)
            return
        }
        isFunctionHeld = false
        if !isFunctionUsed, !isCancelled { isFunctionLatched.toggle() }
    }

    /// VoiceOver's double tap.
    private func activate(_ key: OnScreenKeyboardLayout.Key) {
        let usage = press(key)
        release(key, usage: usage, isCancelled: false)
        updateCaps()
    }

    func releaseAll() {
        pressed.removeAll()
        isFunctionHeld = false
        isFunctionLatched = false
        keyboard.releaseAll()
        updateCaps()
    }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        // Fingers that went down together in the order they did.
        for touch in touches.sorted(by: { $0.timestamp < $1.timestamp }) {
            let point = touch.location(in: self)
            let unit = unit
            guard unit.width > 0, unit.height > 0,
                  let key = layout.key(at: CGPoint(x: point.x / unit.width, y: point.y / unit.height)),
                  !pressed.values.contains(where: { $0.key == key }) else { continue }
            pressed[ObjectIdentifier(touch)] = (key, press(key))
        }
        updateCaps()
    }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) { ended(touches, isCancelled: false) }
    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) { ended(touches, isCancelled: true) }

    private func ended(_ touches: Set<UITouch>, isCancelled: Bool) {
        for touch in touches {
            guard let (key, usage) = pressed.removeValue(forKey: ObjectIdentifier(touch)) else { continue }
            release(key, usage: usage, isCancelled: isCancelled)
        }
        updateCaps()
    }
}

/// One key as it is drawn; the keyboard takes the touches.
private final class KeyCapView: UIView {
    struct Look: Equatable {
        var isPressed = false
        var state = ModifierLatch.State.off
        var isShifted = false
        var isFunctionOn = false
    }

    let key: OnScreenKeyboardLayout.Key
    var onActivate: (() -> Void)?
    /// Where the key is in this view (two parts for Return).
    var rects: [CGRect] = [] {
        didSet { if rects != oldValue { setNeedsDisplay() } }
    }
    var look = Look() {
        didSet {
            guard look != oldValue else { return }
            accessibilityValue = KeyPaletteText.stateDescription(look.state)
            setNeedsDisplay()
        }
    }

    init(key: OnScreenKeyboardLayout.Key) {
        self.key = key
        super.init(frame: .zero)
        isOpaque = false
        backgroundColor = .clear
        contentMode = .redraw
        isUserInteractionEnabled = false
        isAccessibilityElement = true
        accessibilityTraits = .keyboardKey
        accessibilityIdentifier = String(format: "ScreenKey.%02X", key.usage)
        accessibilityLabel = key.usage == 0x2C ? L10n.text("Space") : key.label
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    override func accessibilityActivate() -> Bool {
        onActivate?()
        return true
    }

    override func draw(_ rect: CGRect) {
        guard let main = rects.last, let first = rects.first else { return }
        let isOn = look.state != .off
        fill.setFill()
        let path = UIBezierPath()
        let gap: CGFloat = min(3, bounds.height * 0.06)
        for rect in rects { path.append(UIBezierPath(roundedRect: rect.insetBy(dx: gap, dy: gap), cornerRadius: min(7, rect.height * 0.18))) }
        path.fill()

        let ink: UIColor = isOn && !look.isPressed ? .white : .label
        // Return's sign goes where both of its parts are.
        let area = rects.count > 1 ? CGRect(x: main.minX, y: first.minY, width: main.width, height: main.height) : main
        let size = min(area.height, 56)
        if look.isFunctionOn, let label = key.functionLabel {
            draw(label, size: size * 0.34, color: ink, at: CGPoint(x: area.midX, y: area.midY))
        } else if let shifted = key.shiftedLabel {
            draw(shifted, size: size * 0.3, color: look.isShifted ? ink : ink.withAlphaComponent(0.55), at: CGPoint(x: area.midX, y: area.midY - size * 0.2))
            draw(key.label, size: size * 0.34, color: look.isShifted ? ink.withAlphaComponent(0.55) : ink, at: CGPoint(x: area.midX, y: area.midY + size * 0.17))
        } else {
            let scale: CGFloat = key.role == .character ? 0.42 : key.label.count > 1 ? 0.3 : 0.4
            draw(key.label, size: (area.height < size * 0.7 ? size * 1.4 : size) * scale, color: ink, at: CGPoint(x: area.midX, y: area.midY))
        }
        if look.state == .locked {
            ink.setFill()
            UIBezierPath(roundedRect: CGRect(x: area.midX - 8, y: area.maxY - gap - 5, width: 16, height: 2), cornerRadius: 1).fill()
        }
    }

    /// A key stands out from what is behind it: white in the light appearance, a lighter grey in the dark one.
    private var fill: UIColor {
        if look.isPressed { return .systemGray2 }
        switch look.state {
        case .locked: return .tintColor
        case .once: return .tintColor.withAlphaComponent(0.6)
        case .off: break
        }
        guard key.role == .character || key.usage == 0x2C else { return .systemGray4 }
        return traitCollection.userInterfaceStyle == .dark ? .systemGray3 : .systemBackground
    }

    private func draw(_ text: String, size: CGFloat, color: UIColor, at center: CGPoint) {
        // These arrows are drawn as emoji unless told otherwise.
        let text = ["↩", "↖", "↘"].contains(text) ? text + "\u{FE0E}" : text
        let string = NSAttributedString(string: text, attributes: [.font: UIFont.systemFont(ofSize: max(size, 8), weight: .medium), .foregroundColor: color])
        let bounds = string.size()
        string.draw(at: CGPoint(x: center.x - bounds.width / 2, y: center.y - bounds.height / 2))
    }
}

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
        if context.coordinator.canvas !== canvas { context.coordinator.canvas?.detachTrackpad() }
        context.coordinator.canvas = canvas
        canvas.attach(trackpad: view)
    }

    static func dismantleUIView(_ view: UIView, coordinator: Coordinator) { coordinator.canvas?.detachTrackpad() }

    @MainActor final class Coordinator {
        weak var canvas: RemoteCanvasView?
    }
}

import CoreGraphics

// parity: P-stage-input-state
/// What the stage types, points and plays with on this device, and what its three buttons make of it (G-121, I-77 / A-80):
/// a lit button is what is shown now, and pressed again it goes. The Rust side is `dm_client_core::stage_input_state`; both are
/// checked against `Tests/Fixtures/stage/stage-input-state.json`.
public struct StageInputState: Equatable, Sendable {
    /// How the stage is laid out.
    public enum Layout: String, CaseIterable, Sendable {
        /// The window over the whole stage.
        case whole
        /// Handheld Mode, as the user asked: the window above, one of the three below.
        case split
        /// Handheld Mode at the fold of the screen, which the user cannot leave.
        case fold
        /// Headless Mode: one of the three, and no picture.
        case controls
    }

    public enum Button: String, CaseIterable, Sendable {
        /// This device's own keyboard, with the text bar.
        case deviceKeyboard
        /// The drawn keyboard with the trackpad.
        case keyboardTrackpad
        /// The on-screen game pad.
        case gamepad
        /// The menu's row "Handheld Mode", which is on whatever the lower half shows.
        case handheldMode
    }

    public var layout: Layout
    /// This device's keyboard types.
    public var isTyping: Bool
    /// The app shows the on-screen game pad.
    public var showsGamepad: Bool
    /// This device's keyboard was up when the two halves came, and comes back after them.
    public var returnsToTyping: Bool

    public init(layout: Layout, isTyping: Bool, showsGamepad: Bool, returnsToTyping: Bool = false) {
        self.layout = layout
        self.isTyping = isTyping
        self.showsGamepad = showsGamepad
        self.returnsToTyping = returnsToTyping
    }

    /// The least width of a stage whose bar has the game pad's button: a phone held upright has the menu's row only.
    public static let gamepadMinimumWidth: CGFloat = 480

    /// The buttons in their order. `hasHalves`: the stage is in two halves or has the room for them.
    public static func buttons(hasHalves: Bool, width: CGFloat) -> [Button] {
        if hasHalves { return [.deviceKeyboard, .keyboardTrackpad, .gamepad] }
        return width >= gamepadMinimumWidth ? [.deviceKeyboard, .gamepad] : [.deviceKeyboard]
    }

    /// What is below the window, or in its place in Headless Mode.
    public var panel: Button { showsGamepad ? .gamepad : isTyping ? .deviceKeyboard : .keyboardTrackpad }

    public func isOn(_ button: Button) -> Bool {
        switch (layout, button) {
        case (.whole, .deviceKeyboard): isTyping
        case (.whole, .gamepad): showsGamepad
        case (.whole, _): false
        case (_, .handheldMode): layout != .controls
        default: panel == button
        }
    }

    public func pressing(_ button: Button) -> StageInputState {
        var next = self
        switch layout {
        case .whole:
            switch button {
            // Both can be over the window at once.
            case .deviceKeyboard:
                next.isTyping.toggle()
                next.returnsToTyping = false
            case .gamepad: next.showsGamepad.toggle()
            case .keyboardTrackpad, .handheldMode:
                next = moved(to: .split)
                next.showsGamepad = false
            }
        case .split where isOn(button):
            // The keyboard that is put away here does not come back in one piece.
            if button == .deviceKeyboard { next.returnsToTyping = false }
            next.show(.keyboardTrackpad)
            next = next.moved(to: .whole)
        case .fold where isOn(button): if button != .handheldMode { next.show(.keyboardTrackpad) }
        default: if button != .handheldMode { next.show(button) }
        }
        return next
    }

    /// The stage came into two halves or left them, by a button or by itself (a fold, a stage that got too small): a device that
    /// types with its own keyboard comes in with the drawn one, and has its own again when it leaves.
    public func moved(to layout: Layout) -> StageInputState {
        var next = self
        next.layout = layout
        switch (self.layout == .whole, layout == .whole) {
        case (true, false):
            next.returnsToTyping = returnsToTyping || isTyping
            next.isTyping = false
        case (false, true):
            next.isTyping = isTyping || returnsToTyping
            next.returnsToTyping = false
        default: break
        }
        return next
    }

    private mutating func show(_ panel: Button) {
        isTyping = panel == .deviceKeyboard
        showsGamepad = panel == .gamepad
    }
}

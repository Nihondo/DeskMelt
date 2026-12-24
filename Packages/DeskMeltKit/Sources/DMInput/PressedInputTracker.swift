import CoreGraphics

/// The keys and mouse buttons a client has pressed on the server and not yet released, so that they can be let go
/// when the client goes away (a key-up or button-up that was in flight is never delivered then). Not thread safe:
/// the injector's queue owns it.
public struct PressedInputTracker: Sendable {
    /// What has to be released.
    public struct Release: Equatable, Sendable {
        public var buttons: [(button: MouseButton, point: CGPoint)]
        public var keyCodes: [UInt16]

        public static func == (lhs: Release, rhs: Release) -> Bool {
            lhs.keyCodes == rhs.keyCodes && lhs.buttons.count == rhs.buttons.count
                && zip(lhs.buttons, rhs.buttons).allSatisfy { $0.button == $1.button && $0.point == $1.point }
        }
    }

    private struct Held {
        var streamID: UInt32
        var point: CGPoint
    }

    private var buttons: [MouseButton: Held] = [:]
    private var keyCodes: Set<UInt16> = []

    public init() {}

    public var isEmpty: Bool { buttons.isEmpty && keyCodes.isEmpty }

    public mutating func buttonDown(_ button: MouseButton, streamID: UInt32, at point: CGPoint) {
        buttons[button] = Held(streamID: streamID, point: point)
    }

    /// The pointer moved while `button` is held (a release goes where it was last).
    public mutating func buttonMoved(_ button: MouseButton, to point: CGPoint) {
        buttons[button]?.point = point
    }

    public mutating func buttonUp(_ button: MouseButton) {
        buttons[button] = nil
    }

    public mutating func keyDown(_ keyCode: UInt16) {
        keyCodes.insert(keyCode)
    }

    public mutating func keyUp(_ keyCode: UInt16) {
        keyCodes.remove(keyCode)
    }

    public func isKeyDown(_ keyCode: UInt16) -> Bool {
        keyCodes.contains(keyCode)
    }

    /// The flags of the modifier keys held (pressed by `flagsChanged`): each one's modifier and its left or right
    /// device bit. Caps Lock is a toggle and is never held here.
    public var heldModifierFlags: UInt64 {
        keyCodes.reduce(0) { flags, keyCode in
            guard keyCode != 0x39, let mask = ModifierKey.mask(forKeyCode: keyCode) else { return flags }
            return flags | mask | (ModifierKey.deviceBits(forKeyCode: keyCode)?.key ?? 0)
        }
    }

    /// Takes what is to be released and forgets it. With a stream, only the buttons pressed on it (its window is gone;
    /// the keys belong to the client's keyboard, not to a window); without one, everything.
    public mutating func takeReleases(streamID: UInt32? = nil) -> Release {
        let released = buttons.filter { streamID == nil || $0.value.streamID == streamID }
        for button in released.keys { buttons[button] = nil }
        let keys = streamID == nil ? keyCodes.sorted() : []
        if streamID == nil { keyCodes.removeAll() }
        return Release(buttons: released.sorted { $0.key.rawValue < $1.key.rawValue }.map { ($0.key, $0.value.point) },
                       keyCodes: keys)
    }
}

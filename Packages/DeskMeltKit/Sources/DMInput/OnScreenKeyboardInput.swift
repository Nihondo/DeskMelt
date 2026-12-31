import Foundation

// parity: P-on-screen-keyboard-input
/// What the keys drawn on the screen send. They go through a `HardwareKeyRouter` of their own, so that the key mapping,
/// the JIS keys and the repeats are those of a hardware keyboard, and what they are says nothing about a keyboard that is attached.
///
/// A modifier works in both ways a finger may use it: held while another key is pressed (or for `holdTime`) it is down on the
/// remote machine as on a real keyboard; tapped by itself it applies to the next key and, tapped twice, stays down, like the key
/// palette's (`onModifierTap`). A tap by itself sends nothing: a lone ⌘ would open the Start menu of a Windows machine.
///
/// The Rust side is `dm_client_core::on_screen_keyboard_input`; both walk `Tests/Fixtures/input/on-screen-keyboard-input.json`.
@MainActor
public final class OnScreenKeyboardInput {
    /// A modifier held for this long is down on the remote machine even with no other key.
    public static let holdTime: TimeInterval = 0.35

    public let router = HardwareKeyRouter()
    public var onModifierTap: ((KeyPaletteModifier) -> Void)?

    private struct HeldModifier {
        var modifier: KeyPaletteModifier
        /// Down on the remote machine: the usage it was sent as. The left and the right key of a pair held together are one key
        /// there, which goes up with the last of them.
        var sentUsage: Int?
        /// Applied to something (a click), so letting it go is not a tap.
        var isUsed = false
    }
    /// The modifiers under a finger, by usage.
    private var held: [Int: HeldModifier] = [:]
    /// Caps Lock as this keyboard left it; it stays on in the remote machine whichever window has the keys.
    public private(set) var isCapsLockOn = false

    public init() {
        // There is no system on this keyboard that could want ⌘Tab for itself; only DeskMelt's own ⌃⌥⌘ stays here.
        router.forwardingPolicy = KeyForwardingPolicy(sentShortcuts: Set(SystemShortcut.allCases))
    }

    /// A key went down.
    public func down(_ key: OnScreenKeyboardLayout.Key, usage: Int) -> HardwareKeyRouter.Outcome {
        if case .modifier(let modifier) = key.role {
            held[usage] = HeldModifier(modifier: modifier)
            return HardwareKeyRouter.Outcome(handled: true)
        }
        let engaged = engageHeldModifiers()
        if key.role == .capsLock { isCapsLockOn.toggle() }
        defer {
            // Down at once, since a tap means something too, and then held as a modifier.
            if key.role == .windowsKey { held[usage] = HeldModifier(modifier: .command, sentUsage: usage) }
        }
        var outcome = router.handle(HardwareKeyInput(phase: .began, usage: usage, modifierFlags: engagedFlags))
        outcome.events = engaged + outcome.events
        return outcome
    }

    /// A key went up; `isCancelled` when the system took the touch, which is not a tap.
    public func up(usage: Int, isCancelled: Bool = false) -> HardwareKeyRouter.Outcome {
        guard let modifier = held.removeValue(forKey: usage) else {
            // Let go of before the finger was lifted (`releaseAll`): a release would be sent as a press of its own.
            if Self.isModifier(usage) { return HardwareKeyRouter.Outcome(handled: true) }
            return router.handle(HardwareKeyInput(phase: .ended, usage: usage, modifierFlags: engagedFlags))
        }
        if let sentUsage = modifier.sentUsage {
            if held.values.contains(where: { $0.sentUsage == sentUsage }) { return HardwareKeyRouter.Outcome(handled: true) }
            return router.handle(HardwareKeyInput(phase: .ended, usage: sentUsage, modifierFlags: engagedFlags))
        }
        if !modifier.isUsed, !isCancelled { onModifierTap?(modifier.modifier) }
        return HardwareKeyRouter.Outcome(handled: true)
    }

    private static func isModifier(_ usage: Int) -> Bool { (0xE0...0xE7).contains(usage) }

    /// The modifiers under a finger go down on the remote machine: another key was pressed, or they were held for `holdTime`.
    public func engageHeldModifiers() -> [InputEvent] {
        var events: [InputEvent] = []
        for usage in held.keys.sorted() {
            guard let modifier = held[usage], modifier.sentUsage == nil else { continue }
            if let other = held.values.first(where: { $0.modifier == modifier.modifier && $0.sentUsage != nil }) {
                held[usage]?.sentUsage = other.sentUsage
                continue
            }
            events += router.handle(HardwareKeyInput(phase: .began, usage: usage, modifierFlags: engagedFlags)).events
            held[usage]?.sentUsage = usage
        }
        return events
    }

    /// Whether a finger is on a modifier.
    public var isHoldingModifier: Bool { !held.isEmpty }

    /// The modifiers under a finger, for a click or a scroll of the trackpad.
    public func modifiersForPointer() -> UInt64 {
        for usage in held.keys { held[usage]?.isUsed = true }
        return held.values.reduce(0) { $0 | $1.modifier.mask }
    }

    /// Everything held is let go (the window that has the keys changes, the keyboard goes).
    public func releaseAll() -> [InputEvent] {
        var events = router.handle(HardwareKeyInput(phase: .releaseAll)).events
        for usage in held.keys.sorted() {
            guard held[usage]?.sentUsage != nil else {
                held[usage] = nil
                continue
            }
            events += up(usage: usage).events
        }
        return events
    }

    /// What is down on the remote machine, in the bits of `UIKeyModifierFlags` (the same as the wire's).
    private var engagedFlags: Int {
        Int(held.values.filter { $0.sentUsage != nil }.reduce(isCapsLockOn ? ModifierKey.capsLockMask : 0) { $0 | $1.modifier.mask })
    }
}

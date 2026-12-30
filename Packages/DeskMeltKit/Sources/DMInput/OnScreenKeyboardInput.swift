import Foundation

/// What the keys drawn on the screen send. They go through a `HardwareKeyRouter` of their own, so that the key mapping,
/// the JIS keys and the repeats are those of a hardware keyboard, and what they are says nothing about a keyboard that is attached.
///
/// A modifier works in both ways a finger may use it: held while another key is pressed (or for `holdTime`) it is down on the
/// remote machine as on a real keyboard; tapped by itself it applies to the next key and, tapped twice, stays down, like the key
/// palette's (`onModifierTap`). A tap by itself sends nothing: a lone ⌘ would open the Start menu of a Windows machine.
@MainActor
public final class OnScreenKeyboardInput {
    /// A modifier held for this long is down on the remote machine even with no other key.
    public static let holdTime: TimeInterval = 0.35

    public let router = HardwareKeyRouter()
    public var onModifierTap: ((KeyPaletteModifier) -> Void)?

    private struct HeldModifier {
        var modifier: KeyPaletteModifier
        /// Down on the remote machine.
        var isEngaged = false
        /// Applied to something (a click), so letting it go is not a tap.
        var isUsed = false
    }
    /// The modifiers under a finger, by usage.
    private var held: [Int: HeldModifier] = [:]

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
        var outcome = router.handle(HardwareKeyInput(phase: .began, usage: usage, modifierFlags: engagedFlags))
        outcome.events = engaged + outcome.events
        return outcome
    }

    /// A key went up; `isCancelled` when the system took the touch, which is not a tap.
    public func up(usage: Int, isCancelled: Bool = false) -> HardwareKeyRouter.Outcome {
        guard let modifier = held.removeValue(forKey: usage) else {
            return router.handle(HardwareKeyInput(phase: .ended, usage: usage, modifierFlags: engagedFlags))
        }
        if modifier.isEngaged {
            return router.handle(HardwareKeyInput(phase: .ended, usage: usage, modifierFlags: engagedFlags))
        }
        if !modifier.isUsed, !isCancelled { onModifierTap?(modifier.modifier) }
        return HardwareKeyRouter.Outcome(handled: true)
    }

    /// The modifiers under a finger go down on the remote machine: another key was pressed, or they were held for `holdTime`.
    public func engageHeldModifiers() -> [InputEvent] {
        var events: [InputEvent] = []
        for usage in held.keys.sorted() where held[usage]?.isEngaged == false {
            events += router.handle(HardwareKeyInput(phase: .began, usage: usage, modifierFlags: engagedFlags)).events
            held[usage]?.isEngaged = true
        }
        return events
    }

    /// The modifiers under a finger, for a click or a scroll of the trackpad.
    public func modifiersForPointer() -> UInt64 {
        for usage in held.keys { held[usage]?.isUsed = true }
        return held.values.reduce(0) { $0 | $1.modifier.mask }
    }

    /// Everything held is let go (the window that has the keys changes, the keyboard goes).
    public func releaseAll() -> [InputEvent] {
        var events = router.handle(HardwareKeyInput(phase: .releaseAll)).events
        for usage in held.keys.sorted() {
            guard let modifier = held.removeValue(forKey: usage), modifier.isEngaged else { continue }
            events += router.handle(HardwareKeyInput(phase: .ended, usage: usage, modifierFlags: engagedFlags)).events
        }
        return events
    }

    /// What is down on the remote machine, in the bits of `UIKeyModifierFlags` (the same as the wire's).
    private var engagedFlags: Int {
        Int(held.values.filter(\.isEngaged).reduce(UInt64(0)) { $0 | $1.modifier.mask })
    }
}

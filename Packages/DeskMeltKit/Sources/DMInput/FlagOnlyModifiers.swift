/// Modifiers that reached the Mac server only as an event's flags: no `flagsChanged` pressed them (the iPad's text mode
/// sends ⌘, that way, the key palette its chords, its modifiers applied once and its mouse keys). The server posts its
/// events through a HID-system-state source, so the system's modifier state becomes the flags of the last event it
/// posted: such a ⌘ stayed held on the server, also after the client went away (G-112). The Windows server presses such
/// a modifier for that key only (`dm_core::keymap::Translator::key`); the Mac server lets go of it with a modifier
/// change after the release or the scroll that carried it.
public enum FlagOnlyModifiers {
    /// One modifier key change to post: `keyCode` is the left key of the modifier, `modifiers` the flags left after it.
    public struct Release: Equatable, Sendable {
        public var keyCode: UInt16
        public var modifiers: UInt64

        public init(keyCode: UInt16, modifiers: UInt64) {
            self.keyCode = keyCode
            self.modifiers = modifiers
        }
    }

    /// The modifiers let go of this way, with their left key, in the order they are let go of.
    private static let modifiers: [(mask: UInt64, keyCode: UInt16)] = [
        (ModifierKey.commandMask, 0x37),
        (ModifierKey.optionMask, 0x3A),
        (ModifierKey.controlMask, 0x3B),
        (ModifierKey.shiftMask, 0x38),
        (ModifierKey.functionMask, 0x3F),
    ]

    /// The modifier changes that bring the state back from the flags last posted (`posted`) to the modifiers held
    /// (`held`, from `PressedInputTracker.heldModifierFlags`): one per modifier in `posted` that `held` lacks, each
    /// with the flags left after it, ending at `held` with Caps Lock as it was posted (a toggle, not a key held).
    /// Empty when nothing is to be let go of.
    public static func releases(posted: UInt64, held: UInt64) -> [Release] {
        let flagOnly = modifiers.filter { posted & $0.mask != 0 && held & $0.mask == 0 }
        var remaining = flagOnly.reduce(held | (posted & ModifierKey.capsLockMask)) { $0 | $1.mask }
        return flagOnly.map { modifier in
            remaining &= ~modifier.mask
            return Release(keyCode: modifier.keyCode, modifiers: remaining)
        }
    }
}

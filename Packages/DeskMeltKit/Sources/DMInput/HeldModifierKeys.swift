import Foundation

/// The modifier keys that went down through `flagsChanged` and have not come up, as key codes, so that each one is released
/// by its own code when forwarding stops (the key window changed, a window closed). Releasing "⌘" as the left ⌘ (0x37) left a
/// right ⌘ (0x36), ⌃ (0x3E), ⇧ (0x3C) or ⌥ (0x3D) down on the server: on a Windows server the right ⌘ is the Windows key,
/// and a release for the left key does not reach it.
///
/// A Mac keyboard's flags tell the left and right key of a pair apart by device-dependent bits; flags without them (some
/// other sources) only say whether the pair has a key down, and then the key of the event follows the flag.
public struct HeldModifierKeys: Equatable, Sendable {
    public private(set) var keyCodes: Set<UInt16> = []

    public init() {}

    /// A `flagsChanged` event for `keyCode` with these flags. Only the left and right modifier keys are tracked (caps
    /// lock, fn and other keys are not); whether the key went down is `ModifierKey.isDown`, the rule the servers share.
    public mutating func flagsChanged(keyCode: UInt16, modifiers: UInt64) {
        guard ModifierKey.deviceBits(forKeyCode: keyCode) != nil else { return }
        if ModifierKey.isDown(keyCode: keyCode, modifiers: modifiers) {
            keyCodes.insert(keyCode)
        } else {
            keyCodes.remove(keyCode)
        }
        // A modifier whose flag is gone has no key down any more, whatever events were missed.
        keyCodes = keyCodes.filter { held in ModifierKey.mask(forKeyCode: held).map { modifiers & $0 != 0 } ?? false }
    }

    /// The codes to release, in a fixed order.
    public var releaseKeyCodes: [UInt16] {
        keyCodes.sorted()
    }

    public mutating func removeAll() {
        keyCodes.removeAll()
    }
}

// parity: P-modifier-down
/// Modifier keys and the `CGEventFlags` bit each one toggles. `isDown(keyCode:modifiers:)` is the rule the Windows
/// server shares (`dm_core::modifier_flags::is_down`); both pass `Tests/Fixtures/input/modifier-down.json`.
public enum ModifierKey {
    public static let shiftMask: UInt64 = 0x0002_0000
    public static let controlMask: UInt64 = 0x0004_0000
    public static let optionMask: UInt64 = 0x0008_0000
    public static let commandMask: UInt64 = 0x0010_0000
    public static let capsLockMask: UInt64 = 0x0001_0000
    public static let functionMask: UInt64 = 0x0080_0000

    /// Device-dependent bits (`NX_DEVICE*KEYMASK`) that a Mac keyboard adds to the flags, telling the left and right
    /// key of a pair apart. The iPad's flags do not have them.
    public static let deviceLeftControl: UInt64 = 0x0000_0001
    public static let deviceLeftShift: UInt64 = 0x0000_0002
    public static let deviceRightShift: UInt64 = 0x0000_0004
    public static let deviceLeftCommand: UInt64 = 0x0000_0008
    public static let deviceRightCommand: UInt64 = 0x0000_0010
    public static let deviceLeftOption: UInt64 = 0x0000_0020
    public static let deviceRightOption: UInt64 = 0x0000_0040
    public static let deviceRightControl: UInt64 = 0x0000_2000

    /// The flag a modifier key code controls, or nil for other keys.
    public static func mask(forKeyCode keyCode: UInt16) -> UInt64? {
        switch keyCode {
        case 0x38, 0x3C: shiftMask
        case 0x3B, 0x3E: controlMask
        case 0x3A, 0x3D: optionMask
        case 0x37, 0x36: commandMask
        case 0x39: capsLockMask
        case 0x3F: functionMask
        default: nil
        }
    }

    /// The device bit of a left or right modifier key and the bits of its pair, or nil for keys without a pair.
    public static func deviceBits(forKeyCode keyCode: UInt16) -> (key: UInt64, pair: UInt64)? {
        let shift = deviceLeftShift | deviceRightShift, control = deviceLeftControl | deviceRightControl
        let option = deviceLeftOption | deviceRightOption, command = deviceLeftCommand | deviceRightCommand
        switch keyCode {
        case 0x38: return (deviceLeftShift, shift)
        case 0x3C: return (deviceRightShift, shift)
        case 0x3B: return (deviceLeftControl, control)
        case 0x3E: return (deviceRightControl, control)
        case 0x3A: return (deviceLeftOption, option)
        case 0x3D: return (deviceRightOption, option)
        case 0x37: return (deviceLeftCommand, command)
        case 0x36: return (deviceRightCommand, command)
        default: return nil
        }
    }

    /// Whether a `flagsChanged` event for `keyCode` means the key went down. Without the modifier's flag it is up; with
    /// it, the device bits of a Mac keyboard tell which key of a left and right pair is down (releasing the right Shift
    /// while the left one is held is a release); flags without them for that pair (the iPad, a remapped key) only say
    /// that the pair has a key down. False for other keys.
    public static func isDown(keyCode: UInt16, modifiers: UInt64) -> Bool {
        guard let mask = mask(forKeyCode: keyCode), modifiers & mask != 0 else { return false }
        guard let bits = deviceBits(forKeyCode: keyCode), modifiers & bits.pair != 0 else { return true }
        return modifiers & bits.key != 0
    }
}

/// Virtual key codes specific to the Japanese (JIS) keyboard.
/// Mirrors `kVK_JIS_*` from Carbon so that the module stays usable on iOS.
public enum JISKeyCode {
    public static let yen: UInt16 = 0x5D
    public static let underscore: UInt16 = 0x5E
    public static let keypadComma: UInt16 = 0x5F
    public static let eisu: UInt16 = 0x66
    public static let kana: UInt16 = 0x68

    /// DeskMelt's own codes for the JIS keys a Mac keyboard has no `kVK` code for (protocol 25). They are above the
    /// `kVK` range, so they never collide with a key that is on a Mac, and each server turns them into what it takes.
    /// 変換.
    public static let henkan: UInt16 = 0x100
    /// 無変換.
    public static let muhenkan: UInt16 = 0x101
    /// 半角/全角: one toggle of the input method per press; a repeat and a release do nothing.
    public static let inputMethodToggle: UInt16 = 0x102
    /// カタカナひらがな (the ひらがな key).
    public static let katakanaHiragana: UInt16 = 0x103
}

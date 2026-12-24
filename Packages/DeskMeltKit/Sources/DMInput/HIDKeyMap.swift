/// Hardware keyboard keys on iPad and iPhone: UIKit reports HID usages (`UIKeyboardHIDUsage`, keyboard page 0x07),
/// the server types Mac virtual key codes (`kVK_…`). Both name physical positions, so the remote Mac's input source
/// decides the characters, as it does for keys from the Mac client.
public enum HIDKeyMap {
    /// The code to send for a HID usage, or nil for keys without one. The JIS keys a Mac keyboard has no `kVK` code for
    /// are DeskMelt's own codes (`JISKeyCode`, protocol 25). `isJIS` says whether the keyboard is a Japanese one: only
    /// then is the grave accent position 半角/全角, which sends no character (usage 0x35).
    public static func macKeyCode(forHIDUsage usage: Int, isJIS: Bool = false) -> UInt16? {
        if isJIS, usage == 0x35 { return JISKeyCode.inputMethodToggle }
        return table[usage]
    }

    /// Whether only a Japanese keyboard has this key (ろ, カタカナひらがな, ¥, 変換, 無変換, LANG3–5). LANG1 and LANG2 are on
    /// Korean keyboards too (Hangul, Hanja), so they say nothing.
    public static func isJapaneseKeyboardUsage(_ usage: Int) -> Bool {
        japaneseOnlyUsages.contains(usage)
    }

    private static let japaneseOnlyUsages: Set<Int> = [0x87, 0x88, 0x89, 0x8A, 0x8B, 0x92, 0x93, 0x94]

    /// The keyboard type (40 ANSI, 42 JIS) that the character of a symbol key points to, or nil for a key and a character that
    /// say nothing. The same positions type other characters on the two layouts (`^` or `=` at 0x2E, `@` or `[` at 0x2F, `[`
    /// or `]` at 0x30, `]` or `\` at 0x31, `:` or `'` at 0x34); ISO is not told from ANSI this way.
    public static func keyboardType(forHIDUsage usage: Int, character: String?) -> UInt32? {
        guard let character, let pair = symbolKeyCharacters[usage] else { return nil }
        if character == pair.jis { return 42 }
        if character == pair.ansi { return 40 }
        return nil
    }

    private static let symbolKeyCharacters: [Int: (jis: String, ansi: String)] = [
        0x2E: ("^", "="), 0x2F: ("@", "["), 0x30: ("[", "]"), 0x31: ("]", "\\"), 0x34: (":", "'"),
    ]

    /// Modifier flags from `UIKeyModifierFlags`. Its device-independent bits (caps lock, shift, control, option,
    /// command, numeric pad) are the same as `CGEventFlags`'; anything else is dropped.
    public static func modifierFlags(fromUIKit rawValue: Int) -> UInt64 {
        UInt64(rawValue) & deviceIndependentMask
    }

    /// Caps lock 1<<16, shift 1<<17, control 1<<18, option 1<<19, command 1<<20, numeric pad 1<<21.
    static let deviceIndependentMask: UInt64 = 0x003F_0000

    private static let table: [Int: UInt16] = {
        var table: [Int: UInt16] = [:]
        // a … z
        let letters: [UInt16] = [0x00, 0x0B, 0x08, 0x02, 0x0E, 0x03, 0x05, 0x04, 0x22, 0x26, 0x28, 0x25, 0x2E,
                                 0x2D, 0x1F, 0x23, 0x0C, 0x0F, 0x01, 0x11, 0x20, 0x09, 0x0D, 0x07, 0x10, 0x06]
        for (offset, code) in letters.enumerated() { table[0x04 + offset] = code }
        // 1 … 9, 0
        let digits: [UInt16] = [0x12, 0x13, 0x14, 0x15, 0x17, 0x16, 0x1A, 0x1C, 0x19, 0x1D]
        for (offset, code) in digits.enumerated() { table[0x1E + offset] = code }
        // Return, Escape, Delete, Tab, Space, - = [ ] \ (non-US # shares the \ position) ; ' ` , . /
        let punctuation: [(Int, UInt16)] = [
            (0x28, 0x24), (0x29, 0x35), (0x2A, 0x33), (0x2B, 0x30), (0x2C, 0x31), (0x2D, 0x1B), (0x2E, 0x18),
            (0x2F, 0x21), (0x30, 0x1E), (0x31, 0x2A), (0x32, 0x2A), (0x33, 0x29), (0x34, 0x27), (0x35, 0x32),
            (0x36, 0x2B), (0x37, 0x2F), (0x38, 0x2C), (0x39, 0x39),
        ]
        // F1 … F12, F13 … F20
        let functionKeys: [UInt16] = [0x7A, 0x78, 0x63, 0x76, 0x60, 0x61, 0x62, 0x64, 0x65, 0x6D, 0x67, 0x6F]
        for (offset, code) in functionKeys.enumerated() { table[0x3A + offset] = code }
        let moreFunctionKeys: [UInt16] = [0x69, 0x6B, 0x71, 0x6A, 0x40, 0x4F, 0x50, 0x5A]
        for (offset, code) in moreFunctionKeys.enumerated() { table[0x68 + offset] = code }
        // Insert (Help), Home, Page Up, Forward Delete, End, Page Down, arrows
        let navigation: [(Int, UInt16)] = [
            (0x49, 0x72), (0x4A, 0x73), (0x4B, 0x74), (0x4C, 0x75), (0x4D, 0x77), (0x4E, 0x79),
            (0x4F, 0x7C), (0x50, 0x7B), (0x51, 0x7D), (0x52, 0x7E), (0x75, 0x72),
        ]
        // Keypad: Clear / * - + Enter 1 … 9 0 . =
        let keypad: [(Int, UInt16)] = [
            (0x53, 0x47), (0x54, 0x4B), (0x55, 0x43), (0x56, 0x4E), (0x57, 0x45), (0x58, 0x4C),
            (0x59, 0x53), (0x5A, 0x54), (0x5B, 0x55), (0x5C, 0x56), (0x5D, 0x57), (0x5E, 0x58), (0x5F, 0x59),
            (0x60, 0x5B), (0x61, 0x5C), (0x62, 0x52), (0x63, 0x41), (0x67, 0x51),
        ]
        // ISO § key, JIS keys (ろ/_, カタカナひらがな, ¥, 変換, 無変換, keypad comma), かな (LANG1), 英数 (LANG2), カタカナ and
        // ひらがな (LANG3, LANG4), 半角/全角 (LANG5), volume. 変換 to カタカナひらがな and 半角/全角 are DeskMelt's own codes.
        let international: [(Int, UInt16)] = [
            (0x64, 0x0A), (0x87, 0x5E), (0x88, JISKeyCode.katakanaHiragana), (0x89, 0x5D), (0x8A, JISKeyCode.henkan),
            (0x8B, JISKeyCode.muhenkan), (0x85, 0x5F), (0x90, 0x68), (0x91, 0x66), (0x92, JISKeyCode.katakanaHiragana),
            (0x93, JISKeyCode.katakanaHiragana), (0x94, JISKeyCode.inputMethodToggle),
            (0x7F, 0x4A), (0x80, 0x48), (0x81, 0x49),
        ]
        // Left and right control, shift, option, command
        let modifiers: [(Int, UInt16)] = [
            (0xE0, 0x3B), (0xE1, 0x38), (0xE2, 0x3A), (0xE3, 0x37), (0xE4, 0x3E), (0xE5, 0x3C), (0xE6, 0x3D), (0xE7, 0x36),
        ]
        for (usage, code) in punctuation + navigation + keypad + international + modifiers { table[usage] = code }
        return table
    }()
}

/// What the hardware keyboard has shown (`KeyboardEvidence`), and the layout that follows (`resolve`). The layout decides the
/// keyboard type sent to a Mac server, what the grave accent position is (半角/全角, usage 0x35) and which keys the local input
/// method owns: all ask `resolve`. iPadOS does not say what keyboard is attached, so one detector is shared by all the windows
/// and the finding is not lost when another window takes the keys. The evidence is not stored: it is dropped when the user
/// identifies the keyboard again and when the keyboards are unplugged (`resetEvidence`).
@MainActor
public final class KeyboardLayoutDetector {
    public private(set) var evidence = KeyboardEvidence()
    /// Called each time a key only a Japanese keyboard has shows up after nothing of the kind was seen (again after
    /// `resetEvidence`): what a result of "Identify Keyboard" says about another layout is then out of date.
    public var onJapaneseKeySeen: (() -> Void)?

    public init() {}

    /// A detector that has seen this already (a recorded session replayed from its context, G-89).
    public init(evidence: KeyboardEvidence) {
        self.evidence = evidence
    }

    /// Notes a key press by its HID usage and, if the OS tells, the character it types without modifiers
    /// (`UIKey.charactersIgnoringModifiers`, which follows the keyboard type iPadOS believes in).
    public func note(hidUsage usage: Int, characters: String? = nil) {
        if HIDKeyMap.isJapaneseKeyboardUsage(usage) {
            let isNew = !evidence.japaneseKeySeen
            evidence.japaneseKeySeen = true
            if isNew { onJapaneseKeySeen?() }
        } else if let type = HIDKeyMap.keyboardType(forHIDUsage: usage, character: characters) {
            evidence.inferredType = type
        }
    }

    /// The layout that applies for the setting and the result of "Identify Keyboard" (`identified`).
    public func resolve(layout: KeyboardLayout, identified: UInt32?) -> ResolvedLayout {
        layout.resolved(identified: identified, evidence: evidence)
    }

    /// Forgets what the keys showed: the keyboard was identified again or is gone.
    public func resetEvidence() {
        evidence = KeyboardEvidence()
    }
}

/// The physical layout the server types with when the client cannot report one (`Hello.keyboardType`).
public enum KeyboardLayout: String, Sendable, CaseIterable {
    /// The server's own keyboard.
    case automatic
    case jis
    case ansi
    case iso

    /// An `LMGetKbdType()` value of that layout (`KBGetLayoutType` on macOS 27: 40 ANSI, 41 ISO, 42 JIS).
    public var keyboardType: UInt32? {
        switch self {
        case .automatic: nil
        case .ansi: 40
        case .iso: 41
        case .jis: 42
        }
    }
}

/// What a Mac server does with the JIS input keys a client sends (protocol 25, G-62).
///
/// 変換, 無変換 and カタカナひらがな (`JISKeyCode.henkan`, `.muhenkan`, `.katakanaHiragana`) have no `kVK` code, so a Mac
/// server takes them as かな / 英数. 半角/全角 (`.inputMethodToggle`) switches the input method by its real state: the
/// server reads whether Japanese input is on at the moment of the press (`isInputMethodOn`) and sends 英数 if it is,
/// かな otherwise. When that cannot be read (`nil`), it alternates by what it remembers having sent.
///
/// The two kinds differ in how they live. The first three are a plain mapping, the same for the press, the release and the
/// release of a key whose stream is gone, so the key that was pressed is the key that is released (`mappedKeyCode`).
/// 半角/全角 is a tap: only the press that is not a repeat acts, and the key it sends is pressed and released at once,
/// so nothing is held and nothing has to be released when a window closes or the client goes away.
public struct InputMethodKeyResolver {
    public enum Resolution: Equatable, Sendable {
        /// Handle this key code instead of the one that came; a release of it comes the same way.
        case key(UInt16)
        /// Press and release this key at once; the key that came is not tracked.
        case tap(UInt16)
        /// Do nothing (a repeat or a release of 半角/全角).
        case drop
        /// Not a key of this kind: handle the key that came.
        case passthrough
    }

    /// The key a code that has no `kVK` code stands for on a Mac (変換, 無変換, カタカナひらがな); nil for any other code.
    public static func mappedKeyCode(_ keyCode: UInt16) -> UInt16? {
        switch keyCode {
        case JISKeyCode.henkan, JISKeyCode.katakanaHiragana: JISKeyCode.kana
        case JISKeyCode.muhenkan: JISKeyCode.eisu
        default: nil
        }
    }

    /// Whether Japanese input is on now: nil when it cannot be read.
    private let isInputMethodOn: () -> Bool?
    /// What the last かな / 英数 that went out set (true after かな): used only when the real state cannot be read.
    private var remembersOn = false

    public init(isInputMethodOn: @escaping () -> Bool?) {
        self.isInputMethodOn = isInputMethodOn
    }

    /// Decides what to do with a key event. `isRepeat` is what the client reported.
    public mutating func resolve(_ keyCode: UInt16, isDown: Bool, isRepeat: Bool) -> Resolution {
        if let mapped = Self.mappedKeyCode(keyCode) {
            if isDown, !isRepeat { remember(mapped) }
            return .key(mapped)
        }
        if keyCode == JISKeyCode.inputMethodToggle {
            guard isDown, !isRepeat else { return .drop }
            let isOn = isInputMethodOn() ?? remembersOn
            let key = isOn ? JISKeyCode.eisu : JISKeyCode.kana
            remember(key)
            return .tap(key)
        }
        // A かな / 英数 that came as itself also says what the input method will be.
        if isDown, !isRepeat { remember(keyCode) }
        return .passthrough
    }

    private mutating func remember(_ keyCode: UInt16) {
        if keyCode == JISKeyCode.kana {
            remembersOn = true
        } else if keyCode == JISKeyCode.eisu {
            remembersOn = false
        }
    }
}

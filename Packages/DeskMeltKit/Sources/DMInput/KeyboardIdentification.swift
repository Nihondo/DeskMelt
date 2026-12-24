// parity: P-keyboard-identification
/// "Identify Keyboard" (G-69): like the Keyboard Setup Assistant of macOS, the user presses the key next to a Shift key, and the
/// keys tell what layout the hardware keyboard has. Key codes name physical positions (the wire codes, `kVK_…`), so the OS's own
/// layout setting does not matter. The Rust side (`dm-client-core/src/keyboard_identification.rs`) does the same and both pass
/// `Tests/Fixtures/keyboard-identification/scenarios.json`.
///
/// 1. The key immediately to the right of the left Shift key: only an ISO keyboard has one there (`0x0A`) → ISO. Z → go on.
/// 2. The key immediately to the left of the right Shift key: `ろ` (`0x5E`) on a JIS keyboard, `/` (`0x2C`) on an ANSI one.
public struct KeyboardIdentification: Equatable, Sendable {
    public enum Step: Equatable, Sendable {
        /// Waiting for the key to the right of the left Shift key.
        case rightOfLeftShift
        /// Waiting for the key to the left of the right Shift key.
        case leftOfRightShift
        /// Done: the keyboard type (40 ANSI, 41 ISO, 42 JIS).
        case finished(UInt32)
    }

    public enum Outcome: Equatable, Sendable {
        /// Right so far: the next key is asked for.
        case next
        /// The keyboard type is known (40 ANSI, 41 ISO, 42 JIS).
        case identified(UInt32)
        /// Not the key that was asked for.
        case wrongKey
        /// Nothing happens: a modifier key on its own (people look for the Shift key first), or a key after the result.
        case ignored
    }

    public private(set) var step: Step = .rightOfLeftShift

    public init() {}

    /// The press of a key, as its wire code.
    public mutating func press(wireKeyCode keyCode: UInt16) -> Outcome {
        if ModifierKey.mask(forKeyCode: keyCode) != nil { return .ignored }
        switch step {
        case .finished:
            return .ignored
        case .rightOfLeftShift:
            switch keyCode {
            case Self.isoKey: return finish(41)
            case Self.keyZ: step = .leftOfRightShift; return .next
            default: return .wrongKey
            }
        case .leftOfRightShift:
            switch keyCode {
            case Self.roKey: return finish(42)
            case Self.slashKey: return finish(40)
            default: return .wrongKey   // the ISO key too: the first step has passed it by
            }
        }
    }

    public mutating func reset() {
        step = .rightOfLeftShift
    }

    private mutating func finish(_ keyboardType: UInt32) -> Outcome {
        step = .finished(keyboardType)
        return .identified(keyboardType)
    }

    /// `kVK_ISO_Section`: the extra key of an ISO keyboard (HID 0x64).
    static let isoKey: UInt16 = 0x0A
    /// `kVK_ANSI_Z`.
    static let keyZ: UInt16 = 0x06
    /// `kVK_JIS_Underscore`: `ろ` (HID 0x87).
    static let roKey: UInt16 = 0x5E
    /// `kVK_ANSI_Slash`.
    static let slashKey: UInt16 = 0x2C
}

/// What "Identify Keyboard" found for the hardware keyboard, as saved (`ClientSettings.identifiedKeyboard`), or that the user
/// skipped it (then the first keys decide, as before the keyboard was asked about). Raw values are stored.
public enum KeyboardIdentificationRecord: String, Sendable, CaseIterable {
    case skipped, ansi, iso, jis

    /// The keyboard type (40 ANSI, 41 ISO, 42 JIS); nil for a keyboard that was skipped.
    public var keyboardType: UInt32? {
        switch self {
        case .skipped: nil
        case .ansi: 40
        case .iso: 41
        case .jis: 42
        }
    }

    /// The record of a keyboard type "Identify Keyboard" found.
    public init?(keyboardType: UInt32) {
        switch keyboardType {
        case 40: self = .ansi
        case 41: self = .iso
        case 42: self = .jis
        default: return nil
        }
    }
}

/// What a keyboard has shown while it was used: a runtime state, never stored. Kept per keyboard where the platform can tell
/// the keyboards apart (Android), once on iPad.
public struct KeyboardEvidence: Equatable, Sendable {
    /// A key only a Japanese keyboard has was pressed (never the keys of the identification screen).
    public var japaneseKeySeen = false
    /// The layout (40 ANSI, 42 JIS) the characters of the first symbol keys point to, from the OS's idea of the keyboard.
    public var inferredType: UInt32?

    public init(japaneseKeySeen: Bool = false, inferredType: UInt32? = nil) {
        self.japaneseKeySeen = japaneseKeySeen
        self.inferredType = inferredType
    }
}

/// The layout that applies now: the keyboard type for the server and whether the keyboard is a Japanese one (the position of the
/// grave accent is 半角/全角 then). The type sent, the key code translation and the local input method's ownership of keys all
/// ask this one decision.
public struct ResolvedLayout: Equatable, Sendable {
    /// 40 ANSI, 41 ISO, 42 JIS; nil to type with the server's own keyboard.
    public var keyboardType: UInt32?
    public var isJIS: Bool

    public init(keyboardType: UInt32?, isJIS: Bool) {
        self.keyboardType = keyboardType
        self.isJIS = isJIS
    }
}

extension KeyboardLayout {
    /// The layout that applies: the setting if the user chose one, else a key only a Japanese keyboard has, else the result of
    /// "Identify Keyboard" (`identified`: 40, 41 or 42), else what the first symbol keys pointed to. A guess alone says the
    /// type, not that the keyboard is a Japanese one (a Japanese input method with an ANSI keyboard would turn the grave accent
    /// into 半角/全角).
    public func resolved(identified: UInt32?, evidence: KeyboardEvidence) -> ResolvedLayout {
        if self != .automatic { return ResolvedLayout(keyboardType: keyboardType, isJIS: self == .jis) }
        if evidence.japaneseKeySeen { return ResolvedLayout(keyboardType: 42, isJIS: true) }
        if let identified, Self.knownTypes.contains(identified) {
            return ResolvedLayout(keyboardType: identified, isJIS: identified == 42)
        }
        if let inferred = evidence.inferredType, Self.knownTypes.contains(inferred) {
            return ResolvedLayout(keyboardType: inferred, isJIS: false)
        }
        return ResolvedLayout(keyboardType: nil, isJIS: false)
    }

    static let knownTypes: ClosedRange<UInt32> = 40...42
}

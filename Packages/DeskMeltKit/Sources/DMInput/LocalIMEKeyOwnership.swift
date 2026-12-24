// parity: P-local-ime
/// Who gets a hardware key while a window types with the device's own input method (G-65, `usesLocalInputMethod` brought to
/// the iPad and Android): the device's input method (`.ime`), which composes text that goes to the server as `InputEvent.text`,
/// or the remote window (`.remote`), which gets the key as a Mac key code.
///
/// The rules are those of the Mac client (`RemoteContentView.takesKeyForLocalInput`) and the Windows client
/// (`KeyRouter::local_input_takes`), and the same table is in Rust (`dm-client-core/src/local_ime_keys.rs`):
/// - ⌘ or ⌃ held: the remote window, as a shortcut (⌥ is not one: it types symbols and accents on the device). The
///   exception is Space: ⌃Space and ⌘Space switch the device's input source, so the device keeps them.
/// - The input method keys (かな, 英数, 変換, 無変換, 半角/全角, カタカナひらがな) and Caps Lock belong to the device's input
///   method.
/// - Return, Tab, Delete, Escape, the cursor and editing keys and F1…F20 are the remote window's, except while text is
///   being composed: then the input method needs them.
/// - Every other key types, so it is the input method's.
public enum LocalIMEKeyOwner: Equatable, Sendable {
    /// The device's input method (or the system).
    case ime
    /// The remote window, as a key event.
    case remote

    /// Keys that move or edit in the remote window when nothing is being composed: Return, Tab, Delete, Escape, the editing
    /// and cursor keys and F1…F20 (the Mac client's `remoteKeyCodes`).
    static let remoteKeyCodes: Set<UInt16> = [
        0x24, 0x4C, 0x30, 0x33, 0x35, 0x75, 0x72, 0x73, 0x77, 0x74, 0x79, 0x7B, 0x7C, 0x7D, 0x7E,
        0x7A, 0x78, 0x63, 0x76, 0x60, 0x61, 0x62, 0x64, 0x65, 0x6D, 0x67, 0x6F, 0x69, 0x6B, 0x71, 0x6A, 0x40, 0x4F, 0x50, 0x5A,
    ]

    /// Whether a key types something (a letter, a digit, punctuation, Space) rather than being an input method key, Caps Lock or
    /// one of the editing keys: the keys the device's input method must keep, whatever a key remapping rule says.
    public static func isTypingKey(_ keyCode: UInt16) -> Bool {
        !inputMethodKeyCodes.contains(keyCode) && !remoteKeyCodes.contains(keyCode)
    }

    private static let space: UInt16 = 0x31
    private static let capsLock: UInt16 = 0x39

    /// The kana and eisu keys of a Mac keyboard and the wire codes of a PC keyboard's 変換, 無変換, 半角/全角 and
    /// カタカナひらがな, which the device's input method uses itself.
    private static let inputMethodKeyCodes: Set<UInt16> = [
        JISKeyCode.eisu, JISKeyCode.kana, JISKeyCode.henkan, JISKeyCode.muhenkan,
        JISKeyCode.inputMethodToggle, JISKeyCode.katakanaHiragana, capsLock,
    ]

    /// Who gets the press of a key. `keyCode`: the key's wire code. `modifiers`: `CGEventFlags` held with it.
    /// `isComposing`: the input method is composing text. `rule`: the client's (`LocalIMEKeyRule`); the Rust clients use
    /// `dm_client_core::local_ime_keys::owner_of_press_with`, and both pass `Tests/Fixtures/input/local-ime-ownership.json`.
    public static func ownerOfPress(keyCode: UInt16, modifiers: UInt64, isComposing: Bool,
                                    rule: LocalIMEKeyRule = .mobile) -> LocalIMEKeyOwner {
        if modifiers & rule.shortcutModifiers != 0 {
            return rule.keepsSpaceChords && keyCode == space ? .ime : .remote
        }
        if inputMethodKeyCodes.contains(keyCode) { return .ime }
        if !isComposing && remoteKeyCodes.contains(keyCode) { return .remote }
        return .ime
    }
}

/// Where the rules of the clients differ, for reasons of their systems (G-75 2-4):
/// - `mobile` (iPad, iPhone, Android): ⌘ and ⌃ make a shortcut for the remote window, except ⌘Space and ⌃Space, which switch
///   the device's input source.
/// - `mac` (the Mac client): ⌘ and ⌃ make a shortcut, Space included (the Mac's own input source switch is left to the
///   system by the key policy before this is asked).
/// - `windows` (the Windows client): ⌘, ⌃ and ⌥ (Ctrl, Windows and Alt): Alt types nothing on Windows, it opens menus.
public enum LocalIMEKeyRule: Sendable {
    case mobile, mac, windows

    var shortcutModifiers: UInt64 {
        let chord = ModifierKey.commandMask | ModifierKey.controlMask
        return self == .windows ? chord | ModifierKey.optionMask : chord
    }

    var keepsSpaceChords: Bool { self == .mobile }
}

extension LocalIMEKeyOwner {
    /// F1…F20 (`kVK_F1`…`kVK_F20`).
    static let functionKeyCodes: Set<UInt16> = [
        0x7A, 0x78, 0x63, 0x76, 0x60, 0x61, 0x62, 0x64, 0x65, 0x6D, 0x67, 0x6F, 0x69, 0x6B, 0x71, 0x6A, 0x40, 0x4F, 0x50, 0x5A,
    ]

    /// Whether the iPad's text field (`RemoteTextField`, the key input mode "text") sends this press to the remote window
    /// itself: a ⌘ or ⌃ chord (a shortcut) or an F key, when the remote window is the owner. The cursor and editing keys,
    /// Return, Tab and the undo shortcuts are the field's own business (it already forwards them), a modifier key alone is
    /// no key to send, ⌃Space / ⌘Space stay with iPadOS (its input source switch), and ⌃⌥⌘ chords are DeskMelt's own.
    public static func isForwardedByTextField(keyCode: UInt16, modifiers: UInt64, isComposing: Bool) -> Bool {
        guard ModifierKey.mask(forKeyCode: keyCode) == nil else { return false }
        // ⌃⌥⌘: DeskMelt's own shortcuts (the stage's previous and next window), which stay on the device.
        let reserved = ModifierKey.controlMask | ModifierKey.optionMask | ModifierKey.commandMask
        guard modifiers & reserved != reserved else { return false }
        let isChord = modifiers & (ModifierKey.commandMask | ModifierKey.controlMask) != 0
        guard isChord || functionKeyCodes.contains(keyCode) else { return false }
        return ownerOfPress(keyCode: keyCode, modifiers: modifiers, isComposing: isComposing) == .remote
    }
}

/// The owners of the keys that are down, so that a release and a repeat go where the press went.
public struct LocalIMEKeyOwnership: Sendable {
    private var held: [UInt16: LocalIMEKeyOwner] = [:]

    public init() {}

    /// Who gets the event of a key: the press is decided by `LocalIMEKeyOwner.ownerOfPress`; its repeats and release go to the
    /// same owner, whatever has changed since.
    public mutating func owner(keyCode: UInt16, modifiers: UInt64, isDown: Bool, isRepeat: Bool, isComposing: Bool) -> LocalIMEKeyOwner {
        if !isDown {
            return held.removeValue(forKey: keyCode)
                ?? LocalIMEKeyOwner.ownerOfPress(keyCode: keyCode, modifiers: modifiers, isComposing: isComposing)
        }
        if isRepeat, let owner = held[keyCode] { return owner }
        let owner = LocalIMEKeyOwner.ownerOfPress(keyCode: keyCode, modifiers: modifiers, isComposing: isComposing)
        held[keyCode] = owner
        return owner
    }

    /// Forgets the keys held (the window stops getting keys).
    public mutating func releaseAll() {
        held.removeAll()
    }
}

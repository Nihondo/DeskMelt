// parity: P-key-palette-picker-selection
/// What the key picker of the key palette's editor shows when it opens: the kind of key, the modifiers and key of a
/// combination, the text and the label. Made from the key a game controller's control already has, so that the picker
/// opens on it; the same as `dm-client-core` `key_palette_picker_selection`, which the Windows client and Android's picker
/// (through `dm-android` `palette_edit`) use: the shared fixture `input/key-palette-picker-selection.json` tests both.
public struct KeyPalettePickerSelection: Hashable, Sendable {
    public enum Kind: Hashable, Sendable {
        case modifier, special, combination, mouse, text
    }

    /// The key of a combination: a character of `ANSIKeyCharacters.offeredCharacters` or a special key.
    public enum Target: Hashable, Sendable {
        case character(Character)
        case special(KeyPaletteSpecialKey)
    }

    public var kind: Kind
    public var modifiers: Set<KeyPaletteModifier>
    public var target: Target
    public var text: String
    public var title: String
    /// The key the picker opened on, which its lists mark; nil when it opened empty.
    public var current: KeyPaletteKey?

    /// The picker of a new key: ⌃C as a combination.
    public static let empty = KeyPalettePickerSelection(kind: .combination, modifiers: [.control], target: .character("c"),
                                                        text: "", title: "", current: nil)

    public init(kind: Kind, modifiers: Set<KeyPaletteModifier>, target: Target, text: String, title: String,
                current: KeyPaletteKey?) {
        self.kind = kind
        self.modifiers = modifiers
        self.target = target
        self.text = text
        self.title = title
        self.current = current
    }

    /// Opens on `key`: a special key without modifiers in the special keys' list, one with modifiers and a character's
    /// key as a combination (Shift stays a modifier), a modifier, a mouse action or text in their own kind. A key the
    /// picker does not offer, or none, opens as `empty`.
    public init(key: KeyPaletteKey?) {
        self = .empty
        guard let key else { return }
        switch key.kind {
        case .key(let keyCode, let flags):
            let modifiers = Set(KeyPaletteModifier.all(in: flags))
            if let special = KeyPaletteSpecialKey(keyCode: keyCode) {
                kind = modifiers.isEmpty ? .special : .combination
                target = .special(special)
            } else if let character = ANSIKeyCharacters.offeredCharacter(forKeyCode: keyCode) {
                kind = .combination
                target = .character(character)
            } else {
                return
            }
            self.modifiers = modifiers
        case .modifier:
            kind = .modifier
        case .mouse:
            kind = .mouse
        case .text(let text):
            kind = .text
            self.text = text
        }
        title = key.title ?? ""
        current = key
    }

    /// Whether `key` is the key the picker opened on (its kind, whatever its label).
    public func isCurrent(_ key: KeyPaletteKey) -> Bool {
        current?.kind == key.kind
    }
}

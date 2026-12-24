import DMInput
import Foundation
import Testing

/// `Tests/Fixtures/input/key-palette-picker-selection.json` (P-key-palette-picker-selection, A-62) is written here and read
/// by `dm-client-core` `key_palette_picker_selection` (the Windows client's picker, and Android's through `dm-android`
/// `palette_edit::spec_from_key` / `palette_picker_kind`): the picker opens on a control's key alike on every client.
@Suite struct KeyPalettePickerSelectionFixtureTests {
    /// The key as `dm-client-core` `key_palette_json` writes a kind (`type` and its fields), with its title.
    private static func json(_ key: KeyPaletteKey) -> [String: Any] {
        var kind: [String: Any]
        switch key.kind {
        case .key(let keyCode, let modifiers): kind = ["type": "key", "keyCode": Int(keyCode), "modifiers": Int(modifiers)]
        case .modifier(let modifier): kind = ["type": "modifier", "name": modifier.rawValue]
        case .text(let text): kind = ["type": "text", "text": text]
        case .mouse(let action): kind = ["type": "mouse", "action": action.rawValue]
        }
        var object: [String: Any] = ["kind": kind]
        if let title = key.title { object["title"] = title }
        return object
    }

    private static func name(_ kind: KeyPalettePickerSelection.Kind) -> String {
        switch kind {
        case .modifier: "modifier"
        case .special: "special"
        case .combination: "combination"
        case .mouse: "mouse"
        case .text: "text"
        }
    }

    private static func json(_ selection: KeyPalettePickerSelection) -> [String: Any] {
        let target: [String: Any] = switch selection.target {
        case .character(let character): ["character": String(character)]
        case .special(let special): ["special": Int(special.keyCode)]
        }
        return [
            "kind": name(selection.kind),
            // In the order of `KeyPaletteModifier.allCases` (⌃ ⌥ ⇧ ⌘), which Rust's `PadModifier::ALL` keeps too.
            "modifiers": KeyPaletteModifier.allCases.filter(selection.modifiers.contains).map(\.rawValue),
            "target": target,
            "text": selection.text,
            "title": selection.title,
            "opensOnKey": selection.current != nil,
        ]
    }

    /// Every key of the built-in profiles and presets, and the cases the unit tests name.
    private static func keys() -> [KeyPaletteKey] {
        var keys = GamepadProfile.builtIns.flatMap { $0.bindings.values } + KeyPalettePreset.builtIns.flatMap(\.keys)
        keys += [
            KeyPaletteKey.combination(ModifierKey.controlMask | ModifierKey.shiftMask, "z"),
            KeyPaletteKey.combination(0, "~"),
            KeyPaletteKey.combination(ModifierKey.commandMask | ModifierKey.optionMask, "5"),
        ].compactMap { $0 }
        keys += [
            .special(.returnKey), .special(.rightArrow, modifiers: ModifierKey.controlMask),
            .special(.f5, modifiers: ModifierKey.shiftMask | ModifierKey.commandMask),
            .modifier(.shift), .modifier(.command), .mouse(.rightClick), .mouse(.wheelLeft),
            KeyPaletteKey(kind: .text("|"), title: "Pipe"), KeyPaletteKey(kind: .text("~/")),
            KeyPaletteKey(kind: .key(keyCode: 0x24, modifiers: 0), title: "Go"),
            // A key the picker does not offer opens empty.
            KeyPaletteKey(kind: .key(keyCode: 0x0A, modifiers: 0)),
        ]
        return keys
    }

    private static func table() -> [String: Any] {
        // Each key once, in the order of its JSON text (the built-ins' bindings are a dictionary).
        var cases: [String: [String: Any]] = [:]
        for key in keys() {
            let input = json(key)
            let text = String(decoding: try! JSONSerialization.data(withJSONObject: input, options: .sortedKeys), as: UTF8.self)
            cases[text] = ["key": input, "selection": json(KeyPalettePickerSelection(key: key))]
        }
        return [
            "about": "P-key-palette-picker-selection, written by Swift KeyPalettePickerSelectionFixtureTests (DM_UPDATE_FIXTURES=1), read by Rust dm-client-core key_palette_picker_selection. A key is in dm-client-core key_palette_json's form; a missing key opens as \"empty\".",
            "empty": json(KeyPalettePickerSelection(key: nil)),
            "cases": cases.keys.sorted().map { cases[$0]! },
        ]
    }

    @Test func theTableSharedWithRustIsUnchanged() throws {
        try VirtualGamepadFixture.check(Self.table(), file: "key-palette-picker-selection.json")
    }
}

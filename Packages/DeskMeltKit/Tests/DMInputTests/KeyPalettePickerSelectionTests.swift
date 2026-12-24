import Testing
@testable import DMInput

/// The key picker opens on the key a game controller's control already has (`KeyPalettePickerSelection`).
struct KeyPalettePickerSelectionTests {
    @Test func noKeyOpensOnControlC() {
        #expect(KeyPalettePickerSelection(key: nil) == .empty)
        #expect(KeyPalettePickerSelection.empty.kind == .combination)
        #expect(KeyPalettePickerSelection.empty.modifiers == [.control])
        #expect(KeyPalettePickerSelection.empty.target == .character("c"))
    }

    @Test func aCharacterKeyOpensAsACombinationWithItsModifiers() throws {
        let key = try #require(KeyPaletteKey.combination(ModifierKey.controlMask | ModifierKey.shiftMask, "z"))
        let selection = KeyPalettePickerSelection(key: key)
        #expect(selection.kind == .combination)
        #expect(selection.modifiers == [.control, .shift])
        #expect(selection.target == .character("z"))
        #expect(selection.isCurrent(key))
        // A character that needs Shift comes back as its key with Shift.
        let tilde = try #require(KeyPaletteKey.combination(0, "~"))
        #expect(KeyPalettePickerSelection(key: tilde).target == .character("`"))
        #expect(KeyPalettePickerSelection(key: tilde).modifiers == [.shift])
    }

    @Test func aSpecialKeyOpensInItsListOrAsACombinationWithModifiers() {
        let plain = KeyPalettePickerSelection(key: .special(.returnKey))
        #expect(plain.kind == .special)
        #expect(plain.target == .special(.returnKey))
        #expect(plain.modifiers.isEmpty)
        let chord = KeyPalettePickerSelection(key: .special(.rightArrow, modifiers: ModifierKey.controlMask))
        #expect(chord.kind == .combination)
        #expect(chord.target == .special(.rightArrow))
        #expect(chord.modifiers == [.control])
    }

    @Test func modifierMouseAndTextOpenInTheirKindWithTheLabel() {
        #expect(KeyPalettePickerSelection(key: .modifier(.shift)).kind == .modifier)
        #expect(KeyPalettePickerSelection(key: .modifier(.shift)).isCurrent(.modifier(.shift)))
        #expect(!KeyPalettePickerSelection(key: .modifier(.shift)).isCurrent(.modifier(.option)))
        #expect(KeyPalettePickerSelection(key: .mouse(.rightClick)).kind == .mouse)
        let text = KeyPalettePickerSelection(key: KeyPaletteKey(kind: .text("|"), title: "Pipe"))
        #expect(text.kind == .text)
        #expect(text.text == "|")
        #expect(text.title == "Pipe")
    }

    @Test func aKeyThePickerDoesNotOfferOpensEmpty() {
        #expect(KeyPalettePickerSelection(key: KeyPaletteKey(kind: .key(keyCode: 0x0A, modifiers: 0))) == .empty)
    }

    @Test func everyBuiltInBindingOpensOnItself() {
        for profile in GamepadProfile.builtIns {
            for key in profile.bindings.values {
                let selection = KeyPalettePickerSelection(key: key)
                #expect(selection != .empty, "\(profile.name): \(key.capTitle)")
                #expect(selection.isCurrent(key))
            }
        }
    }
}

import Testing
@testable import DMInput

@Suite struct LocalIMEKeyOwnershipTests {
    private let letterA: UInt16 = 0x00
    private let returnKey: UInt16 = 0x24
    private let leftArrow: UInt16 = 0x7B
    private let f5: UInt16 = 0x60
    private let space: UInt16 = 0x31

    private func owner(_ keyCode: UInt16, _ modifiers: UInt64 = 0, composing: Bool = false) -> LocalIMEKeyOwner {
        LocalIMEKeyOwner.ownerOfPress(keyCode: keyCode, modifiers: modifiers, isComposing: composing)
    }

    @Test func lettersTypeThroughTheInputMethod() {
        #expect(owner(letterA) == .ime)
        #expect(owner(letterA, ModifierKey.shiftMask) == .ime)
        #expect(owner(space) == .ime)
    }

    @Test func commandOrControlChordsAreShortcutsForTheRemoteWindow() {
        #expect(owner(letterA, ModifierKey.commandMask) == .remote)
        #expect(owner(letterA, ModifierKey.controlMask) == .remote)
        #expect(owner(letterA, ModifierKey.commandMask | ModifierKey.shiftMask) == .remote)
        #expect(owner(letterA, ModifierKey.commandMask, composing: true) == .remote)
    }

    @Test func optionChordsTypeSymbolsOnTheDevice() {
        #expect(owner(letterA, ModifierKey.optionMask) == .ime)
        #expect(owner(letterA, ModifierKey.optionMask | ModifierKey.shiftMask) == .ime)
    }

    @Test func spaceWithCommandOrControlSwitchesTheDevicesInputSource() {
        #expect(owner(space, ModifierKey.controlMask) == .ime)
        #expect(owner(space, ModifierKey.commandMask) == .ime)
    }

    @Test func inputMethodKeysAndCapsLockStayWithTheDevice() {
        let keys = [JISKeyCode.eisu, JISKeyCode.kana, JISKeyCode.henkan, JISKeyCode.muhenkan,
                    JISKeyCode.inputMethodToggle, JISKeyCode.katakanaHiragana, 0x39]
        for key in keys {
            #expect(owner(key) == .ime)
            #expect(owner(key, composing: true) == .ime)
        }
    }

    @Test func editingAndFunctionKeysBelongToTheRemoteWindowUnlessComposing() {
        for key in [returnKey, leftArrow, f5, 0x30, 0x33, 0x35, 0x75, 0x73, 0x79] as [UInt16] {
            #expect(owner(key) == .remote)
            #expect(owner(key, composing: true) == .ime)
        }
        #expect(owner(leftArrow, ModifierKey.shiftMask) == .remote)
    }

    @Test func aReleaseAndTheRepeatsFollowThePress() {
        var keys = LocalIMEKeyOwnership()
        #expect(keys.owner(keyCode: returnKey, modifiers: 0, isDown: true, isRepeat: false, isComposing: false) == .remote)
        #expect(keys.owner(keyCode: returnKey, modifiers: 0, isDown: true, isRepeat: true, isComposing: true) == .remote)
        #expect(keys.owner(keyCode: returnKey, modifiers: 0, isDown: false, isRepeat: false, isComposing: true) == .remote)
        #expect(keys.owner(keyCode: returnKey, modifiers: 0, isDown: true, isRepeat: false, isComposing: true) == .ime)
        #expect(keys.owner(keyCode: returnKey, modifiers: 0, isDown: false, isRepeat: false, isComposing: false) == .ime)
    }

    @Test func theModifierLetGoFirstDoesNotChangeWhereTheKeyGoes() {
        var keys = LocalIMEKeyOwnership()
        #expect(keys.owner(keyCode: 0x09, modifiers: ModifierKey.commandMask, isDown: true, isRepeat: false, isComposing: false) == .remote)
        #expect(keys.owner(keyCode: 0x09, modifiers: 0, isDown: false, isRepeat: false, isComposing: false) == .remote)
    }

    @Test func aReleaseWithoutAPressIsDecidedAsAPressWould() {
        var keys = LocalIMEKeyOwnership()
        #expect(keys.owner(keyCode: letterA, modifiers: 0, isDown: false, isRepeat: false, isComposing: false) == .ime)
        #expect(keys.owner(keyCode: returnKey, modifiers: 0, isDown: false, isRepeat: false, isComposing: false) == .remote)
    }

    @Test func releaseAllForgetsTheKeysHeld() {
        var keys = LocalIMEKeyOwnership()
        _ = keys.owner(keyCode: returnKey, modifiers: 0, isDown: true, isRepeat: false, isComposing: false)
        keys.releaseAll()
        #expect(keys.owner(keyCode: returnKey, modifiers: 0, isDown: false, isRepeat: false, isComposing: true) == .ime)
    }

    private func forwarded(_ keyCode: UInt16, _ modifiers: UInt64 = 0, composing: Bool = false) -> Bool {
        LocalIMEKeyOwner.isForwardedByTextField(keyCode: keyCode, modifiers: modifiers, isComposing: composing)
    }

    @Test func theTextFieldForwardsShortcutsAndFunctionKeysItself() {
        #expect(forwarded(0x09, ModifierKey.commandMask))                                   // ⌘V
        #expect(forwarded(0x08, ModifierKey.controlMask))                                   // ⌃C
        #expect(forwarded(0x00, ModifierKey.commandMask | ModifierKey.shiftMask))           // ⇧⌘A
        #expect(forwarded(f5))
        #expect(forwarded(f5, composing: true) == false, "while composing the input method needs F keys")
        #expect(forwarded(0x00, ModifierKey.commandMask, composing: true), "a shortcut is not text")
    }

    @Test func theTextFieldLeavesItsOwnKeysTheModifiersAndTheInputSourceSwitchAlone() {
        #expect(forwarded(letterA) == false)
        #expect(forwarded(letterA, ModifierKey.optionMask) == false)
        #expect(forwarded(leftArrow) == false, "the field already forwards the arrows")
        #expect(forwarded(returnKey) == false)
        #expect(forwarded(space, ModifierKey.controlMask) == false, "⌃Space switches iPadOS's input source")
        #expect(forwarded(space, ModifierKey.commandMask) == false)
        #expect(forwarded(0x37, ModifierKey.commandMask) == false, "⌘ alone is a modifier key")
        #expect(forwarded(0x3B, ModifierKey.controlMask) == false, "⌃ alone is a modifier key")
        #expect(forwarded(0x39) == false, "Caps Lock stays with the device")
        #expect(forwarded(leftArrow, ModifierKey.controlMask | ModifierKey.optionMask | ModifierKey.commandMask) == false, "⌃⌥⌘ chords are DeskMelt's own")
    }

    @Test func typingKeysAreTheOnesTheInputMethodMustKeep() {
        for key in [letterA, 0x12, 0x2C, space] as [UInt16] { #expect(LocalIMEKeyOwner.isTypingKey(key)) }
        for key in [returnKey, leftArrow, f5, JISKeyCode.henkan, JISKeyCode.eisu, 0x39] as [UInt16] { #expect(!LocalIMEKeyOwner.isTypingKey(key)) }
    }

    @Test func theRemoteKeyTableHasTheSameThirtyFiveKeysAsTheMacClientsAndTheRustOne() {
        #expect(LocalIMEKeyOwner.remoteKeyCodes.count == 35)
    }
}

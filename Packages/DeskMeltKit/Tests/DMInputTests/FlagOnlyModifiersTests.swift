import Testing
@testable import DMInput

@Suite struct FlagOnlyModifiersTests {
    private let command = ModifierKey.commandMask
    private let shift = ModifierKey.shiftMask

    @Test func aCommandOnlyInTheFlagsIsLetGoOf() {
        // The iPad's text mode: ⌘, with no ⌘ pressed by flagsChanged (G-112).
        #expect(FlagOnlyModifiers.releases(posted: command, held: 0)
            == [FlagOnlyModifiers.Release(keyCode: 0x37, modifiers: 0)])
    }

    @Test func nothingWhenTheFlagsAreHeldOrEmpty() {
        // The Mac client: ⌘ went down by flagsChanged first.
        #expect(FlagOnlyModifiers.releases(posted: command, held: command | ModifierKey.deviceLeftCommand).isEmpty)
        #expect(FlagOnlyModifiers.releases(posted: command | ModifierKey.deviceRightCommand, held: command).isEmpty)
        #expect(FlagOnlyModifiers.releases(posted: 0, held: 0).isEmpty)
        #expect(FlagOnlyModifiers.releases(posted: 0, held: shift).isEmpty)
    }

    @Test func onlyTheModifiersNotHeldAreLetGoOfAndTheHeldOnesStay() {
        let held = shift | ModifierKey.deviceLeftShift
        let posted = shift | command | ModifierKey.optionMask | ModifierKey.deviceLeftShift
        #expect(FlagOnlyModifiers.releases(posted: posted, held: held) == [
            FlagOnlyModifiers.Release(keyCode: 0x37, modifiers: held | ModifierKey.optionMask),
            FlagOnlyModifiers.Release(keyCode: 0x3A, modifiers: held),
        ])
    }

    @Test func everyModifierInItsOrderEndingWithNone() {
        let posted = command | ModifierKey.optionMask | ModifierKey.controlMask | shift | ModifierKey.functionMask
        #expect(FlagOnlyModifiers.releases(posted: posted, held: 0).map(\.keyCode) == [0x37, 0x3A, 0x3B, 0x38, 0x3F])
        #expect(FlagOnlyModifiers.releases(posted: posted, held: 0).last?.modifiers == 0)
    }

    @Test func capsLockAndOtherBitsAreNotLetGoOf() {
        // Caps Lock is a toggle: it stays in the flags; the keypad and non-coalesced bits are no modifiers.
        let caps = ModifierKey.capsLockMask
        #expect(FlagOnlyModifiers.releases(posted: caps | 0x20_0000 | 0x2000_0000, held: 0).isEmpty)
        #expect(FlagOnlyModifiers.releases(posted: caps | command, held: 0)
            == [FlagOnlyModifiers.Release(keyCode: 0x37, modifiers: caps)])
    }

    @Test func theTrackerHoldsOnlyModifierKeysWithTheirDeviceBit() {
        var tracker = PressedInputTracker()
        tracker.keyDown(0)        // a
        tracker.keyDown(0x36)     // right ⌘
        tracker.keyDown(0x38)     // left ⇧
        tracker.keyDown(0x39)     // Caps Lock: a toggle
        #expect(tracker.heldModifierFlags
            == command | ModifierKey.deviceRightCommand | shift | ModifierKey.deviceLeftShift)
        tracker.keyUp(0x36)
        tracker.keyUp(0x38)
        #expect(tracker.heldModifierFlags == 0)
    }
}

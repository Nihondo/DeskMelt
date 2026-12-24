import DMInput
import Foundation
import Testing

private let command = ModifierKey.commandMask
private let shift = ModifierKey.shiftMask

@Suite struct ForwardedChordLedgerTests {
    @Test func aChordSentJustNowIsRemembered() {
        var ledger = ForwardedChordLedger()
        ledger.record(character: "c", modifiers: command, at: 10.0)
        #expect(ledger.wasForwarded(character: "c", modifiers: command, at: 10.05))
    }

    @Test func aChordNeverSentIsNotRemembered() {
        let ledger = ForwardedChordLedger()
        #expect(!ledger.wasForwarded(character: "c", modifiers: command, at: 10.0))
    }

    @Test func otherKeysAndOtherModifiersDoNotMatch() {
        var ledger = ForwardedChordLedger()
        ledger.record(character: "c", modifiers: command, at: 10.0)
        #expect(!ledger.wasForwarded(character: "x", modifiers: command, at: 10.05))
        #expect(!ledger.wasForwarded(character: "c", modifiers: command | shift, at: 10.05))
        #expect(!ledger.wasForwarded(character: "c", modifiers: 0, at: 10.05))
    }

    @Test func theLetterCaseAndTheDeviceBitsDoNotMatter() {
        var ledger = ForwardedChordLedger()
        // Shift with ⌘: the key command says "z", the press says "Z"; the press carries the device-dependent bits too.
        ledger.record(character: "Z", modifiers: command | shift | 0x0000_0008, at: 5.0)
        #expect(ledger.wasForwarded(character: "z", modifiers: command | shift, at: 5.1))
        #expect(!ledger.wasForwarded(character: "z", modifiers: command, at: 5.1))
    }

    @Test func aChordOlderThanTheWindowIsForgotten() {
        var ledger = ForwardedChordLedger(window: 0.3)
        ledger.record(character: "v", modifiers: command, at: 1.0)
        #expect(ledger.wasForwarded(character: "v", modifiers: command, at: 1.29))
        #expect(!ledger.wasForwarded(character: "v", modifiers: command, at: 1.31))
    }

    @Test func aMenuItemChosenLongAfterTheChordStillActs() {
        var ledger = ForwardedChordLedger()
        ledger.record(character: "c", modifiers: command, at: 1.0)
        // The user taps the same menu item a few seconds later: not the chord's doing.
        #expect(!ledger.wasForwarded(character: "c", modifiers: command, at: 4.0))
    }

    @Test func aTimeBeforeTheChordIsNotAMatch() {
        var ledger = ForwardedChordLedger()
        ledger.record(character: "c", modifiers: command, at: 10.0)
        #expect(!ledger.wasForwarded(character: "c", modifiers: command, at: 9.9))
    }

    @Test func severalChordsAreKeptApartAndTheOldestAreDropped() {
        var ledger = ForwardedChordLedger(window: 100)
        for index in 0..<20 {
            ledger.record(character: String(UnicodeScalar(UInt8(97 + index % 26))), modifiers: command, at: Double(index))
        }
        // The latest eight remain (indexes 12…19: "m" … "t"); "a" (index 0) is gone.
        #expect(ledger.wasForwarded(character: "t", modifiers: command, at: 20))
        #expect(ledger.wasForwarded(character: "m", modifiers: command, at: 20))
        #expect(!ledger.wasForwarded(character: "a", modifiers: command, at: 20))
    }
}

import Testing
@testable import DMInput

@Suite struct InputMethodKeyResolverTests {
    /// A resolver whose reading of the input method comes from `state` (nil = cannot be read) and counts the reads.
    final class Reader: @unchecked Sendable {
        var state: Bool?
        private(set) var reads = 0
        init(_ state: Bool?) { self.state = state }
        func read() -> Bool? {
            reads += 1
            return state
        }
    }

    private func resolver(_ reader: Reader) -> InputMethodKeyResolver {
        InputMethodKeyResolver(isInputMethodOn: { reader.read() })
    }

    @Test func theExtendedCodesAreDeskMeltsOwn() {
        let codes = [JISKeyCode.henkan, JISKeyCode.muhenkan, JISKeyCode.inputMethodToggle, JISKeyCode.katakanaHiragana]
        #expect(codes == [0x100, 0x101, 0x102, 0x103])
        #expect(codes.allSatisfy { $0 > 0x7F })
        // None of them is a modifier, so a client's flagsChanged logic never takes them for one.
        #expect(codes.allSatisfy { ModifierKey.mask(forKeyCode: $0) == nil })
    }

    @Test func henkanAndKatakanaHiraganaAreKanaAndMuhenkanIsEisuForThePressAndTheRelease() {
        var resolver = resolver(Reader(nil))
        for (code, mapped) in [(JISKeyCode.henkan, JISKeyCode.kana), (JISKeyCode.katakanaHiragana, JISKeyCode.kana),
                               (JISKeyCode.muhenkan, JISKeyCode.eisu)] {
            #expect(resolver.resolve(code, isDown: true, isRepeat: false) == .key(mapped))
            #expect(resolver.resolve(code, isDown: true, isRepeat: true) == .key(mapped))
            #expect(resolver.resolve(code, isDown: false, isRepeat: false) == .key(mapped))
            #expect(InputMethodKeyResolver.mappedKeyCode(code) == mapped)
        }
    }

    @Test func otherKeysAreNotMapped() {
        var resolver = resolver(Reader(nil))
        for code: UInt16 in [0x00, 0x24, JISKeyCode.kana, JISKeyCode.eisu, JISKeyCode.yen, 0x104] {
            #expect(resolver.resolve(code, isDown: true, isRepeat: false) == .passthrough)
            #expect(InputMethodKeyResolver.mappedKeyCode(code) == nil)
        }
    }

    @Test func halfWidthFullWidthSwitchesByTheRealState() {
        let reader = Reader(true)
        var resolver = resolver(reader)
        // Japanese input is on: 半角/全角 turns it off with 英数.
        #expect(resolver.resolve(JISKeyCode.inputMethodToggle, isDown: true, isRepeat: false) == .tap(JISKeyCode.eisu))
        #expect(resolver.resolve(JISKeyCode.inputMethodToggle, isDown: false, isRepeat: false) == .drop)
        // Something else (⌃Space, another client) turned it off meanwhile: the next press turns it on.
        reader.state = false
        #expect(resolver.resolve(JISKeyCode.inputMethodToggle, isDown: true, isRepeat: false) == .tap(JISKeyCode.kana))
        #expect(resolver.resolve(JISKeyCode.inputMethodToggle, isDown: false, isRepeat: false) == .drop)
        #expect(reader.reads == 2)
    }

    @Test func aHeldHalfWidthFullWidthSwitchesOnceAndTheNextPressReadsAgain() {
        let reader = Reader(false)
        var resolver = resolver(reader)
        #expect(resolver.resolve(JISKeyCode.inputMethodToggle, isDown: true, isRepeat: false) == .tap(JISKeyCode.kana))
        for _ in 0..<3 {
            #expect(resolver.resolve(JISKeyCode.inputMethodToggle, isDown: true, isRepeat: true) == .drop)
        }
        #expect(resolver.resolve(JISKeyCode.inputMethodToggle, isDown: false, isRepeat: false) == .drop)
        #expect(reader.reads == 1)
        reader.state = true
        #expect(resolver.resolve(JISKeyCode.inputMethodToggle, isDown: true, isRepeat: false) == .tap(JISKeyCode.eisu))
        #expect(reader.reads == 2)
    }

    @Test func aReleaseWithoutAPressDoesNothing() {
        let reader = Reader(true)
        var resolver = resolver(reader)
        #expect(resolver.resolve(JISKeyCode.inputMethodToggle, isDown: false, isRepeat: false) == .drop)
        #expect(reader.reads == 0)
    }

    @Test func withoutAReadingItAlternatesFromOff() {
        var resolver = resolver(Reader(nil))
        #expect(resolver.resolve(JISKeyCode.inputMethodToggle, isDown: true, isRepeat: false) == .tap(JISKeyCode.kana))
        #expect(resolver.resolve(JISKeyCode.inputMethodToggle, isDown: true, isRepeat: false) == .tap(JISKeyCode.eisu))
        #expect(resolver.resolve(JISKeyCode.inputMethodToggle, isDown: true, isRepeat: false) == .tap(JISKeyCode.kana))
    }

    @Test func withoutAReadingWhatWasSentSetsWhatComesNext() {
        var resolver = resolver(Reader(nil))
        // かな that came as itself, or as 変換, turns Japanese input on: 半角/全角 then turns it off.
        _ = resolver.resolve(JISKeyCode.kana, isDown: true, isRepeat: false)
        #expect(resolver.resolve(JISKeyCode.inputMethodToggle, isDown: true, isRepeat: false) == .tap(JISKeyCode.eisu))
        _ = resolver.resolve(JISKeyCode.henkan, isDown: true, isRepeat: false)
        #expect(resolver.resolve(JISKeyCode.inputMethodToggle, isDown: true, isRepeat: false) == .tap(JISKeyCode.eisu))
        // 英数 or 無変換 turns it off: 半角/全角 then turns it on.
        _ = resolver.resolve(JISKeyCode.muhenkan, isDown: true, isRepeat: false)
        #expect(resolver.resolve(JISKeyCode.inputMethodToggle, isDown: true, isRepeat: false) == .tap(JISKeyCode.kana))
        _ = resolver.resolve(JISKeyCode.eisu, isDown: true, isRepeat: false)
        #expect(resolver.resolve(JISKeyCode.inputMethodToggle, isDown: true, isRepeat: false) == .tap(JISKeyCode.kana))
    }

    @Test func aRepeatOfAKeyDoesNotChangeWhatIsRemembered() {
        var resolver = resolver(Reader(nil))
        _ = resolver.resolve(JISKeyCode.kana, isDown: true, isRepeat: false)
        // The release of a held 英数 from before, or its repeat, is not a new press.
        _ = resolver.resolve(JISKeyCode.eisu, isDown: true, isRepeat: true)
        _ = resolver.resolve(JISKeyCode.eisu, isDown: false, isRepeat: false)
        #expect(resolver.resolve(JISKeyCode.inputMethodToggle, isDown: true, isRepeat: false) == .tap(JISKeyCode.eisu))
    }

    @Test func theReadingWinsOverWhatIsRemembered() {
        let reader = Reader(false)
        var resolver = resolver(reader)
        _ = resolver.resolve(JISKeyCode.kana, isDown: true, isRepeat: false)  // remembered: on
        // …but the real state is off (⌃Space turned it off).
        #expect(resolver.resolve(JISKeyCode.inputMethodToggle, isDown: true, isRepeat: false) == .tap(JISKeyCode.kana))
    }
}

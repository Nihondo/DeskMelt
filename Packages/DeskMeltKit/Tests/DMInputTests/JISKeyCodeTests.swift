#if canImport(Carbon)
import Carbon.HIToolbox
import Testing
@testable import DMInput

@Suite struct JISKeyCodeTests {
    @Test func matchesCarbonConstants() {
        #expect(Int(JISKeyCode.yen) == kVK_JIS_Yen)
        #expect(Int(JISKeyCode.underscore) == kVK_JIS_Underscore)
        #expect(Int(JISKeyCode.keypadComma) == kVK_JIS_KeypadComma)
        #expect(Int(JISKeyCode.eisu) == kVK_JIS_Eisu)
        #expect(Int(JISKeyCode.kana) == kVK_JIS_Kana)
    }
}
#endif

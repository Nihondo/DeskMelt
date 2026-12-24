import XCTest

/// G-62: which input sources count as "Japanese input is on" (ids measured on mac-vm and mac-server, 2026-11-22).
final class InputSourceReaderTests: XCTestCase {
    func testKotoeriJapaneseModeIsOn() {
        XCTAssertTrue(InputSourceReader.isJapaneseInputOn(
            isInputMode: true, sourceID: "com.apple.inputmethod.Kotoeri.RomajiTyping.Japanese",
            modeID: "com.apple.inputmethod.Japanese"))
    }

    func testOtherJapaneseModesOfAnInputMethodAreOn() {
        for mode in ["Katakana", "FullWidthRoman", "HalfWidthKana"] {
            XCTAssertTrue(InputSourceReader.isJapaneseInputOn(
                isInputMode: true, sourceID: "com.apple.inputmethod.Kotoeri.RomajiTyping.\(mode)",
                modeID: "com.apple.inputmethod.\(mode)"), mode)
        }
    }

    func testAKeyboardLayoutIsOff() {
        XCTAssertFalse(InputSourceReader.isJapaneseInputOn(isInputMode: false, sourceID: "com.apple.keylayout.ABC", modeID: nil))
        XCTAssertFalse(InputSourceReader.isJapaneseInputOn(isInputMode: false, sourceID: "com.apple.keylayout.US", modeID: nil))
    }

    func testTheRomanModeOfTheInputMethodIsOff() {
        XCTAssertFalse(InputSourceReader.isJapaneseInputOn(
            isInputMode: true, sourceID: "com.apple.inputmethod.Kotoeri.RomajiTyping.Roman", modeID: "com.apple.inputmethod.Roman"))
        XCTAssertFalse(InputSourceReader.isJapaneseInputOn(
            isInputMode: true, sourceID: "com.example.Japanese", modeID: "com.example.inputmethod.Roman"))
    }

    /// The real reading on this Mac must not crash or hang off the main thread; its value depends on the machine.
    func testTheRealReadingFromABackgroundQueueAnswersOrGivesUp() {
        let finished = expectation(description: "read")
        DispatchQueue.global().async {
            _ = InputSourceReader.isInputMethodOn()
            finished.fulfill()
        }
        // The main thread of the test runner is free to answer while this waits.
        wait(for: [finished], timeout: 5)
    }
}

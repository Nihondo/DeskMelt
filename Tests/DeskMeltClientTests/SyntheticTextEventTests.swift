import CoreGraphics
import DMInput
import XCTest

final class SyntheticTextEventTests: XCTestCase {
    private func unicodeEvent(_ text: String, isDown: Bool = true) throws -> CGEvent {
        let event = try XCTUnwrap(CGEvent(keyboardEventSource: nil, virtualKey: 0, keyDown: isDown))
        let units = Array(text.utf16)
        event.keyboardSetUnicodeString(stringLength: units.count, unicodeString: units)
        return event
    }

    func testMarkedEventReturnsItsWholeText() throws {
        let event = try unicodeEvent("appearance 設定")
        SyntheticTextEvent.mark(event)
        XCTAssertEqual(SyntheticTextEvent.text(in: event), "appearance 設定")
    }

    func testMarkedChunkOfMaximumLengthIsNotCut() throws {
        let text = String(repeating: "あ", count: UnicodeTyping.maximumUnitsPerEvent)
        let event = try unicodeEvent(text)
        SyntheticTextEvent.mark(event)
        XCTAssertEqual(SyntheticTextEvent.text(in: event), text)
    }

    func testEventsWithoutTheMarkAreLeftAlone() throws {
        // A typed key, or another tool's Unicode event, keeps its key-code handling.
        let plain = try unicodeEvent("a")
        XCTAssertNil(SyntheticTextEvent.text(in: plain))
        let other = try unicodeEvent("a")
        other.setIntegerValueField(.eventSourceUserData, value: 1)
        XCTAssertNil(SyntheticTextEvent.text(in: other))
    }
}

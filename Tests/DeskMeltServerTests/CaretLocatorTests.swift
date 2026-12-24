import CoreGraphics
import XCTest

/// `CaretLocator.caret` with the bounds TextEdit and CotEditor gave on 2026-11-04 (M-43): their empty range is one line
/// above the caret, their characters are where they are drawn.
final class CaretLocatorTests: XCTestCase {
    private typealias Character = CaretLocator.CharacterBounds

    private func caret(empty: CGRect?, next: Character?, previous: Character?, lineStart: CGFloat? = nil) -> CGRect? {
        CaretLocator.caret(empty: empty, next: next, previous: previous, lineStart: { lineStart })
    }

    func testTheCharacterAfterTheCaretWinsOverTheEmptyRangeOneLineAbove() {
        let rect = caret(empty: CGRect(x: 396, y: 165, width: 0, height: 13),
                         next: Character(rect: CGRect(x: 396, y: 178, width: 6.6, height: 13), isLineBreak: false),
                         previous: nil)
        XCTAssertEqual(rect, CGRect(x: 396, y: 178, width: 1, height: 13))
    }

    func testAtTheEndOfALineTheCharacterBeforeTellsAndNotTheLineBreak() {
        // CotEditor's last line break: two lines high and left of the line.
        let rect = caret(empty: CGRect(x: 1028, y: 145.2, width: 0, height: 31.2),
                         next: Character(rect: CGRect(x: 933, y: 176.4, width: 5, height: 62.4), isLineBreak: true),
                         previous: Character(rect: CGRect(x: 1019, y: 176.4, width: 9, height: 31.2), isLineBreak: false))
        XCTAssertEqual(rect, CGRect(x: 1028, y: 176.4, width: 1, height: 31.2))
    }

    func testAnEmptyLineIsWhereItsLineBreakIs() {
        let rect = caret(empty: CGRect(x: 425, y: 207, width: 0, height: 13),
                         next: Character(rect: CGRect(x: 425, y: 220, width: 600, height: 13), isLineBreak: true),
                         previous: Character(rect: CGRect(x: 480, y: 207, width: 560, height: 13), isLineBreak: true))
        XCTAssertEqual(rect, CGRect(x: 425, y: 220, width: 1, height: 13))
    }

    func testTheEmptyLastLineIsBelowTheLastLineBreak() {
        let rect = caret(empty: CGRect(x: 938, y: 176.4, width: 0, height: 31.2), next: nil,
                         previous: Character(rect: CGRect(x: 933, y: 176.4, width: 5, height: 62.4), isLineBreak: true))
        XCTAssertEqual(rect, CGRect(x: 938, y: 207.6, width: 1, height: 31.2))
    }

    func testWithoutAnEmptyRangeTheLastLineStartsWhereTheTextDoes() {
        let rect = caret(empty: nil, next: nil,
                         previous: Character(rect: CGRect(x: 449, y: 204, width: 583, height: 13), isLineBreak: true),
                         lineStart: 396)
        XCTAssertEqual(rect, CGRect(x: 396, y: 217, width: 1, height: 13))
    }

    func testAnEmptyRangeAboveItsTextIsKeptInside() {
        let rect = CaretLocator.caret(empty: CGRect(x: 967, y: 111.8, width: 0, height: 31.2), next: nil, previous: nil,
                                      lineStart: { nil }, textTop: 137)
        XCTAssertEqual(rect, CGRect(x: 967, y: 137, width: 0, height: 31.2))
    }

    func testAppsThatOnlyAnswerTheEmptyRangeKeepIt() {
        XCTAssertEqual(caret(empty: CGRect(x: 10, y: 20, width: 0, height: 15), next: nil, previous: nil),
                       CGRect(x: 10, y: 20, width: 0, height: 15))
        XCTAssertNil(caret(empty: CGRect(x: 0, y: 1620, width: 0, height: 0), next: nil, previous: nil))
    }
}

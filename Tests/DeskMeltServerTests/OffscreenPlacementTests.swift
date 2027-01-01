import XCTest

/// M-24: a screen of 1920x1080 points with the menu bar (25) and the Dock at the bottom (70), and a second screen of
/// 1440x900 to its right, in Accessibility's coordinates.
final class OffscreenPlacementTests: XCTestCase {
    private let primary = OffscreenPlacement.Screen(frame: CGRect(x: 0, y: 0, width: 1920, height: 1080),
                                                    visible: CGRect(x: 0, y: 25, width: 1920, height: 985))
    private let second = OffscreenPlacement.Screen(frame: CGRect(x: 1920, y: 0, width: 1440, height: 900),
                                                   visible: CGRect(x: 1920, y: 25, width: 1440, height: 875))

    func testAWindowInsideItsScreenStays() {
        XCTAssertNil(OffscreenPlacement.origin(for: CGRect(x: 100, y: 100, width: 480, height: 392), among: [primary]))
        // Over the Dock but inside the screen: nothing is cut off, nothing moves.
        XCTAssertNil(OffscreenPlacement.origin(for: CGRect(x: 100, y: 680, width: 480, height: 392), among: [primary]))
        // Rounded frames a point past the edge.
        XCTAssertNil(OffscreenPlacement.origin(for: CGRect(x: 1441, y: 100, width: 480, height: 392), among: [primary]))
    }

    func testAWindowPastTheRightEdgeMovesJustInside() {
        // The measured case: half of a 480-point window past the right edge.
        let origin = OffscreenPlacement.origin(for: CGRect(x: 1680, y: 300, width: 480, height: 392), among: [primary])
        XCTAssertEqual(origin, CGPoint(x: 1440, y: 300))
    }

    func testAWindowPastTheLeftEdgeMovesJustInside() {
        let origin = OffscreenPlacement.origin(for: CGRect(x: -240, y: 300, width: 480, height: 392), among: [primary])
        XCTAssertEqual(origin, CGPoint(x: 0, y: 300))
    }

    func testAWindowPastTheBottomMovesAboveTheDock() {
        let origin = OffscreenPlacement.origin(for: CGRect(x: 500, y: 884, width: 480, height: 392), among: [primary])
        XCTAssertEqual(origin, CGPoint(x: 500, y: 618))
    }

    func testAWindowTallerThanTheScreenKeepsItsTopLeftCornerOnIt() {
        let origin = OffscreenPlacement.origin(for: CGRect(x: 1700, y: 200, width: 600, height: 1400), among: [primary])
        XCTAssertEqual(origin, CGPoint(x: 1320, y: 25))
        // Moved once, it stays: its top-left corner is as far in as it goes.
        XCTAssertNil(OffscreenPlacement.origin(for: CGRect(x: 1320, y: 25, width: 600, height: 1400), among: [primary]))
    }

    func testAWindowAcrossTwoScreensMovesOntoTheOneHoldingMostOfIt() {
        // 300 points on the primary screen, 180 on the second: it goes onto the primary one.
        let origin = OffscreenPlacement.origin(for: CGRect(x: 1620, y: 300, width: 480, height: 392), among: [primary, second])
        XCTAssertEqual(origin, CGPoint(x: 1440, y: 300))
        // Mostly on the second screen, past its bottom.
        let lower = OffscreenPlacement.origin(for: CGRect(x: 2000, y: 700, width: 480, height: 392), among: [primary, second])
        XCTAssertEqual(lower, CGPoint(x: 2000, y: 508))
    }

    func testAWindowOnNoScreenGoesOntoThePrimaryOne() {
        let origin = OffscreenPlacement.origin(for: CGRect(x: 5000, y: 300, width: 480, height: 392), among: [primary, second])
        XCTAssertEqual(origin, CGPoint(x: 1440, y: 300))
    }

    // MARK: A window that grew by itself (G-120)

    private func isPastEdgeByGrowth(_ before: CGRect, _ after: CGRect, second hasSecond: Bool = false) -> Bool {
        OffscreenPlacement.isPastEdgeByGrowth(from: before, to: after, among: hasSecond ? [primary, second] : [primary])
    }

    func testAWindowThatGrewPastTheEdgeIsBroughtBack() {
        // The measured case: at the right edge, longer and lower than before.
        let before = CGRect(x: 750, y: 200, width: 1170, height: 635)
        let after = CGRect(x: 750, y: 200, width: 1400, height: 122)
        XCTAssertTrue(isPastEdgeByGrowth(before, after))
        XCTAssertEqual(OffscreenPlacement.origin(for: after, among: [primary]), CGPoint(x: 520, y: 200))
        // Past the bottom, and to both sides at once (around its centre).
        XCTAssertTrue(isPastEdgeByGrowth(CGRect(x: 100, y: 600, width: 500, height: 400), CGRect(x: 100, y: 600, width: 500, height: 600)))
        XCTAssertTrue(isPastEdgeByGrowth(CGRect(x: 100, y: 200, width: 500, height: 400), CGRect(x: -100, y: 200, width: 900, height: 400)))
        // Larger than the screen: its top-left corner goes as far in as it can.
        XCTAssertTrue(isPastEdgeByGrowth(CGRect(x: 100, y: 200, width: 500, height: 400), CGRect(x: 100, y: 200, width: 2400, height: 400)))
    }

    func testAWindowThatGrewInsideTheScreenStays() {
        XCTAssertFalse(isPastEdgeByGrowth(CGRect(x: 200, y: 200, width: 1170, height: 635), CGRect(x: 200, y: 200, width: 1400, height: 122)))
        // Full screen, and a rounded point past the edge.
        XCTAssertFalse(isPastEdgeByGrowth(CGRect(x: 200, y: 200, width: 1170, height: 635), primary.frame))
        XCTAssertFalse(isPastEdgeByGrowth(CGRect(x: 1000, y: 200, width: 500, height: 400), CGRect(x: 1000, y: 200, width: 921, height: 400)))
    }

    func testAWindowPutPastTheEdgeStaysThere() {
        let before = CGRect(x: 1000, y: 200, width: 500, height: 400)
        // Only moved, moved and made smaller, moved while it grew.
        XCTAssertFalse(isPastEdgeByGrowth(before, CGRect(x: 1700, y: 200, width: 500, height: 400)))
        XCTAssertFalse(isPastEdgeByGrowth(before, CGRect(x: 1700, y: 200, width: 400, height: 300)))
        XCTAssertFalse(isPastEdgeByGrowth(before, CGRect(x: 1700, y: 200, width: 600, height: 400)))
        // It was past the edge before it grew.
        XCTAssertFalse(isPastEdgeByGrowth(CGRect(x: 1700, y: 200, width: 500, height: 400), CGRect(x: 1700, y: 200, width: 800, height: 400)))
    }

    func testAWindowThatGrewOntoTheNextScreenIsBroughtBack() {
        let after = CGRect(x: 1400, y: 200, width: 1000, height: 400)
        XCTAssertTrue(isPastEdgeByGrowth(CGRect(x: 1400, y: 200, width: 480, height: 400), after, second: true))
        XCTAssertEqual(OffscreenPlacement.origin(for: after, among: [primary, second]), CGPoint(x: 920, y: 200))
    }

    func testNoScreensMeansNoMove() {
        XCTAssertFalse(OffscreenPlacement.isPastEdgeByGrowth(from: CGRect(x: 0, y: 0, width: 10, height: 10),
                                                             to: CGRect(x: 0, y: 0, width: 20, height: 10), among: []))
        XCTAssertNil(OffscreenPlacement.origin(for: CGRect(x: 5000, y: 300, width: 480, height: 392), among: []))
    }
}

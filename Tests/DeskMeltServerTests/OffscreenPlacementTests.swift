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

    func testNoScreensMeansNoMove() {
        XCTAssertNil(OffscreenPlacement.origin(for: CGRect(x: 5000, y: 300, width: 480, height: 392), among: []))
    }
}

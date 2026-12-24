import XCTest

/// I-39: values measured on mac-server (1920x1080 points, the Dock on the left: visible x 55...1920, y 31...1080 in
/// Accessibility's coordinates) with a Transmit window at (1003, 424), 762x468, and the iPad's stage of 1180x708.
final class FitPlacementTests: XCTestCase {
    private let visible = CGRect(x: 55, y: 31, width: 1865, height: 1049)
    private let transmit = CGRect(x: 1003, y: 424, width: 762, height: 468)
    private let stage = CGSize(width: 1180, height: 708)

    func testAWindowNearTheEdgeIsMovedSoThatTheAskedSizeFits() {
        let result = FitPlacement.place(requested: stage, frame: transmit, visible: visible, home: nil)
        XCTAssertEqual(result.frame.size, stage)
        XCTAssertEqual(result.frame.origin, CGPoint(x: 740, y: 372))  // as far right and down as the screen allows
        XCTAssertTrue(visible.contains(result.frame))
        XCTAssertEqual(result.home, transmit.origin)
    }

    func testAWindowThatFitsWhereItIsStaysAndRemembersNothing() {
        let frame = CGRect(x: 100, y: 100, width: 600, height: 400)
        let result = FitPlacement.place(requested: stage, frame: frame, visible: visible, home: nil)
        XCTAssertEqual(result.frame, CGRect(x: 100, y: 100, width: 1180, height: 708))
        XCTAssertNil(result.home)
    }

    func testASizeLargerThanTheScreenIsReducedAsAWhole() {
        let result = FitPlacement.place(requested: CGSize(width: 3000, height: 1500), frame: transmit, visible: visible, home: nil)
        XCTAssertLessThanOrEqual(result.frame.width, visible.width)
        XCTAssertLessThanOrEqual(result.frame.height, visible.height)
        XCTAssertEqual(result.frame.width / result.frame.height, 2, accuracy: 0.01)
        XCTAssertTrue(visible.contains(result.frame))
    }

    func testTheOriginalPlaceIsUsedAgainWhenTheWindowGivesItsSizeBack() {
        let fitted = FitPlacement.place(requested: stage, frame: transmit, visible: visible, home: nil)
        let back = FitPlacement.place(requested: transmit.size, frame: fitted.frame, visible: visible, home: fitted.home)
        XCTAssertEqual(back.frame, transmit)
        XCTAssertNil(back.home)
    }

    func testTheHomeStaysWhileTheWindowIsStillMovedByAnotherFit() {
        let fitted = FitPlacement.place(requested: stage, frame: transmit, visible: visible, home: nil)
        // A second fit to a size that again does not fit at home keeps the first home, not the moved place.
        let again = FitPlacement.place(requested: CGSize(width: 1200, height: 720), frame: fitted.frame, visible: visible, home: fitted.home)
        XCTAssertEqual(again.home, transmit.origin)
        XCTAssertTrue(visible.contains(again.frame))
    }

    /// The cases of `Tests/Fixtures/server/fit-placement.json`, run by `dm-core/src/window.rs` too (P-fit-placement).
    func testTheCasesSharedWithRust() throws {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Packages/DeskMeltKit/Tests/Fixtures/server/fit-placement.json")
        let fixture = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
        let cases = try XCTUnwrap(fixture["cases"] as? [[String: Any]])
        XCTAssertEqual(cases.count, 12)
        func rect(_ value: Any?) throws -> CGRect {
            let v = try XCTUnwrap(value as? [Double])
            return CGRect(x: v[0], y: v[1], width: v[2], height: v[3])
        }
        func point(_ value: Any?) -> CGPoint? {
            (value as? [Double]).map { CGPoint(x: $0[0], y: $0[1]) }
        }
        for item in cases {
            let name = item["name"] as? String ?? "?"
            let requested = try XCTUnwrap(item["requested"] as? [Double])
            let expected = try XCTUnwrap(item["expected"] as? [String: Any])
            let result = FitPlacement.place(requested: CGSize(width: requested[0], height: requested[1]),
                                            frame: try rect(item["frame"]), visible: try rect(item["visible"]),
                                            home: point(item["home"]))
            XCTAssertEqual(result.frame, try rect(expected["frame"]), name)
            XCTAssertEqual(result.home, point(expected["home"]), name)
        }
    }

    func testTheVisibleAreaIsTheScreenThatHoldsMostOfTheWindow() {
        let left = CGRect(x: 0, y: 0, width: 1000, height: 800)
        let right = CGRect(x: 1000, y: 0, width: 1000, height: 800)
        XCTAssertEqual(FitPlacement.visibleArea(for: CGRect(x: 900, y: 100, width: 400, height: 200), among: [left, right]), right)
        XCTAssertEqual(FitPlacement.visibleArea(for: CGRect(x: 100, y: 100, width: 400, height: 200), among: [left, right]), left)
        XCTAssertNil(FitPlacement.visibleArea(for: transmit, among: []))
    }
}

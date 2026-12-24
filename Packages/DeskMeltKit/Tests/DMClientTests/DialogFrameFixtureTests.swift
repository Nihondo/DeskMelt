import CoreGraphics
import Foundation
import Testing
@testable import DMClient

/// `Tests/Fixtures/stage/dialog-frame.json` is read by `dm-client-core/tests/dialog_frame.rs` too (P-dialog-frame): a dialog
/// is placed over its parent's picture the same on the iPad and on Android.
@Suite struct DialogFrameFixtureTests {
    private static func fixture() throws -> [[String: Any]] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/stage/dialog-frame.json")
        let root = try #require(try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
        return try #require(root["cases"] as? [[String: Any]])
    }

    private static func number(_ value: Any?) throws -> Double {
        try #require((value as? NSNumber)?.doubleValue)
    }

    @Test func everyCaseOfTheFixture() throws {
        let cases = try Self.fixture()
        #expect(cases.count >= 8)
        for item in cases {
            let name = item["name"] as? String ?? "?"
            let shown = try #require(item["shown"] as? [String: Any])
            let frame = DialogFrame.place(
                parentWidth: try Self.number(item["parentWidth"]),
                offsetX: try Self.number(item["offsetX"]), offsetY: try Self.number(item["offsetY"]),
                size: CGSize(width: try Self.number(item["width"]), height: try Self.number(item["height"])),
                shown: CGRect(x: try Self.number(shown["x"]), y: try Self.number(shown["y"]), width: try Self.number(shown["width"]), height: 0),
                space: CGSize(width: try Self.number(item["spaceWidth"]), height: try Self.number(item["spaceHeight"])))
            if let expected = item["frame"] as? [String: Any] {
                let want = CGRect(x: try Self.number(expected["x"]), y: try Self.number(expected["y"]),
                                  width: try Self.number(expected["width"]), height: try Self.number(expected["height"]))
                #expect(frame == want, "\(name)")
            } else {
                #expect(frame == nil, "\(name)")
            }
        }
    }

    /// JSON has no infinity: the picture's place that is not a number is checked here, as the Rust side checks it.
    @Test func aPictureNotAtANumberPlacesNoDialog() {
        for shown in [CGRect(x: CGFloat.infinity, y: 0, width: 400, height: 0), CGRect(x: 0, y: CGFloat.nan, width: 400, height: 0)] {
            #expect(DialogFrame.place(parentWidth: 800, offsetX: 10, offsetY: 10, size: CGSize(width: 200, height: 100),
                                      shown: shown, space: CGSize(width: 1000, height: 800)) == nil)
        }
    }
}

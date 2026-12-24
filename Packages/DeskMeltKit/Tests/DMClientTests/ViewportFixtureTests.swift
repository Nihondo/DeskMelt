import CoreGraphics
import Foundation
import Testing
@testable import DMClient

/// The cases of `Tests/Fixtures/client/viewport.json` (P-viewport), run by `dm-client-core/src/viewport.rs` too: the
/// map, the keyboard shift and the edge scroll of the stage are the same on the iPad and Android.
@Suite struct ViewportFixtureTests {
    private static func fixture() throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/client/viewport.json")
        return try #require(try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
    }

    private static func rect(_ value: Any?) -> CGRect? {
        (value as? [Double]).map { CGRect(x: $0[0], y: $0[1], width: $0[2], height: $0[3]) }
    }

    private static func close(_ values: [CGFloat], _ expected: Any?) -> Bool {
        guard let expected = expected as? [Double], expected.count == values.count else { return false }
        return zip(values, expected).allSatisfy { abs($0 - $1) < 1e-9 }
    }

    @Test func theMap() throws {
        for item in try #require(try Self.fixture()["navigator"] as? [[String: Any]]) {
            let name = item["name"] as? String ?? "?"
            let navigator = ViewportNavigator(videoFrame: try #require(Self.rect(item["video"])),
                                              visibleArea: try #require(Self.rect(item["area"])),
                                              maximumSide: item["maximumSide"] as? Double ?? 0,
                                              minimumSide: item["minimumSide"] as? Double ?? 24)
            guard let expected = item["expected"] as? [String: Any] else {
                #expect(navigator == nil, "\(name)")
                continue
            }
            let map = try #require(navigator, "\(name)")
            #expect(Self.close([map.size.width, map.size.height], expected["size"]), "\(name) size")
            let v = map.visibleFrame
            #expect(Self.close([v.minX, v.minY, v.width, v.height], expected["visible"]), "\(name) visible")
            if let drag = item["drag"] as? [Double] {
                let moved = map.canvasTranslation(CGSize(width: drag[0], height: drag[1]))
                #expect(Self.close([moved.x, moved.y], expected["drag"]), "\(name) drag")
            }
            if let center = item["center"] as? [Double] {
                let moved = map.translationCentering(CGPoint(x: center[0], y: center[1]))
                #expect(Self.close([moved.x, moved.y], expected["center"]), "\(name) center")
            }
        }
    }

    @Test func theKeyboardShift() throws {
        for item in try #require(try Self.fixture()["keyboard"] as? [[String: Any]]) {
            let name = item["name"] as? String ?? "?"
            let video = try #require(Self.rect(item["video"]))
            let height = item["visibleHeight"] as? Double ?? 0
            #expect(Self.close([KeyboardViewport.maximumShift(videoFrame: video, visibleHeight: height)], [item["maximum"] as? Double ?? -1]), "\(name) maximum")
            let shift = KeyboardViewport.shift(current: item["current"] as? Double ?? 0, videoFrame: video, visibleHeight: height,
                                               focus: Self.rect(item["focus"]))
            #expect(Self.close([shift], [item["expected"] as? Double ?? -1]), "\(name)")
        }
    }

    @Test func theEdgeScroll() throws {
        for item in try #require(try Self.fixture()["edge"] as? [[String: Any]]) {
            let cursor = try #require(item["cursor"] as? [Double])
            let velocity = EdgeAutoScroll.velocity(cursor: CGPoint(x: cursor[0], y: cursor[1]),
                                                   visibleArea: try #require(Self.rect(item["area"])),
                                                   videoFrame: try #require(Self.rect(item["video"])))
            #expect(Self.close([velocity.dx, velocity.dy], item["expected"]), "\(item)")
        }
    }
}

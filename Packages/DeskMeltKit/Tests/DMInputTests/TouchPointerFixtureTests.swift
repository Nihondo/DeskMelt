import CoreGraphics
import DMInput
import DMProtocol
import Foundation
import Testing

/// The cases of `Tests/Fixtures/input/touch-pointer.json` (P-touch-pointer), run by `dm-client-core/src/touch.rs` too:
/// clicks, the trackpad cursor and the scroll glide behave alike on the iPad and Android.
@Suite struct TouchPointerFixtureTests {
    private static func fixture() throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/input/touch-pointer.json")
        return try #require(try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
    }

    private static func close(_ a: Double, _ b: Double) -> Bool { abs(a - b) < 1e-9 }

    @Test func clicks() throws {
        for item in try #require(try Self.fixture()["clicks"] as? [[String: Any]]) {
            var sequence = ClickSequence()
            let counts = try #require(item["taps"] as? [[Double]]).map { sequence.click(at: CGPoint(x: $0[0], y: $0[1]), time: $0[2]) }
            #expect(counts == item["expected"] as? [Int], "\(item["name"] ?? "?")")
        }
    }

    @Test func theCursor() throws {
        for item in try #require(try Self.fixture()["cursor"] as? [[String: Any]]) {
            var cursor = VirtualCursor()
            let expected = try #require(item["expected"] as? [[Double]])
            let ops = try #require(item["ops"] as? [[String: [Double]]])
            #expect(ops.count == expected.count, "\(item["name"] ?? "?"): one expectation per op")
            for (op, want) in zip(ops, expected) {
                if let m = op["move"] {
                    cursor.move(dx: m[0], dy: m[1], in: CGSize(width: m[2], height: m[3]))
                } else if let t = op["translate"] {
                    cursor.translate(dx: t[0], dy: t[1])
                } else if let a = op["areas"] {
                    #expect(a.count % 4 == 0, "\(item["name"] ?? "?"): four numbers per area")
                    cursor.setAreas(stride(from: 0, to: a.count - a.count % 4, by: 4).map {
                        CGRect(x: a[$0], y: a[$0 + 1], width: a[$0 + 2], height: a[$0 + 3])
                    })
                } else {
                    Issue.record("unknown op \(op.keys.sorted())")
                }
                #expect(Self.close(cursor.position.x, want[0]) && Self.close(cursor.position.y, want[1]),
                        "\(item["name"] ?? "?"): \(cursor.position) vs \(want)")
            }
        }
    }

    @Test func theGlide() throws {
        for item in try #require(try Self.fixture()["glide"] as? [[String: Any]]) {
            let name = item["name"] as? String ?? "?"
            let velocity = try #require(item["velocity"] as? [Double])
            let start = ScrollMomentum(velocity: CGVector(dx: velocity[0], dy: velocity[1]))
            guard let expected = item["expected"] as? [[String: Any]] else {
                #expect(start == nil, "\(name)")
                continue
            }
            var glide = try #require(start)
            let steps = try #require(item["steps"] as? [Double])
            #expect(steps.count == expected.count, "\(name): one expectation per step")
            for (elapsed, want) in zip(steps, expected) {
                let distance = glide.step(elapsed: elapsed)
                let wanted = try #require(want["distance"] as? [Double])
                #expect(Self.close(distance.dx, wanted[0]) && Self.close(distance.dy, wanted[1]), "\(name): \(distance) vs \(wanted)")
                #expect(glide.isFinished == want["finished"] as? Bool, "\(name)")
            }
        }
    }
}

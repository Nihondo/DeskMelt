import DMProtocol
import Foundation
import Testing

/// A value of the fixture, or a thrown error (`#require` cannot be nested).
private struct MissingValue: Error { let what: String }
private func value<T>(_ any: Any?, _ what: String = "value") throws -> T {
    guard let found = any as? T else { throw MissingValue(what: what) }
    return found
}

/// The `activity` cases of `Tests/Fixtures/server/stream-policy.json` are run by `dm-core/src/stream_activity.rs` too
/// (P-stream-activity): both servers hold, send and capture a stream's frames alike at each activity level.
@Suite struct StreamActivityFixtureTests {
    private static func activity() throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/server/stream-policy.json")
        let object = try #require(try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
        return (try value(object["activity"]) as [String: Any])
    }

    private static func level(_ raw: Any?) throws -> StreamActivity {
        try #require(StreamActivity(rawValue: (try value(raw) as String)))
    }

    @Test func theCasesSharedWithRust() throws {
        let data = try Self.activity()
        for item in try #require(data["effective"] as? [[String: Any]]) {
            let effective = try Self.level(item["requested"]).effective(isMinimized: (try value(item["isMinimized"]) as Bool))
            #expect(effective == (try Self.level(item["expected"])), "\(item)")
        }
        for item in try #require(data["holdsFrame"] as? [[String: Any]]) {
            let holds = try Self.level(item["activity"]).holdsFrame(
                secondsSinceLastSent: (try value(item["secondsSinceLastSent"]) as Double),
                needsKeyFrame: (try value(item["needsKeyFrame"]) as Bool))
            #expect(holds == item["expected"] as? Bool, "\(item)")
        }
        for item in try #require(data["captureInterval"] as? [[String: Any]]) {
            #expect(try Self.level(item["activity"]).captureInterval == item["expected"] as? Double, "\(item)")
        }
    }
}

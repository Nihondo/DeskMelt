import Foundation
import Testing
@testable import DMClient

/// The cases of `Tests/Fixtures/client/stats-idle.json` are run by `dm-client-core/src/stats_idle.rs` too (P-stats-idle):
/// every client shows a stream the server sends nothing of as idle (G-78).
@Suite struct IdleStreamStatsTests {
    private struct Fixture: Decodable {
        struct Stats: Decodable {
            var framesPerSecond: Double
            var megabitsPerSecond: Double
            var latencyMilliseconds: Double?
            var pixelWidth: Int
            var pixelHeight: Int

            var value: StreamStats {
                StreamStats(framesPerSecond: framesPerSecond, megabitsPerSecond: megabitsPerSecond,
                            latencyMilliseconds: latencyMilliseconds, pixelWidth: pixelWidth, pixelHeight: pixelHeight)
            }
        }
        struct Case: Decodable {
            var name: String
            var previous: Stats?
            var serverSentFrames: Int
            var idle: Stats?
        }
        var cases: [Case]
    }

    @Test func theCasesSharedWithRustGiveTheSameAnswer() throws {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/client/stats-idle.json")
        let fixture = try JSONDecoder().decode(Fixture.self, from: Data(contentsOf: url))
        #expect(fixture.cases.count >= 8)
        for item in fixture.cases {
            #expect(IdleStreamStats.stats(previous: item.previous?.value, serverSentFrames: item.serverSentFrames) == item.idle?.value,
                    "\(item.name)")
        }
    }
}

import DMProtocol
import Foundation
import Testing

/// The cases of `Tests/Fixtures/server/silence.json` are run by `dm-core/tests/server_silence.rs` too (P-server-silence): both
/// servers close a quiet connection after the same time.
@Suite struct ServerSilenceFixtureTests {
    private static func fixture() throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/server/silence.json")
        return try #require(try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
    }

    @Test func theCasesSharedWithRust() throws {
        let fixture = try Self.fixture()
        #expect(ServerSilence.limit == fixture["limitSeconds"] as? Double)
        let cases = try #require(fixture["cases"] as? [[String: Any]])
        #expect(!cases.isEmpty)
        for item in cases {
            let seconds = try #require(item["silentSeconds"] as? Double)
            #expect(ServerSilence.isTooLong(silentFor: seconds) == item["closes"] as? Bool, "\(item)")
        }
    }

    @Test func theServerLooksOftenEnough() {
        #expect(ServerSilence.checkInterval < ServerSilence.limit / 2)
    }
}

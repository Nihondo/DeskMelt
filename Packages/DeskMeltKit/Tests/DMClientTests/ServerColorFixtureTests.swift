import Foundation
import Testing
@testable import DMClient

/// The indices of `Tests/Fixtures/client/server-color.json` (P-server-color), checked by
/// `dm-client-core/src/server_color.rs` too: a server has the same color on every client.
@Suite struct ServerColorFixtureTests {
    @Test func theIndicesSharedWithRust() throws {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/client/server-color.json")
        let fixture = try #require(try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
        #expect(fixture["count"] as? Int == ServerColor.count)
        let indices = try #require(fixture["index"] as? [String: Int])
        #expect(indices.count == 7)
        for (key, expected) in indices {
            #expect(ServerColor.index(for: key) == expected, "\(key)")
        }
    }
}

import Foundation
import Testing
@testable import DMClient

/// `Tests/Fixtures/client/pairing-code-keychain.json` is read by `deskmelt-mcp/tests/pairing_code_keychain.rs` too
/// (P-pairing-code-keychain): the MCP helper looks a server's pairing code up where the Mac client wrote it.
@Suite struct PairingCodeKeychainFixtureTests {
    private static func fixture() throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/client/pairing-code-keychain.json")
        return try #require(try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
    }

    @Test func theServiceAndAccountsSharedWithRust() throws {
        let fixture = try Self.fixture()
        #expect(SavedServerStore.pairingCodeService == fixture["service"] as? String)
        let accounts = try #require(fixture["accounts"] as? [[String: Any]])
        #expect(!accounts.isEmpty)
        for entry in accounts {
            let server = SavedServer(host: try #require(entry["host"] as? String), port: UInt16(try #require(entry["port"] as? Int)),
                                     name: nil, serverID: nil, lastConnected: .distantPast)
            #expect(server.id == entry["account"] as? String)
        }
    }
}

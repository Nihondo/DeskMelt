import DMTransport
import Foundation
import Network
import Testing

/// `Tests/Fixtures/transport/keepalive.json` is read by `dm-core/tests/tcp_keepalive.rs` too (P-tcp-keepalive): every client and
/// server gives up a silent peer after the same time.
@Suite struct TCPKeepaliveFixtureTests {
    private static func fixture() throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/transport/keepalive.json")
        return try #require(try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
    }

    @Test func theValuesSharedWithRust() throws {
        let fixture = try Self.fixture()
        #expect(TCPKeepalive.idleSeconds == fixture["idleSeconds"] as? Int)
        #expect(TCPKeepalive.intervalSeconds == fixture["intervalSeconds"] as? Int)
        #expect(TCPKeepalive.probes == fixture["probes"] as? Int)
    }

    @Test func theConnectionsUseThem() throws {
        let tcp = try #require(NWParameters.deskMelt.defaultProtocolStack.transportProtocol as? NWProtocolTCP.Options)
        #expect(tcp.enableKeepalive)
        #expect(tcp.keepaliveIdle == TCPKeepalive.idleSeconds)
        #expect(tcp.keepaliveInterval == TCPKeepalive.intervalSeconds)
        #expect(tcp.keepaliveCount == TCPKeepalive.probes)
    }
}

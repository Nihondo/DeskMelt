import Foundation
import Network
import Testing
@testable import DMTransport

/// The cases of `Tests/Fixtures/transport/pairing.json` are run by `dm-core/tests/pairing.rs` too (P-pairing-link,
/// P-pairing-code, P-remote-address): both stacks read the same QR link, compare codes alike and accept the same addresses.
@Suite struct PairingFixtureTests {
    private static func fixture() throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/transport/pairing.json")
        let object = try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any]
        return try #require(object)
    }

    @Test func links() throws {
        for item in try #require(try Self.fixture()["links"] as? [[String: Any]]) {
            let name = item["name"] as? String ?? "?"
            let parsed = PairingLink(item["text"] as? String ?? "")
            guard let expected = item["link"] as? [String: Any] else {
                #expect(parsed == nil, "\(name): parsed \(String(describing: parsed))")
                continue
            }
            let link = try #require(parsed, "\(name): not parsed")
            #expect(link.host == expected["host"] as? String, "\(name)")
            #expect(Int(link.port) == expected["port"] as? Int, "\(name)")
            #expect(link.code == expected["code"] as? String, "\(name)")
            #expect(link.name == expected["name"] as? String, "\(name)")
            // What a server writes reads back as itself.
            #expect(link.url.flatMap { PairingLink($0.absoluteString) } == link, "\(name): round trip")
        }
    }

    @Test func codes() throws {
        for item in try #require(try Self.fixture()["codes"] as? [[String: Any]]) {
            let result = PairingCode.matches(item["candidate"] as? String ?? "", item["expected"] as? String ?? "")
            #expect(result == item["matches"] as? Bool, "\(item["name"] ?? "?")")
        }
    }

    @Test func addresses() throws {
        for item in try #require(try Self.fixture()["addresses"] as? [[String: Any]]) {
            let text = item["address"] as? String ?? ""
            let host: NWEndpoint.Host
            if let v4 = IPv4Address(text) { host = .ipv4(v4) } else { host = .ipv6(try #require(IPv6Address(text), "\(text)")) }
            let endpoint = NWEndpoint.hostPort(host: host, port: 47800)
            #expect(RemoteAddressPolicy.isAllowed(endpoint) == item["allowed"] as? Bool, "\(text) allowed")
            #expect(RemoteAddressPolicy.isLoopback(endpoint) == item["loopback"] as? Bool, "\(text) loopback")
        }
    }
}

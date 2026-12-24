import Foundation
import Testing
import DMTransport

/// The cases of `Tests/Fixtures/transport/tailscale-status.json` are run by `dm-core/tests/tailscale_status.rs` too
/// (P-tailscale-status): both servers read the own user, the own address and a peer's user alike.
@Suite struct TailscaleStatusFixtureTests {
    private static func fixture() throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/transport/tailscale-status.json")
        return try #require(try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
    }

    @Test func status() throws {
        for item in try #require(try Self.fixture()["status"] as? [[String: Any]]) {
            let json = try JSONSerialization.data(withJSONObject: try #require(item["json"]))
            let name = item["name"] as? String ?? "?"
            #expect(try TailscaleStatus.selfUserID(fromJSON: json) == (item["userID"] as? NSNumber)?.int64Value, "\(name)")
            #expect(try TailscaleStatus.selfAddress(fromJSON: json) == item["address"] as? String, "\(name)")
        }
    }

    @Test func whois() throws {
        for item in try #require(try Self.fixture()["whois"] as? [[String: Any]]) {
            let user = try TailscaleStatus.whoisUser(fromJSON: try JSONSerialization.data(withJSONObject: try #require(item["json"])))
            #expect(user.id == (item["id"] as? NSNumber)?.int64Value, "\(item["name"] ?? "?")")
            #expect(user.loginName == item["loginName"] as? String, "\(item["name"] ?? "?")")
        }
    }
}

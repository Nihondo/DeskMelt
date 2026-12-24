import DMFileTransfer
import Foundation
import Testing

/// `Tests/Fixtures/file-transfer/room.json` is read by `dm-core/tests/transfer_room.rs` too (P-transfer-room): every receiver
/// refuses an offer it has no room for by the same rule.
@Suite struct TransferRoomFixtureTests {
    private static func fixture() throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/file-transfer/room.json")
        return try #require(try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
    }

    private static func bytes(_ value: Any?) -> UInt64? {
        (value as? String).flatMap { UInt64($0) }
    }

    @Test func theCasesSharedWithRust() throws {
        let fixture = try Self.fixture()
        #expect(Self.bytes(fixture["marginBytes"]) == TransferRoom.margin)
        let cases = try #require(fixture["cases"] as? [[String: Any]])
        #expect(!cases.isEmpty)
        for entry in cases {
            let offered = try #require(Self.bytes(entry["bytes"]))
            let free = Self.bytes(entry["free"])
            let expected = try #require(entry["hasRoom"] as? Bool)
            #expect(TransferRoom.hasRoom(for: offered, free: free) == expected, "\(entry["name"] ?? "")")
        }
    }
}

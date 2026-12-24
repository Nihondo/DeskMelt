import Foundation
import Testing
import DMProtocol

/// The cases of `Tests/Fixtures/server/encoding-policy.json` are run by `dm-core/src/encoding_policy.rs` too
/// (P-encoding-policy): both servers give a stream the same frame rate and a thumbnail the same size limit.
@Suite struct EncodingPolicyTests {
    private static func fixture() throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/server/encoding-policy.json")
        return try #require(try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
    }

    @Test func theFrameRateCasesSharedWithRust() throws {
        let cases = try #require(try Self.fixture()["frameRate"] as? [[String: Any]])
        #expect(cases.count >= 8)
        for item in cases {
            let rate = EncodingPolicy.frameRate(requested: item["requested"] as? Int,
                                                serverMaximum: try #require(item["serverMaximum"] as? Int))
            #expect(rate == item["expected"] as? Int, "\(item["name"] ?? "?")")
        }
    }

    @Test func theThumbnailCasesSharedWithRust() throws {
        let cases = try #require(try Self.fixture()["thumbnailPixelSize"] as? [[String: Any]])
        #expect(cases.count >= 6)
        for item in cases {
            let size = EncodingPolicy.thumbnailPixelSize(try #require(item["requested"] as? Int))
            #expect(size == item["expected"] as? Int, "\(item["name"] ?? "?")")
        }
    }

    @Test func aRequestedProfileKeepsItsCodecButNotAHigherFrameRate() {
        let server = EncodingProfile(codec: .hevc, lowLatency: true, scale: .native, maxFrameRate: 30)
        let requested = EncodingProfile(codec: .h264, lowLatency: false, scale: .oneX, maxFrameRate: 60)
        let profile = EncodingPolicy.profile(requested: requested, server: server)
        #expect(profile == EncodingProfile(codec: .h264, lowLatency: false, scale: .oneX, maxFrameRate: 30))
        #expect(EncodingPolicy.profile(requested: nil, server: server) == server)
    }
}

import Foundation
import Testing
@testable import DMClient

/// The cases of `Tests/Fixtures/client/reconnect.json` (P-reconnect), run by `dm-client-core/src/reconnect.rs` too.
@Suite struct ReconnectPolicyTests {
    private static func step(_ value: Any?) -> ReconnectPolicy.Step? {
        guard let want = value as? [String: Any], let name = want["step"] as? String else { return nil }
        switch name {
        case "close": return .close
        case "fail": return .fail
        case "giveUp": return .giveUp
        default: return .retry(attempt: want["attempt"] as? Int ?? 0, delay: want["delay"] as? Double ?? -1)
        }
    }

    @Test func theCasesSharedWithRust() throws {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/client/reconnect.json")
        let fixture = try #require(try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
        #expect(fixture["delays"] as? [Double] == ReconnectPolicy.delays)
        #expect(fixture["maxAttempts"] as? Int == ReconnectPolicy.maxAttempts)
        #expect(fixture["attemptTimeout"] as? Double == ReconnectPolicy.attemptTimeout)
        #expect(fixture["reattachTimeout"] as? Double == ReconnectPolicy.reattachTimeout)
        for item in try #require(fixture["cases"] as? [[String: Any]]) {
            let got: ReconnectPolicy.Step?
            if let input = item["afterClose"] as? [String: Any] {
                got = ReconnectPolicy.afterClose(isDisconnecting: input["isDisconnecting"] as? Bool ?? false,
                                                 hasConnected: input["hasConnected"] as? Bool ?? false, attempt: input["attempt"] as? Int)
            } else {
                got = ReconnectPolicy.reconnectNow(attempt: (item["reconnectNow"] as? [String: Any])?["attempt"] as? Int)
            }
            #expect(got == Self.step(item["expected"]), "\(item["name"] ?? "?")")
        }
        var running: Int?
        for want in try #require(fixture["walk"] as? [[String: Any]]) {
            let got = ReconnectPolicy.afterClose(isDisconnecting: false, hasConnected: true, attempt: running)
            #expect(got == Self.step(want))
            if case .retry(let attempt, _) = got { running = attempt } else { running = nil }
        }
    }
}

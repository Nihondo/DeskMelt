import Foundation
import Testing
@testable import DMTransport

/// The cases of `Tests/Fixtures/transport/one-time-pairing-code.json` are run by `dm-core/tests/one_time_pairing_code.rs`
/// too (P-one-time-pairing-code): both servers let a six-digit code in, renew it and lock it alike.
@Suite struct OneTimePairingCodeFixtureTests {
    private static func fixture() throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/transport/one-time-pairing-code.json")
        let object = try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any]
        return try #require(object)
    }

    @Test func limits() throws {
        let limits = try #require(try Self.fixture()["limits"] as? [String: Any])
        #expect(OneTimePairingCode.lifetime == limits["lifetime"] as? Double)
        #expect(OneTimePairingCode.grace == limits["grace"] as? Double)
        #expect(OneTimePairingCode.maxFailures == limits["maxFailures"] as? Int)
        #expect(OneTimePairingCode.maxOpen == limits["maxOpen"] as? Double)
    }

    @Test func shortCodes() throws {
        for item in try #require(try Self.fixture()["shortCodes"] as? [[String: Any]]) {
            let candidate = item["candidate"] as? String ?? ""
            #expect(OneTimePairingCode.isShortCode(candidate) == item["isShort"] as? Bool, "\(candidate)")
        }
    }

    @Test func fromRandom() throws {
        for item in try #require(try Self.fixture()["fromRandom"] as? [[String: Any]]) {
            let value = try #require((item["value"] as? NSNumber)?.uint32Value)
            #expect(OneTimePairingCode.fromRandom(value) == item["code"] as? String, "\(value)")
        }
    }

    @Test func scenarios() throws {
        for scenario in try #require(try Self.fixture()["scenarios"] as? [[String: Any]]) {
            let name = scenario["name"] as? String ?? "?"
            var shown = OneTimePairingCode(
                code: try #require(scenario["code"] as? String), now: try #require(scenario["openedAt"] as? Double))
            for step in try #require(scenario["steps"] as? [[String: Any]]) {
                let now = try #require(step["at"] as? Double)
                if let candidate = step["check"] as? String {
                    let outcome = shown.check(candidate, now: now)
                    #expect(outcome.rawValue == step["outcome"] as? String, "\(name): check \(candidate) at \(now)")
                } else if let code = step["renew"] as? String {
                    let renewed = shown.renewIfDue(now: now) { code }
                    #expect(renewed == step["renewed"] as? Bool, "\(name): renew at \(now)")
                } else if let remaining = step["remaining"] as? Double {
                    #expect(shown.remaining(now: now) == remaining, "\(name): remaining at \(now)")
                } else if let tooLong = step["openTooLong"] as? Bool {
                    #expect(shown.isOpenTooLong(now: now) == tooLong, "\(name): open too long at \(now)")
                } else {
                    Issue.record("\(name): unknown step \(step)")
                }
            }
        }
    }

    @Test func generatesSixDigits() {
        let code = OneTimePairingCode.generate()
        #expect(code.count == 6 && OneTimePairingCode.isShortCode(code))
    }
}

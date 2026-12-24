import Foundation
import Testing
@testable import DMVideo

/// The scenarios of `Tests/Fixtures/client/decode-recovery.json` are run by `dm-client-core/src/decode_recovery.rs` too
/// (P-decode-recovery): every client starts its decoder over and asks for key frames alike.
@Suite struct StreamRecoveryFixtureTests {
    @Test func theScenariosSharedWithRust() throws {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/client/decode-recovery.json")
        let object = try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any]
        let scenarios = try #require(object?["scenarios"] as? [[String: Any]])
        #expect(scenarios.count >= 8)
        let ms: (Any?) -> UInt64 = { UInt64(($0 as? Int) ?? 0) * 1_000_000 }
        for scenario in scenarios {
            let name = scenario["name"] as? String ?? "?"
            let ops = try #require(scenario["ops"] as? [[String: Any]])
            let expected = try #require(scenario["expected"] as? [Any])
            #expect(ops.count == expected.count, "\(name): one expectation per op")
            var recovery = StreamRecovery()
            for (index, (op, want)) in zip(ops, expected).enumerated() {
                let place = "\(name) #\(index)"
                if let packet = op["packet"] as? [Any] {
                    let decision = recovery.packet(frameSequence: UInt32((packet[0] as? NSNumber)?.uint32Value ?? 0),
                                                   isKeyFrame: packet[1] as? Bool ?? false, now: ms(packet[2]))
                    let want = try #require(want as? [String: Any], "\(place)")
                    #expect(decision.resetsDecoder == want["resetsDecoder"] as? Bool, "\(place) reset")
                    #expect(decision.decodes == want["decodes"] as? Bool, "\(place) decodes")
                    #expect(decision.requestsKeyFrame == want["requestsKeyFrame"] as? String, "\(place) request")
                } else if op["decodedKeyFrame"] != nil {
                    recovery.decodedKeyFrame()
                } else if let time = op["unreadable"] {
                    #expect(recovery.unreadable(now: ms(time)) == (want as? [String: Any])?["requestsKeyFrame"] as? String, "\(place)")
                } else if let time = op["decodingFailed"] {
                    #expect(recovery.decodingFailed(now: ms(time)) == (want as? [String: Any])?["requestsKeyFrame"] as? String, "\(place)")
                } else if op["rebind"] != nil {
                    recovery.rebind()
                } else {
                    Issue.record("\(place): unknown op \(op.keys.sorted())")
                }
            }
        }
    }
}

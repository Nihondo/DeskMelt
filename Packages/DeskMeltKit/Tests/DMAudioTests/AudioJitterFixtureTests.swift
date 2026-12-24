import Foundation
import Testing
@testable import DMAudio

/// The scenarios of `Tests/Fixtures/client/audio-jitter.json` are run by `dm-client-core/src/jitter.rs` too
/// (P-audio-jitter): the Mac, the iPad, Windows and Android queue a server's sound alike.
@Suite struct AudioJitterFixtureTests {
    @Test func theScenariosSharedWithRust() throws {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/client/audio-jitter.json")
        let object = try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any]
        let scenarios = try #require(object?["scenarios"] as? [[String: Any]])
        #expect(scenarios.count >= 4)
        for scenario in scenarios {
            let name = scenario["name"] as? String ?? "?"
            let ops = try #require(scenario["ops"] as? [[String: Any]])
            let expected = try #require(scenario["expected"] as? [[String: Any]])
            #expect(ops.count == expected.count, "\(name): one expectation per op")
            var policy = AudioJitterPolicy()
            for (index, (op, want)) in zip(ops, expected).enumerated() {
                var decision: String?
                if let values = op["decide"] as? [Double] {
                    switch policy.decide(queuedSeconds: values[0], packetSeconds: values[1], sincePrevious: values[2]) {
                    case .schedule: decision = "schedule"
                    case .scheduleAndStart: decision = "scheduleAndStart"
                    case .drop: decision = "drop"
                    }
                } else if op["underrun"] != nil {
                    policy.underrun()
                } else if op["reset"] != nil {
                    policy.reset()
                } else {
                    Issue.record("\(name) #\(index): unknown op \(op.keys.sorted())")
                }
                let place = "\(name) #\(index)"
                #expect(decision == want["decision"] as? String, "\(place)")
                #expect(abs((policy.margin ?? -1) - ((want["margin"] as? Double) ?? -1)) < 1e-9, "\(place) margin")
                #expect(policy.isPlaying == want["isPlaying"] as? Bool, "\(place) playing")
                #expect(policy.droppedPackets == want["dropped"] as? Int, "\(place) dropped")
                #expect(policy.underruns == want["underruns"] as? Int, "\(place) underruns")
            }
        }
    }
}

import CoreGraphics
import Foundation
import Testing
@testable import DMClient

/// The scenarios of `Tests/Fixtures/client/size-ledger.json` (P-size-ledger), run by `dm-client-core/src/size_ledger.rs`
/// too: the iPad and Android ask for and give back a remote window's size the same way.
@Suite("RemoteSizeLedger")
struct RemoteSizeLedgerTests {
    private static func size(_ value: Any?) -> CGSize? {
        (value as? [Double]).map { CGSize(width: $0[0], height: $0[1]) }
    }

    @Test func theScenariosSharedWithRust() throws {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/client/size-ledger.json")
        let fixture = try #require(try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
        let scenarios = try #require(fixture["scenarios"] as? [[String: Any]])
        #expect(scenarios.count == 18)
        let start = ContinuousClock.now
        for scenario in scenarios {
            let name = scenario["name"] as? String ?? "?"
            var ledger = RemoteSizeLedger(initial: try #require(Self.size(scenario["initial"])))
            for (index, op) in try #require(scenario["ops"] as? [[String: Any]]).enumerated() {
                let now = start + .milliseconds(op["at"] as? Int ?? 0)
                let place = "\(name) #\(index)"
                if let stage = Self.size(op["request"]) {
                    #expect(ledger.request(fitting: stage, now: now) == Self.size(op["expected"]), "\(place)")
                } else if let reported = Self.size(op["remote"]) {
                    ledger.remoteChanged(to: reported, now: now)
                } else if op["reconnected"] != nil {
                    ledger.reconnected()
                } else if op["restore"] != nil {
                    #expect(ledger.restore(now: now) == Self.size(op["expected"]), "\(place)")
                } else {
                    #expect(ledger.original == Self.size(op["original"]), "\(place)")
                }
            }
        }
    }
}

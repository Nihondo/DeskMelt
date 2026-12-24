import DMProtocol
import Foundation
import Testing
@testable import DMClient

/// The statistics lines of `Tests/Fixtures/client/overlay.json` (P-overlay) in English, whatever the machine's language: the Mac client is the reference,
/// `DM_UPDATE_FIXTURES=1` writes what it gives into the cases' `expected`, and `dm-client-core/src/overlay.rs` must give
/// the same.
@Suite struct OverlayFixtureTests {
    private static func stats(_ value: Any?) throws -> StreamStats {
        let s = try #require(value as? [String: Any])
        return StreamStats(framesPerSecond: s["framesPerSecond"] as? Double ?? 0, megabitsPerSecond: s["megabitsPerSecond"] as? Double ?? 0,
                           latencyMilliseconds: s["latencyMilliseconds"] as? Double, pixelWidth: s["pixelWidth"] as? Int ?? 0,
                           pixelHeight: s["pixelHeight"] as? Int ?? 0)
    }

    private static func audio(_ value: Any?) -> HostAudioPlayer.Stats? {
        guard let a = value as? [String: Any] else { return nil }
        return HostAudioPlayer.Stats(
            codec: AudioCodecKind(rawValue: a["codec"] as? String ?? "") ?? .opus, kilobitsPerSecond: a["kilobitsPerSecond"] as? Double ?? 0,
            bufferMilliseconds: a["bufferMilliseconds"] as? Double ?? 0, outputMilliseconds: a["outputMilliseconds"] as? Double ?? 0,
            serverMilliseconds: a["serverMilliseconds"] as? Double ?? 0, networkMilliseconds: a["networkMilliseconds"] as? Double,
            maxSendGapMilliseconds: a["maxSendGapMilliseconds"] as? Double ?? 0,
            maxArrivalGapMilliseconds: a["maxArrivalGapMilliseconds"] as? Double ?? 0,
            marginMilliseconds: a["marginMilliseconds"] as? Double ?? 0, droppedPackets: a["droppedPackets"] as? Int ?? 0,
            underruns: a["underruns"] as? Int ?? 0)
    }

    private static func decode<T: Decodable>(_ type: T.Type, _ value: Any?) throws -> T {
        try JSONDecoder().decode(T.self, from: JSONSerialization.data(withJSONObject: try #require(value)))
    }

    private static func lines(of item: [String: Any]) throws -> [OverlayContent.Line] {
        switch item["kind"] as? String {
        case "summary": return [OverlayContent.summaryLine(try stats(item["stats"]), language: "en")]
        case "client":
            return [OverlayContent.clientLine(try stats(item["stats"]), encoding: try decode(EncodingProfile.self, item["encoding"]),
                                              roundTripMilliseconds: item["roundTrip"] as? Double, language: "en")]
        case "server":
            let (server, network, diagnostics) = OverlayContent.serverLines(try decode(ServerStreamStats.self, item["serverStats"]), language: "en")
            return [server, network, diagnostics]
        default:
            return [OverlayContent.audioLine(try #require(audio(item["audio"])), previous: audio(item["previous"]), language: "en")]
        }
    }

    private static func severity(_ value: OverlayContent.Severity) -> String {
        switch value {
        case .normal: "normal"
        case .warning: "warning"
        case .critical: "critical"
        }
    }

    @Test func theLinesSharedWithRust() throws {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/client/overlay.json")
        var fixture = try #require(try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
        var cases = try #require(fixture["cases"] as? [[String: Any]])
        #expect(cases.count == 13)
        for index in cases.indices {
            let got = try Self.lines(of: cases[index]).map { ["label": $0.label, "text": $0.text, "severity": Self.severity($0.severity)] }
            if ProcessInfo.processInfo.environment["DM_UPDATE_FIXTURES"] == "1" {
                cases[index]["expected"] = got
            } else {
                #expect((cases[index]["expected"] as? [[String: String]]) == got, "case \(index)")
            }
        }
        if ProcessInfo.processInfo.environment["DM_UPDATE_FIXTURES"] == "1" {
            fixture["cases"] = cases
            let data = try JSONSerialization.data(withJSONObject: fixture, options: [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes])
            try (data + Data("\n".utf8)).write(to: url)
        }
    }
}

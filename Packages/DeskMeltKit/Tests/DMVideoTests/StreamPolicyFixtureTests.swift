import CoreGraphics
import DMProtocol
import Foundation
import Testing
@testable import DMVideo

/// A value of the fixture, or a thrown error (`#require` cannot be nested).
private struct MissingValue: Error { let what: String }
private func value<T>(_ any: Any?, _ what: String = "value") throws -> T {
    guard let found = any as? T else { throw MissingValue(what: what) }
    return found
}

/// The cases of `Tests/Fixtures/server/stream-policy.json` are run by `dm-core` (`flow.rs`, `scale.rs`, `video_limit.rs`)
/// too (P-bitrate, P-capture-scale, P-video-limit): the Mac and the Windows server adapt a stream the same way.
@Suite struct StreamPolicyFixtureTests {
    static func fixture() throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "Fixtures/server/stream-policy.json")
        return try #require(try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
    }

    private static func cases(_ key: String) throws -> [[String: Any]] {
        try #require(try fixture()[key] as? [[String: Any]])
    }

    private static func priority(_ raw: Any?) throws -> StreamPriority {
        try #require(StreamPriority(rawValue: (try value(raw) as String)))
    }

    @Test func recommendedBitRate() throws {
        for item in try Self.cases("recommendedBitRate") {
            let codec = try #require(VideoCodec(rawValue: (try value(item["codec"]) as String)))
            let rate = VideoEncoder.Configuration.recommendedBitRate(
                codec: codec, width: (try value(item["width"]) as Int), height: (try value(item["height"]) as Int),
                frameRate: (try value(item["frameRate"]) as Int))
            #expect(rate == item["expected"] as? Int, "\(item)")
        }
    }

    @Test func bitrateMaximum() throws {
        for item in try Self.cases("bitrateMaximum") {
            let maximum = BitrateController.maximum(recommended: (try value(item["recommended"]) as Int),
                                                    priority: try Self.priority(item["priority"]))
            #expect(maximum == item["expected"] as? Int, "\(item)")
        }
    }

    @Test func bitrateScenarios() throws {
        for scenario in try Self.cases("bitrate") {
            var controller = BitrateController(maximumBitRate: (try value(scenario["maximum"]) as Int))
            let steps = try #require(scenario["steps"] as? [[String: Any]])
            let expected = (try value(scenario["expected"]) as [Int])
            var rates: [Int] = []
            for step in steps {
                if let maximum = step["setMaximum"] as? Int {
                    controller.setMaximum(maximum)
                } else {
                    _ = controller.update(queueDelayMilliseconds: step["delay"] as? Double)
                }
                rates.append(controller.bitRate)
            }
            #expect(rates == expected, "\(scenario["name"] ?? "?")")
        }
    }

    /// `ackTrackerFrames`: frames with their sizes, refinements as no samples (W-23).
    /// `ackTrackerCongestion`: a path slower than the video (M-09); `ackTrackerIdle`: a large frame after a pause.
    @Test(arguments: ["ackTracker", "ackTrackerFrames", "ackTrackerCongestion", "ackTrackerIdle"]) func ackTracker(section: String) throws {
        let data = (try value(try Self.fixture()[section]) as [String: Any])
        let ops = try #require(data["ops"] as? [[String: Any]])
        let expected = try #require(data["expected"] as? [[String: Any]])
        var tracker = AckTracker()
        var results: [[String: Any]] = []
        for op in ops {
            if let send = op["send"] as? [Any] {
                let sequence = UInt32(try value(send[0]) as Int)
                let time = try value(send[1]) as Double
                if send.count > 2 {
                    tracker.didSend(sequence, at: time, bytes: try value(send[2]) as Int,
                                    isSample: send.count > 3 ? try value(send[3]) as Bool : true)
                } else {
                    tracker.didSend(sequence, at: time)
                }
            } else if let ack = op["ack"] as? [Double] {
                tracker.didAcknowledge(UInt32(ack[0]), at: ack[1])
            } else if let time = op["expire"] as? Double {
                tracker.expire(at: time)
            } else if let frameRate = op["check"] as? Int {
                results.append(["unacknowledged": tracker.unacknowledged, "baseRoundTrip": tracker.baseRoundTrip as Any,
                                "limit": tracker.limit(frameRate: frameRate),
                                "pathBitsPerSecond": tracker.pathBitsPerSecond as Any])
            } else if let time = op["takeDelay"] as? Double {
                results.append(["queueDelay": tracker.takeQueueDelay(at: time) as Any])
            } else {
                Issue.record("\(section): unknown op \(op.keys.sorted())")
            }
        }
        #expect(results.count == expected.count)
        for (result, want) in zip(results, expected) {
            for (key, value) in want {
                switch value {
                case let number as Double:
                    let got = try #require(result[key] as? Double ?? (result[key] as? Int).map(Double.init), "\(key)")
                    #expect(abs(got - number) < 1e-9, "\(key): \(got) != \(number)")
                case is NSNull:
                    #expect((result[key] as Any?).flatMap { $0 as? Double } == nil, "\(key) should be nil")
                default:
                    #expect(result[key] as? Int == value as? Int, "\(key)")
                }
            }
        }
    }

    @Test func captureScaleScenarios() throws {
        for scenario in try Self.cases("captureScale") {
            let initial = (try value(scenario["init"]) as [String: Any])
            var controller = CaptureScaleController(limit: (try value(initial["limit"]) as Double),
                                                    priority: try Self.priority(initial["priority"]),
                                                    frameRate: (try value(initial["frameRate"]) as Int),
                                                    nativeScale: initial["nativeScale"] as? Double ?? 1)
            let steps = try #require(scenario["steps"] as? [[String: Any]])
            let expected = try #require(scenario["expected"] as? [[String: Any]])
            #expect(steps.count == expected.count, "one expectation per step")
            for (step, want) in zip(steps, expected) {
                let changed: Bool
                if let set = step["setLimit"] as? [Any] {
                    changed = controller.setLimit((try value(set[0]) as Double), priority: try Self.priority(set[1]))
                } else {
                    let update = (try value(step["update"]) as [Double])
                    changed = controller.update(averageEncodeMilliseconds: update[0], encodedFrames: Int(update[1]))
                }
                #expect(controller.scale == want["scale"] as? Double, "\(scenario["name"] ?? "?"): \(step)")
                #expect(changed == want["changed"] as? Bool, "\(scenario["name"] ?? "?"): \(step)")
            }
        }
    }

    @Test func videoLimit() throws {
        let data = (try value(try Self.fixture()["videoLimit"]) as [String: Any])
        for item in try #require(data["valid"] as? [[String: Any]]) {
            let limit = VideoSizeLimit(width: item["width"] as? Int, height: item["height"] as? Int)
            #expect((limit != nil) == (item["expected"] as? Bool), "\(item)")
        }
        for item in try #require(data["limitedFactor"] as? [[String: Any]]) {
            let size = (try value(item["limit"]) as [Int]), points = (try value(item["size"]) as [Double])
            let limit = try #require(VideoSizeLimit(width: size[0], height: size[1]))
            let factor = limit.limitedFactor((try value(item["factor"]) as Double), forPointSize: CGSize(width: points[0], height: points[1]))
            #expect(abs(Double(factor) - ((try value(item["expected"]) as Double))) < 1e-12, "\(item)")
        }
    }
}

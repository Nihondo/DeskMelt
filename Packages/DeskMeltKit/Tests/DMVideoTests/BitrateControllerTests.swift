import DMProtocol
import Testing
@testable import DMVideo

@Suite struct BitrateControllerTests {
    @Test func dropsOnQueueingAndRecoversSlowly() {
        var controller = BitrateController(maximumBitRate: 10_000_000)
        let dropped = controller.update(queueDelayMilliseconds: 80)
        #expect(dropped)
        #expect(controller.bitRate == 7_000_000)
        _ = controller.update(queueDelayMilliseconds: 80)
        #expect(controller.bitRate == 4_900_000)
        // Three clear seconds before each step up.
        let first = controller.update(queueDelayMilliseconds: 2)
        let second = controller.update(queueDelayMilliseconds: 2)
        let third = controller.update(queueDelayMilliseconds: 2)
        #expect([first, second, third] == [false, false, true])
        #expect(controller.bitRate == 5_635_000)
        // In between neither counts nor undoes the clear seconds before it (W-23).
        let steps = [2.0, 20, 2, 2].map { controller.update(queueDelayMilliseconds: $0) }
        #expect(steps == [false, false, false, true])
        #expect(controller.bitRate == 6_480_249)
    }

    @Test func lowQualityHalvesTheCeiling() {
        #expect(BitrateController.maximum(recommended: 20_000_000, priority: .lowQuality) == 10_000_000)
        #expect(BitrateController.maximum(recommended: 20_000_000, priority: .smoothness) == 20_000_000)
        #expect(BitrateController.maximum(recommended: 20_000_000, priority: .sharpness) == 20_000_000)
        #expect(BitrateController.maximum(recommended: 1_500_000, priority: .lowQuality) == BitrateController.minimumBitRate)
    }

    @Test func staysWithinBounds() {
        var controller = BitrateController(maximumBitRate: 2_000_000)
        for _ in 0..<10 { _ = controller.update(queueDelayMilliseconds: 500) }
        #expect(controller.bitRate == BitrateController.floorBitRate)
        for _ in 0..<60 { _ = controller.update(queueDelayMilliseconds: 0) }
        #expect(controller.bitRate == 2_000_000)
        controller.setMaximum(1_500_000)
        #expect(controller.bitRate == 1_500_000)
        let unchanged = controller.update(queueDelayMilliseconds: nil)
        #expect(!unchanged)
    }
}

@Suite struct AckTrackerTests {
    @Test func measuresQueueingAboveTheBaseRoundTrip() {
        var tracker = AckTracker()
        tracker.didSend(1, at: 0.000)
        tracker.didSend(2, at: 0.016)
        #expect(tracker.unacknowledged == 2)
        tracker.didAcknowledge(1, at: 0.025)   // 25 ms: the base
        tracker.didAcknowledge(2, at: 0.081)   // 65 ms: 40 ms of queueing
        #expect(tracker.unacknowledged == 0)
        #expect(tracker.baseRoundTrip == 0.025)
        #expect(tracker.takeQueueDelay(at: 0.081) == 0)  // the smallest of 0 and 40
        tracker.didSend(3, at: 0.100)
        tracker.didAcknowledge(3, at: 0.165)   // 65 ms again, alone in its interval
        let delay = tracker.takeQueueDelay(at: 0.165) ?? -1
        #expect(abs(delay - 40) < 0.001)
        #expect(tracker.takeQueueDelay(at: 0.165) == nil)
    }

    @Test func limitCoversTheRoundTrip() {
        var tracker = AckTracker()
        #expect(tracker.limit(frameRate: 60) == 5)          // no measurement yet: 50 ms
        tracker.didSend(1, at: 0)
        tracker.didAcknowledge(1, at: 0.1)                  // 100 ms
        #expect(tracker.limit(frameRate: 60) == 8)
        tracker.didSend(2, at: 1)
        tracker.didAcknowledge(2, at: 1.01)                 // 10 ms becomes the base
        #expect(tracker.limit(frameRate: 60) == 4)
    }

    @Test func forgetsSkippedAndLostFrames() {
        var tracker = AckTracker()
        for sequence in 1...5 { tracker.didSend(UInt32(sequence), at: Double(sequence) * 0.016) }
        tracker.didAcknowledge(3, at: 0.1)                  // 1 and 2 were dropped by the client
        #expect(tracker.unacknowledged == 2)
        tracker.expire(at: 1.2)                             // 4 and 5 never acknowledged
        #expect(tracker.unacknowledged == 0)
    }

    /// M-09: on a path slower than the video, acknowledgements come late but keep coming; the frames stay in the window.
    @Test func keepsLateFramesWhileAcknowledgementsKeepComing() {
        var tracker = AckTracker()
        tracker.didSend(1, at: 0)
        tracker.didAcknowledge(1, at: 0.01)                 // base 10 ms
        tracker.didSend(2, at: 0.05)
        tracker.didSend(3, at: 0.10)
        tracker.didAcknowledge(2, at: 1.5)                  // late
        tracker.expire(at: 1.6)                             // 3 is 1.5 s old, but an acknowledgement came 0.1 s ago
        #expect(tracker.unacknowledged == 1)
        let late = tracker.didAcknowledge(3, at: 2.4) ?? -1  // still a sample: 2.3 s above the base
        #expect(abs(late - 2290) < 0.001)
        tracker.didSend(4, at: 2.5)
        tracker.expire(at: 3.3)                             // 4 is younger than a second
        #expect(tracker.unacknowledged == 1)
        tracker.expire(at: 3.5)                             // nothing for 1.1 s: 4 counts as lost
        #expect(tracker.unacknowledged == 0)
    }

    /// M-09: an interval without an acknowledgement takes the oldest frame on its way as a lower bound, when it waited
    /// longer than congestion; its own time on the path and refinements do not count.
    @Test func anIntervalWithoutSamplesTakesTheOldestFrameOnItsWay() {
        var tracker = AckTracker()
        tracker.didSend(1, at: 0, bytes: 1_000)
        tracker.didAcknowledge(1, at: 0.004)                // base 4 ms
        tracker.didSend(2, at: 1, bytes: 100_000)
        tracker.didAcknowledge(2, at: 1.104)                // 100 KB in 100 ms: 8 Mbps
        _ = tracker.takeQueueDelay(at: 1.104)
        tracker.didSend(3, at: 2, bytes: 100_000, isSample: false)
        #expect(tracker.takeQueueDelay(at: 3) == nil)       // a refinement
        tracker.didAcknowledge(3, at: 3)
        tracker.didSend(4, at: 4, bytes: 100_000)
        #expect(tracker.takeQueueDelay(at: 4.13) == nil)    // 130 ms: 4 ms base, 100 ms its own, 26 ms waiting
        let delay = tracker.takeQueueDelay(at: 5) ?? -1     // 1 s: 896 ms waiting
        #expect(abs(delay - 896) < 0.001)
        tracker.didAcknowledge(4, at: 5.2)
        let sample = tracker.takeQueueDelay(at: 5.5) ?? -1  // a sample wins
        #expect(abs(sample - 1096) < 0.001)
    }
}

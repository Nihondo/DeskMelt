import Testing
@testable import DMAudio

@Suite struct AudioJitterPolicyTests {
    private let packet = 0.02

    /// Feeds packets that find `queued` seconds still queued; returns the decisions.
    private func feed(_ policy: inout AudioJitterPolicy, queued: Double, seconds: Double) -> [AudioJitterPolicy.Decision] {
        (0..<Int((seconds / packet).rounded())).map { _ in
            policy.decide(queuedSeconds: queued, packetSeconds: packet, sincePrevious: packet)
        }
    }

    @Test func waitsForTheMarginBeforeStarting() {
        var policy = AudioJitterPolicy()
        #expect(policy.decide(queuedSeconds: 0, packetSeconds: packet) == .schedule)
        #expect(!policy.isPlaying)
        #expect(policy.decide(queuedSeconds: 0.02, packetSeconds: packet) == .scheduleAndStart)
        #expect(policy.isPlaying)
        #expect(policy.decide(queuedSeconds: 0.02, packetSeconds: packet) == .schedule)
    }

    @Test func dropsDownToTheMarginWhenTooMuchIsQueued() {
        var policy = AudioJitterPolicy()
        _ = policy.decide(queuedSeconds: 0.02, packetSeconds: packet)
        #expect(policy.decide(queuedSeconds: 0.10, packetSeconds: packet) == .schedule)
        #expect(policy.decide(queuedSeconds: 0.12, packetSeconds: packet) == .drop)
        // Keeps dropping while playback drains the queue, until it is back to the margin.
        #expect(policy.decide(queuedSeconds: 0.08, packetSeconds: packet) == .drop)
        #expect(policy.decide(queuedSeconds: 0.02, packetSeconds: packet) == .schedule)
        #expect(policy.decide(queuedSeconds: 0.04, packetSeconds: packet) == .schedule)
        #expect(policy.droppedPackets == 2)
    }

    /// A packet more than needed, left over from a burst, is cut after a while instead of delaying the sound for good.
    @Test func trimsSoundThatStaysQueuedBeyondTheMargin() {
        var policy = AudioJitterPolicy()
        _ = policy.decide(queuedSeconds: 0.02, packetSeconds: packet)
        let decisions = feed(&policy, queued: 0.04, seconds: AudioJitterPolicy.trimWindow)
        #expect(decisions.filter { $0 == .drop }.count == 1)
        #expect(decisions.last == .drop)
        // At the margin nothing is cut.
        #expect(!feed(&policy, queued: 0.02, seconds: AudioJitterPolicy.trimWindow * 3).contains(.drop))
        #expect(policy.droppedPackets == 1)
    }

    @Test func growsTheMarginAfterAnUnderrunAndShrinksItWhenSteady() {
        var policy = AudioJitterPolicy()
        _ = policy.decide(queuedSeconds: 0.02, packetSeconds: packet)
        policy.underrun()
        #expect(policy.decide(queuedSeconds: 0, packetSeconds: packet, sincePrevious: 0.06) == .schedule)
        #expect(policy.underruns == 1)
        #expect(abs((policy.margin ?? 0) - 0.04) < 0.001)
        #expect(policy.decide(queuedSeconds: 0.02, packetSeconds: packet, sincePrevious: packet) == .schedule)
        #expect(policy.decide(queuedSeconds: 0.04, packetSeconds: packet, sincePrevious: packet) == .scheduleAndStart)
        _ = feed(&policy, queued: 0.04, seconds: AudioJitterPolicy.relaxSeconds)
        #expect(abs((policy.margin ?? 0) - packet) < 0.001)
    }

    /// Margins are counted in packets: 10 ms packets from a process tap keep 10 ms.
    @Test func theMarginFollowsThePacketDuration() {
        var policy = AudioJitterPolicy()
        #expect(policy.decide(queuedSeconds: 0, packetSeconds: 0.01) == .schedule)
        #expect(policy.margin == 0.01)
        #expect(policy.decide(queuedSeconds: 0.01, packetSeconds: 0.01) == .scheduleAndStart)
        policy.underrun()
        _ = policy.decide(queuedSeconds: 0, packetSeconds: 0.01, sincePrevious: 0.01)
        #expect(abs((policy.margin ?? 0) - 0.02) < 0.001)
    }

    @Test func aPauseInTheSoundIsNotAnUnderrun() {
        var policy = AudioJitterPolicy()
        _ = policy.decide(queuedSeconds: 0.02, packetSeconds: packet)
        policy.underrun()
        _ = policy.decide(queuedSeconds: 0, packetSeconds: packet, sincePrevious: 2)
        #expect(policy.underruns == 0)
        #expect(policy.margin == packet)
        // Running dry before playback started is not an underrun either.
        var idle = AudioJitterPolicy()
        idle.underrun()
        _ = idle.decide(queuedSeconds: 0, packetSeconds: packet, sincePrevious: packet)
        #expect(idle.underruns == 0)
    }

    @Test func resetKeepsTheMargin() {
        var policy = AudioJitterPolicy(margin: 0.06)
        _ = policy.decide(queuedSeconds: 0.06, packetSeconds: packet)
        policy.reset()
        #expect(!policy.isPlaying)
        #expect(policy.margin == 0.06)
    }
}

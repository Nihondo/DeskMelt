import DMClient
import Testing

@Suite struct RemoteMinimizeStateTests {
    @Test func staleReportsDoNotSwallowAnExplicitRestore() {
        var state = RemoteMinimizeState()
        #expect({ state.request(true, at: 0) }())
        state.receive(false, at: 0.2)
        #expect(state.remoteTarget == nil)
        #expect({ state.request(false, at: 0.3) }())
        // The acknowledgement for the older minimize must not undo the newer restore.
        state.receive(true, at: 0.65)
        #expect(state.remoteTarget == nil)
        state.receive(false, at: 0.95)
        #expect(state.remoteTarget == false)
        #expect(!{ state.request(false, at: 1) }())
    }

    @Test func oldReportsAreSuppressedUntilAcknowledgedOrTheEchoWindowExpires() {
        var state = RemoteMinimizeState()
        #expect({ state.request(true, at: 0) }())
        state.receive(false, at: 1.49)
        #expect(state.remoteTarget == nil)
        #expect(!{ state.request(true, at: 1.49) }())
        state.receive(false, at: 1.5)
        #expect(state.remoteTarget == false)
        #expect({ state.request(true, at: 1.6) }())
        state.receive(true, at: 1.7)
        #expect(state.remoteTarget == true)
        #expect(!{ state.request(true, at: 1.8) }())
    }

    @Test func queuedApplicationUsesTheLatestReportAndYieldsToUserRequests() {
        var state = RemoteMinimizeState()
        state.receive(true, at: 0)
        #expect(state.remoteTarget == true)
        state.receive(false, at: 0.01)
        #expect(state.remoteTarget == false)
        #expect({ state.request(true, at: 0.02) }())
        #expect(state.remoteTarget == nil)
    }

    @Test func reportsWith650msDelayDoNotEchoDuringRepeatedUserChanges() {
        var state = RemoteMinimizeState()
        for cycle in 0..<4 {
            let time = Double(cycle) * 1.2
            let target = cycle % 2 == 0
            #expect({ state.request(target, at: time) }())
            state.receive(!target, at: time + 0.3)
            #expect(state.remoteTarget == nil)
            state.receive(target, at: time + 0.65)
            #expect(state.remoteTarget == target)
            #expect(!{ state.request(target, at: time + 0.7) }())
        }
    }
}

import DMInput
import DMProtocol
import Foundation
import Testing
@testable import DMClient

/// A clock and a timer the test moves by hand, and the packets the channel sent.
private final class Bench: @unchecked Sendable {
    var time: UInt64 = 1_000_000_000
    var scheduled: [(delay: UInt64, block: @Sendable () -> Void)] = []
    var packets: [GamepadPacket] = []

    lazy var channel = GamepadChannel(now: { [unowned self] in time },
                                      schedule: { [unowned self] delay, block in scheduled.append((delay, block)) })

    func activate(generation: Int = 1) {
        channel.activate(generation: generation) { [unowned self] in packets.append($0) }
    }

    func output(streamID: UInt32 = 7, generation: Int = 1) -> GamepadOutput {
        GamepadOutput(channel: channel, streamID: streamID, generation: generation)
    }

    func fireTimers() {
        let blocks = scheduled
        scheduled = []
        blocks.forEach { $0.block() }
    }
}

private func stick(_ x: Float) -> GamepadState {
    GamepadState(leftStick: GamepadStick(x: x, y: 0))
}

@Suite struct GamepadChannelTests {
    @Test func nothingIsSentBeforeTheServerSaidItHasAPadOrAfterTheConnectionWent() {
        let bench = Bench()
        let output = bench.output()
        output.send(GamepadState(buttons: [.a]))
        output.detach()
        #expect(bench.packets.isEmpty)
        bench.activate()
        output.send(GamepadState(buttons: [.a]))
        #expect(bench.packets.count == 1)
        bench.channel.deactivate()
        output.send(GamepadState(buttons: [.b]))
        output.detach()
        #expect(bench.packets.count == 1)
    }

    @Test func anOutputOfAnEarlierConnectionSendsNothing() {
        let bench = Bench()
        bench.activate(generation: 1)
        let old = bench.output(generation: 1)
        old.send(GamepadState(buttons: [.a]))
        bench.activate(generation: 2)
        old.send(GamepadState(buttons: [.b]))
        old.detach()
        #expect(bench.packets.count == 1)
        // The new connection starts over: the first state is sent although it equals the last one of the old.
        bench.output(generation: 2).send(GamepadState(buttons: [.a]))
        #expect(bench.packets.count == 2)
        #expect(bench.packets[1].sequence == 0)
    }

    @Test func aStateIsSentAsItIsAndNotTwice() {
        let bench = Bench()
        bench.activate()
        let state = GamepadState(buttons: [.a, .dpadLeft], leftTrigger: 1, rightTrigger: 0.5,
                                 leftStick: GamepadStick(x: -1, y: 1), rightStick: GamepadStick(x: 0.25, y: 0))
        bench.output().send(state)
        bench.output().send(state)
        #expect(bench.packets.count == 1)
        let packet = bench.packets[0]
        #expect(packet.kind == .state)
        #expect(packet.streamID == 7)
        #expect(packet.sequence == 0)
        #expect(packet.sentAt == 0)
        #expect(packet.values == GamepadPacket.Values(state))
        #expect(packet.values.leftStickX == -32767)
        #expect(packet.values.leftTrigger == 65535)
    }

    @Test func buttonsGoAtOnceAndSticksAtMostOncePerInterval() {
        let bench = Bench()
        bench.activate()
        let output = bench.output()
        output.send(stick(0.1))
        // Within the interval: held back, one timer for the rest of it.
        bench.time += 1_000_000
        output.send(stick(0.2))
        bench.time += 1_000_000
        output.send(stick(0.3))
        #expect(bench.packets.count == 1)
        #expect(bench.scheduled.map(\.delay) == [3_000_000])
        // A button does not wait, and takes the latest stick with it.
        var pressed = stick(0.3)
        pressed.buttons = [.a]
        output.send(pressed)
        #expect(bench.packets.count == 2)
        #expect(bench.packets[1].values == GamepadPacket.Values(pressed))
        // The timer finds nothing left to send.
        bench.fireTimers()
        #expect(bench.packets.count == 2)
        // Held back again, and sent by the timer with the latest values.
        bench.time += 1_000_000
        var moved = pressed
        moved.leftStick.x = 0.5
        output.send(moved)
        moved.leftStick.x = 0.6
        output.send(moved)
        #expect(bench.packets.count == 2)
        bench.time += 3_000_000
        bench.fireTimers()
        #expect(bench.packets.count == 3)
        #expect(bench.packets[2].values == GamepadPacket.Values(moved))
        // After the interval a stick goes at once.
        bench.time += GamepadChannel.analogInterval
        moved.leftStick.x = 0.7
        output.send(moved)
        #expect(bench.packets.count == 4)
        #expect(bench.packets.map(\.sequence) == [0, 1, 2, 3])
    }

    @Test func aStickBackWhereTheServerHasItCancelsWhatWasHeldBack() {
        let bench = Bench()
        bench.activate()
        let output = bench.output()
        output.send(stick(0.1))
        output.send(stick(0.2))
        output.send(stick(0.1))
        bench.time += GamepadChannel.analogInterval
        bench.fireTimers()
        #expect(bench.packets.count == 1)
    }

    @Test func anEarlierTimerDoesNotSendAStickTooSoonAfterAButton() {
        let bench = Bench()
        bench.activate()
        let output = bench.output()
        output.send(stick(0.1))
        bench.time += 1_000_000
        output.send(stick(0.2)) // Timer due at 4 ms.
        bench.time += 1_000_000
        var pressed = stick(0.2)
        pressed.buttons = [.a]
        output.send(pressed) // Immediate; the next analog state is due at 6 ms.
        bench.time += 1_000_000
        pressed.leftStick.x = 0.3
        output.send(pressed)
        bench.time += 1_000_000
        bench.fireTimers()
        #expect(bench.packets.count == 2)
        #expect(bench.scheduled.map(\.delay) == [2_000_000])
        bench.time += 2_000_000
        bench.fireTimers()
        #expect(bench.packets.count == 3)
        #expect(bench.packets.last?.values == GamepadPacket.Values(pressed))
    }

    @Test func lettingGoAfterRapidChangesAlwaysReachesTheServer() {
        let bench = Bench()
        bench.activate()
        let output = bench.output()
        var seed: UInt64 = 0xD35C_0019
        for _ in 0..<100 {
            for _ in 0..<100 {
                seed = seed &* 6_364_136_223_846_793_005 &+ 1
                bench.time += (seed >> 32) % 6_000_000
                let axis = Float(Int((seed >> 16) % 201) - 100) / 100
                output.send(GamepadState(buttons: seed & (1 << 44) == 0 ? [.a] : [],
                                         leftStick: GamepadStick(x: axis, y: -axis)))
                if seed & 7 == 0 { bench.fireTimers() }
            }
            output.send(.neutral)
            bench.time += GamepadChannel.analogInterval
            bench.fireTimers()
            #expect(bench.packets.last?.values == .neutral)
            // An older timer must not put a held direction back after the release.
            bench.time += GamepadChannel.analogInterval
            bench.fireTimers()
            #expect(bench.packets.last?.values == .neutral)
        }
        #expect(bench.packets.map(\.sequence) == (0..<bench.packets.count).map { UInt32($0) })
    }

    @Test func detachingTellsTheServerOnceAndOnlyForTheWindowThePadWentTo() {
        let bench = Bench()
        bench.activate()
        let output = bench.output(streamID: 7)
        bench.output(streamID: 8).detach()
        #expect(bench.packets.isEmpty)
        output.send(GamepadState(buttons: [.a]))
        output.send(GamepadState(buttons: [.a], leftStick: GamepadStick(x: 0.5, y: 0)))
        bench.output(streamID: 8).detach()
        #expect(bench.packets.count == 1)
        output.detach()
        output.detach()
        #expect(bench.packets.count == 2)
        #expect(bench.packets[1].kind == .detach)
        #expect(bench.packets[1].streamID == 7)
        #expect(bench.packets[1].values == .neutral)
        // What was held back went with the detach.
        bench.fireTimers()
        #expect(bench.packets.count == 2)
        // The same state again is news after a detach.
        output.send(GamepadState(buttons: [.a]))
        #expect(bench.packets.count == 3)
    }

    @Test func anotherWindowGetsThePadAtOnce() {
        let bench = Bench()
        bench.activate()
        bench.output(streamID: 7).send(stick(0.5))
        bench.output(streamID: 8).send(stick(0.5))
        #expect(bench.packets.map(\.streamID) == [7, 8])
    }

    @Test func theTimeSentIsInTheServersClockOnceItIsKnown() {
        let bench = Bench()
        bench.activate()
        bench.output().send(GamepadState(buttons: [.a]))
        bench.channel.setClockOffset(-400_000_000)
        bench.output().send(GamepadState(buttons: [.b]))
        bench.channel.setClockOffset(-2_000_000_000)
        bench.output().send(GamepadState(buttons: [.x]))
        #expect(bench.packets.map(\.sentAt) == [0, 600_000_000, 0])
    }

    @Test func outputsAreEqualWhenTheyReachTheSameWindowOverTheSameConnection() {
        let bench = Bench()
        #expect(bench.output() == bench.output())
        #expect(bench.output(streamID: 8) != bench.output())
        #expect(bench.output(generation: 2) != bench.output())
        #expect(GamepadOutput(channel: GamepadChannel(), streamID: 7, generation: 1) != bench.output())
    }
}

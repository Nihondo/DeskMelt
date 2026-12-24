@testable import DMGamepad
import DMInput
@preconcurrency import GameController
import Testing

@Suite struct GamepadStateConversionTests {
    @Test func anExtendedGamepadIsRead() throws {
        let controller = GCController.withExtendedGamepad()
        let gamepad = try #require(controller.extendedGamepad)
        #expect(GamepadState(gamepad) == .neutral)
        gamepad.buttonA.setValue(1)
        gamepad.rightShoulder.setValue(1)
        gamepad.dpad.setValueForXAxis(0, yAxis: 1)
        gamepad.leftTrigger.setValue(0.5)
        gamepad.leftThumbstick.xAxis.setValue(-1)
        gamepad.rightThumbstick.yAxis.setValue(0.25)
        let state = GamepadState(gamepad)
        #expect(state.buttons.contains(.a))
        #expect(state.buttons.contains(.rightShoulder))
        #expect(state.buttons.contains(.dpadUp))
        #expect(!state.buttons.contains(.b))
        #expect(state.leftTrigger == 0.5)
        #expect(state.leftStick.x == -1)
        #expect(state.rightStick.y == 0.25)
    }
}

@MainActor @Suite struct GamepadMonitorTests {
    @Test func aDisconnectedControllersQueuedCallbackCannotRestoreItsStick() throws {
        final class Log: @unchecked Sendable { var states: [GamepadState] = [] }
        let monitor = GamepadMonitor()
        let controller = GCController.withExtendedGamepad()
        let pad = try #require(controller.extendedGamepad)
        pad.leftThumbstick.xAxis.setValue(0.8)
        let log = Log()
        monitor.setDirectSink { log.states.append($0) }
        monitor.attach(controller)
        let oldCallback = try #require(pad.valueChangedHandler)
        monitor.detach(controller)
        #expect(pad.valueChangedHandler == nil)
        #expect(monitor.state == .neutral)
        let count = log.states.count
        oldCallback(pad, pad.leftThumbstick.xAxis)
        #expect(log.states.count == count)
        #expect(log.states.last == .neutral)
        // Reattaching the very same controller object must not validate its previous registration's callback.
        pad.leftThumbstick.xAxis.setValue(0)
        monitor.attach(controller)
        let newCallback = try #require(pad.valueChangedHandler)
        pad.valueChangedHandler = nil
        pad.leftThumbstick.xAxis.setValue(0.8)
        oldCallback(pad, pad.leftThumbstick.xAxis)
        #expect(log.states.last == .neutral)
        #expect(monitor.state == .neutral)
        newCallback(pad, pad.leftThumbstick.xAxis)
        #expect(log.states.last?.leftStick.x == 0.8)
        monitor.detach(controller)
    }

    @Test func disablingTheSenderReleasesKeysAndBlocksHiddenInputAndProfileChanges() {
        let sender = GamepadKeySender(monitor: GamepadMonitor())
        var sent: [InputEvent] = []
        sender.send = { sent.append($0) }
        sender.update(GamepadState(buttons: [.a]))
        sender.isEnabled = false
        #expect(sent == [.key(keyCode: 0x06, isDown: true, isRepeat: false, modifiers: 0),
                         .key(keyCode: 0x06, isDown: false, isRepeat: false, modifiers: 0)])
        sent = []
        sender.update(GamepadState(buttons: [.b]))
        sender.setProfile(.novelGame)
        #expect(sent.isEmpty)
        sender.isEnabled = true
        #expect(sent.isEmpty)
        sender.update(GamepadState(buttons: [.a]))
        #expect(sent == [.key(keyCode: KeyPaletteSpecialKey.returnKey.keyCode, isDown: true, isRepeat: false, modifiers: 0)])
    }

    @Test func disablingDirectOutputDetachesAndReenablingDoesNotSendAMappedKey() {
        final class Log: @unchecked Sendable { var entries: [String] = [] }
        struct Output: GamepadDirectOutput {
            let log: Log
            func send(_ state: GamepadState) { log.entries.append("state \(state.buttons.rawValue)") }
            func detach() { log.entries.append("detach") }
            static func == (lhs: Output, rhs: Output) -> Bool { lhs.log === rhs.log }
        }
        let monitor = GamepadMonitor()
        let sender = GamepadKeySender(monitor: monitor)
        let log = Log()
        let output = Output(log: log)
        var keys: [InputEvent] = []
        sender.send = { keys.append($0) }
        monitor.onChange = { sender.update($0) }
        monitor.setVirtualPadShown(true)
        sender.setDirectOutput(output)
        monitor.setVirtualState(GamepadState(buttons: [.a]))
        sender.isEnabled = false
        #expect(log.entries == ["state 0", "state 1", "detach"])
        monitor.setVirtualState(GamepadState(buttons: [.b]))
        sender.setDirectOutput(output)
        sender.setProfile(.novelGame)
        #expect(log.entries.count == 3)
        #expect(keys.isEmpty)
        sender.isEnabled = true
        sender.setDirectOutput(output)
        sender.update(monitor.state)
        #expect(log.entries.last == "state 2")
        #expect(keys.isEmpty)
    }

    @Test func theOnScreenPadIsPublishedAndSuspendingLetsGo() {
        let monitor = GamepadMonitor()
        var states: [GamepadState] = []
        monitor.onChange = { states.append($0) }
        monitor.setVirtualState(GamepadState(buttons: [.a]))
        monitor.setVirtualState(GamepadState(buttons: [.a]))
        monitor.suspend()
        monitor.setVirtualState(GamepadState(buttons: [.b]))
        #expect(states == [GamepadState(buttons: [.a]), .neutral])
        monitor.resume()
        #expect(states.last == GamepadState(buttons: [.b]))
    }

    @Test func theDirectSinkGetsEveryStateAndIsToldWhenAPadAppears() {
        final class Log: @unchecked Sendable { var states: [GamepadState] = [] }
        let log = Log()
        let monitor = GamepadMonitor()
        // No pad yet: nothing to announce.
        monitor.setDirectSink { log.states.append($0) }
        #expect(log.states.isEmpty)
        // The on-screen pad appearing is announced with the state as it is, so that the server can plug its pad in.
        monitor.setVirtualPadShown(true)
        #expect(log.states == [.neutral])
        monitor.setVirtualState(GamepadState(buttons: [.a]))
        monitor.setVirtualState(GamepadState(buttons: [.a]))
        monitor.suspend()
        #expect(log.states == [.neutral, GamepadState(buttons: [.a]), .neutral])
        // A sink set while a pad is there gets the current state at once; a removed one gets nothing more.
        monitor.resume()
        log.states = []
        monitor.setDirectSink { log.states.append($0) }
        #expect(log.states == [GamepadState(buttons: [.a])])
        monitor.setDirectSink(nil)
        monitor.setVirtualState(.neutral)
        #expect(log.states == [GamepadState(buttons: [.a])])
        #expect(monitor.state == .neutral)
    }

    @Test func aDirectOutputGetsThePadInsteadOfKeys() {
        final class Log: @unchecked Sendable { var entries: [String] = [] }
        struct Output: GamepadDirectOutput {
            let name: String
            let log: Log
            func send(_ state: GamepadState) { log.entries.append("\(name) \(state.buttons.rawValue)") }
            func detach() { log.entries.append("\(name) detach") }
            static func == (lhs: Output, rhs: Output) -> Bool { lhs.name == rhs.name }
        }
        let log = Log()
        let monitor = GamepadMonitor()
        let sender = GamepadKeySender(monitor: monitor)
        var sent: [InputEvent] = []
        sender.send = { sent.append($0) }
        monitor.onChange = { sender.update($0) }
        monitor.setVirtualPadShown(true)
        monitor.setVirtualState(GamepadState(buttons: [.a]))
        #expect(sent == [.key(keyCode: 0x06, isDown: true, isRepeat: false, modifiers: 0)])
        sent = []
        // As a pad: the key is let go, and the output gets the pad as it is and every change after.
        sender.setDirectOutput(Output(name: "one", log: log))
        #expect(sent == [.key(keyCode: 0x06, isDown: false, isRepeat: false, modifiers: 0)])
        #expect(sender.isDirect)
        #expect(log.entries == ["one 1"])
        sent = []
        monitor.setVirtualState(GamepadState(buttons: [.a, .b]))
        sender.setProfile(.novelGame)
        #expect(sent.isEmpty)
        #expect(log.entries == ["one 1", "one 3"])
        // The same output again changes nothing; another one takes over after the first was told.
        sender.setDirectOutput(Output(name: "one", log: log))
        #expect(log.entries == ["one 1", "one 3"])
        sender.setDirectOutput(Output(name: "two", log: log))
        #expect(log.entries == ["one 1", "one 3", "one detach", "two 3"])
        // Keys again: nothing more reaches the output, and the controls still held are pressed with the next change.
        sender.setDirectOutput(Output?.none)
        #expect(!sender.isDirect)
        #expect(log.entries.last == "two detach")
        #expect(sent.isEmpty)
        monitor.setVirtualState(GamepadState(buttons: [.a]))
        #expect(log.entries.count == 5)
        #expect(sent == [.key(keyCode: KeyPaletteSpecialKey.returnKey.keyCode, isDown: true, isRepeat: false, modifiers: 0)])
    }

    @Test func theSenderSendsBoundKeysAndLetsGoWhenTheProfileChanges() {
        let sender = GamepadKeySender()
        var sent: [InputEvent] = []
        sender.send = { sent.append($0) }
        sender.update(GamepadState(buttons: [.a]))
        #expect(sent == [.key(keyCode: 0x06, isDown: true, isRepeat: false, modifiers: 0)])
        #expect(sender.isHolding)
        sent = []
        // The novel game profile binds A to Return: Z is let go first, then Return goes down for the A still held.
        sender.setProfile(.novelGame)
        #expect(sent == [.key(keyCode: 0x06, isDown: false, isRepeat: false, modifiers: 0),
                         .key(keyCode: KeyPaletteSpecialKey.returnKey.keyCode, isDown: true, isRepeat: false, modifiers: 0)])
        sent = []
        sender.releaseAll()
        #expect(sent == [.key(keyCode: KeyPaletteSpecialKey.returnKey.keyCode, isDown: false, isRepeat: false, modifiers: 0)])
        #expect(!sender.isHolding)
    }
}

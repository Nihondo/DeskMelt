import AppKit
import DMProtocol
import XCTest

@MainActor
final class SessionMonitorTests: XCTestCase {
    private let unlocked = RemoteSessionState(isScreenLocked: false, isOnConsole: true)
    private let locked = RemoteSessionState(isScreenLocked: true, isOnConsole: true)

    func testClientThatConnectedBetweenPollsReceivesUnlockedSnapshot() {
        let monitor = SessionMonitor(readState: { _ in self.unlocked })
        var clientState = locked // The hello sampled a brief lock between monitor polls.
        var changes: [RemoteSessionState] = []
        monitor.refresh(hasClients: true, send: { clientState = $0 }, onChange: { changes.append($0) })
        XCTAssertEqual(clientState, unlocked)
        XCTAssertTrue(changes.isEmpty, "An unchanged server state must not refresh its menu")
    }

    func testUnlockWithoutClientsIsResentOnceClientsArePresent() {
        var current = locked
        let monitor = SessionMonitor(readState: { _ in current })
        var sent: [RemoteSessionState] = []
        var changes: [RemoteSessionState] = []
        current = unlocked
        monitor.refresh(hasClients: false, send: { sent.append($0) }, onChange: { changes.append($0) })
        XCTAssertEqual(changes, [unlocked])
        XCTAssertTrue(sent.isEmpty)
        monitor.refresh(hasClients: true, send: { sent.append($0) }, onChange: { changes.append($0) })
        XCTAssertEqual(sent, [unlocked])
        XCTAssertEqual(changes, [unlocked])
    }

    func testSnapshotsPreserveLockedAndInactiveStates() {
        var current = unlocked
        let monitor = SessionMonitor(readState: { _ in current })
        var sent: [RemoteSessionState] = []
        let inactive = RemoteSessionState(isScreenLocked: false, isOnConsole: false)
        for sample in [locked, locked, inactive, unlocked] {
            current = sample
            monitor.refresh(hasClients: true, send: { sent.append($0) }, onChange: { _ in })
        }
        XCTAssertEqual(sent, [locked, locked, inactive, unlocked])
        XCTAssertEqual(monitor.state, unlocked)
    }

    func testSecureInputChangeAloneIsSentAndReported() {
        var current = unlocked
        let monitor = SessionMonitor(readState: { _ in current })
        var sent: [RemoteSessionState] = []
        var changes: [RemoteSessionState] = []
        let secure = RemoteSessionState(isScreenLocked: false, isOnConsole: true, isSecureInputActive: true)
        XCTAssertNotEqual(unlocked, secure, "Secure Input is part of the state, so a change in it alone is a change")
        for sample in [unlocked, secure, secure, unlocked] {
            current = sample
            monitor.refresh(hasClients: true, send: { sent.append($0) }, onChange: { changes.append($0) })
        }
        XCTAssertEqual(sent, [unlocked, secure, secure, unlocked])
        XCTAssertEqual(changes, [secure, unlocked], "Only real changes are reported")
    }

    func testTimerPollsDuringMenuTracking() {
        // Unhosted XCTest does not run NSApplication's event loop, which normally installs this common mode.
        CFRunLoopAddCommonMode(CFRunLoopGetMain(), CFRunLoopMode(RunLoop.Mode.eventTracking.rawValue as CFString))
        let monitor = SessionMonitor(readState: { _ in self.unlocked })
        var sent = false
        monitor.start(hasClients: { true }, send: { _ in sent = true }, onChange: { _ in })
        defer { monitor.stop() }
        let deadline = Date().addingTimeInterval(2)
        while !sent, Date() < deadline {
            RunLoop.main.run(mode: .eventTracking, before: deadline)
        }
        XCTAssertTrue(sent, "Menu tracking must not suspend lock state reconciliation")
    }
}

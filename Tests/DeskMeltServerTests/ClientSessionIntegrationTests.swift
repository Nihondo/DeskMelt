import DMProtocol
import DMTransport
import Foundation
import Network
import Synchronization
import XCTest

@MainActor
final class ClientSessionIntegrationTests: XCTestCase {
    func testLoopbackAuthenticationSessionSnapshotsPingAndWrongCode() async throws {
        // This snapshot belongs to the unhosted test process; it does not touch the running server or Keychain.
        let original = ServerSettings.current.withLock { $0 }
        defer { ServerSettings.current.withLock { $0 = original } }
        ServerSettings.current.withLock {
            $0.serverName = "Integration Test"
            $0.pairingCode = "ABCD-EFGH"
            $0.allowsFileTransfer = false
        }
        let config = ServerInstanceConfig(instanceName: "test-\(UUID().uuidString)", port: 0, serverID: UUID())
        let listener = try NWListener(using: .deskMelt, on: .any)
        let sessions = Mutex<[ClientSession]>([])
        // Only a session whose hello passed counts as a connected client (sleep prevention, the panel).
        let authenticated = Mutex<[UUID]>([])
        listener.newConnectionHandler = { connection in
            let session = ClientSession(connection: connection, config: config,
                                        onAuthenticated: { id in authenticated.withLock { $0.append(id) } }, onClose: { _ in })
            sessions.withLock { $0.append(session) }
            session.start()
        }
        let port = try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<UInt16, Error>) in
            listener.stateUpdateHandler = { state in
                switch state {
                case .ready: continuation.resume(returning: listener.port!.rawValue)
                case .failed(let error): continuation.resume(throwing: error)
                default: break
                }
            }
            listener.start(queue: DispatchQueue(label: "test.session.listener"))
        }
        defer {
            listener.cancel()
            sessions.withLock { $0.forEach { $0.cancel() } }
        }
        let pong = expectation(description: "authenticated client receives pong")
        let pipelined = expectation(description: "a ping sent right after the hello is answered, not refused")
        let reconciled = expectation(description: "session snapshots have passed through the connection queue")
        let heartbeatReconciled = expectation(description: "ping corrects a stale lock without the global monitor")
        let snapshots = Mutex<[RemoteSessionState]>([])
        // A game controller packet is ignored, before the hello too (protocol 19): the pong still comes.
        let pad = GamepadPacket(streamID: 1, sequence: 0, sentAt: 0, values: GamepadPacket.Values(buttons: 1))
        let capabilities = Mutex<[ServerCapability]?>(nil)
        let build = Mutex<ServerBuild?>(nil)
        let logsAnswered = expectation(description: "requestLogs gets logs, not a failure")
        let helloAcks = Mutex(0)
        let good = MessageConnection(host: "127.0.0.1", port: port)
        good.start { event in
            switch event {
            case .ready:
                good.send(.gamepad(pad))
                good.send(.control(.hello(Hello(appVersion: "test", deviceName: "test", pairingCode: "ABCD-EFGH"))))
                // Sent before the helloAck: kept while the tailnet check runs and answered after it (G-75 L1).
                good.send(.control(.ping(clientTime: 41)))
                // A second hello while the first is checked is ignored, as on the Windows server (review R5).
                good.send(.control(.hello(Hello(appVersion: "test", deviceName: "test", pairingCode: "ABCD-EFGH"))))
            case .message(.control(.helloAck(let ack))):
                helloAcks.withLock { $0 += 1 }
                capabilities.withLock { $0 = ack.capabilities }
                build.withLock { $0 = ack.serverBuild }
                // The pairing code is sent back only to a client that came in with the six digits (G-94).
                XCTAssertNil(ack.pairingCode)
                good.send(.gamepad(pad))
                if ack.serverID == config.serverID { good.send(.control(.ping(clientTime: 42))) }
            case .message(.control(.pong(let clientTime, _))):
                if clientTime == 41 { pipelined.fulfill() }
                if clientTime == 42 {
                    pong.fulfill()
                    good.send(.control(.requestLogs(requestID: 7, query: LogQuery(maxLines: 5))))
                }
                if clientTime == 43 { reconciled.fulfill() }
            case .message(.control(.logs(let requestID, let lines, _))):
                if requestID == 7, lines.count <= 5 { logsAnswered.fulfill() }
            case .message(.control(.sessionState(let state))):
                let count = snapshots.withLock { $0.append(state); return $0.count }
                if count == 5 { heartbeatReconciled.fulfill() }
            default: break
            }
        }
        await fulfillment(of: [pipelined, pong], timeout: 5)
        let initial = try XCTUnwrap(snapshots.withLock { $0.first })
        let changed = RemoteSessionState(isScreenLocked: !initial.isScreenLocked, isOnConsole: initial.isOnConsole)
        let session = try XCTUnwrap(sessions.withLock { $0.first })
        // Polls reconcile against what this client received, rather than the monitor's global cache.
        for state in [initial, changed, changed, initial] { session.sendIfAuthenticated(.sessionState(state)) }
        session.sendIfAuthenticated(.pong(clientTime: 43, serverTime: 0))
        await fulfillment(of: [reconciled], timeout: 5)
        XCTAssertEqual(snapshots.withLock { $0 }, [initial, changed, initial])
        session.sendIfAuthenticated(.sessionState(changed))
        good.send(.control(.ping(clientTime: 44)))
        await fulfillment(of: [heartbeatReconciled], timeout: 5)
        XCTAssertEqual(snapshots.withLock { $0 }, [initial, changed, initial, changed, initial])
        await fulfillment(of: [logsAnswered], timeout: 30)
        XCTAssertEqual(helloAcks.withLock { $0 }, 1, "the second hello is ignored")
        good.cancel()
        let reported = try XCTUnwrap(build.withLock { $0 })
        XCTAssertFalse(reported.appVersion.isEmpty)
        XCTAssertNotNil(reported.startedAt)
        // The Mac server makes no virtual game controller, so it must not say it does.
        let advertised = try XCTUnwrap(capabilities.withLock { $0 })
        XCTAssertFalse(advertised.contains(.virtualGamepad))
        XCTAssertTrue(advertised.contains(.notifications))
        XCTAssertTrue(advertised.contains(.serverLogs))

        let refused = expectation(description: "incorrect pairing code is rejected")
        let bad = MessageConnection(host: "127.0.0.1", port: port)
        bad.start { event in
            switch event {
            case .ready:
                bad.send(.control(.hello(Hello(appVersion: "test", deviceName: "test", pairingCode: "WRONG"))))
            case .message(.control(.error)):
                refused.fulfill()
            default: break
            }
        }
        await fulfillment(of: [refused], timeout: 5)
        bad.cancel()
        let ids = sessions.withLock { $0.map(\.id) }
        XCTAssertEqual(ids.count, 2)
        XCTAssertEqual(authenticated.withLock { $0 }, [ids[0]], "the wrong pairing code must not count as a client")
    }

    /// G-118: a client without a picture is told what another client shows, at once and with every change; clients that do
    /// not know the messages get none of them.
    func testControlsOnlyClientFollowsWhatAnotherShows() async throws {
        let original = ServerSettings.current.withLock { $0 }
        defer { ServerSettings.current.withLock { $0 = original } }
        ServerSettings.current.withLock { $0.pairingCode = "ABCD-EFGH" }
        let config = ServerInstanceConfig(instanceName: "test-\(UUID().uuidString)", port: 0, serverID: UUID())
        let listener = try NWListener(using: .deskMelt, on: .any)
        let sessions = Mutex<[ClientSession]>([])
        let controls = ControlTargetBook()
        listener.newConnectionHandler = { connection in
            let session = ClientSession(connection: connection, config: config, controls: controls, onClose: { _ in })
            sessions.withLock { $0.append(session) }
            session.start()
        }
        let port = try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<UInt16, Error>) in
            listener.stateUpdateHandler = { state in
                switch state {
                case .ready: continuation.resume(returning: listener.port!.rawValue)
                case .failed(let error): continuation.resume(throwing: error)
                default: break
                }
            }
            listener.start(queue: DispatchQueue(label: "test.session.listener"))
        }
        defer {
            listener.cancel()
            sessions.withLock { $0.forEach { $0.cancel() } }
        }
        let targets = Mutex<[WindowInfo?]>([])
        let strayMessages = Mutex(0)
        let arrived = (0..<4).map { expectation(description: "target \($0)") }
        let controller = MessageConnection(host: "127.0.0.1", port: port)
        controller.start { event in
            switch event {
            case .ready:
                controller.send(.control(.hello(Hello(appVersion: "test", deviceName: "remote control", pairingCode: "ABCD-EFGH",
                                                      drawsRemotePointer: true))))
            case .message(.control(.helloAck(let ack))):
                XCTAssertEqual(ack.supportsControlsOnly, true)
                controller.send(.control(.setControlsOnly(isEnabled: true)))
            case .message(.control(.controlTarget(let window))):
                let count = targets.withLock { $0.append(window); return $0.count }
                if count <= arrived.count { arrived[count - 1].fulfill() }
            default: break
            }
        }
        // A client of an earlier version, connected all the while.
        let oldReady = expectation(description: "the older client is in")
        let oldAnswered = expectation(description: "the older client is still connected at the end")
        let old = MessageConnection(host: "127.0.0.1", port: port)
        old.start { event in
            switch event {
            case .ready: old.send(.control(.hello(Hello(appVersion: "test", deviceName: "old", pairingCode: "ABCD-EFGH"))))
            case .message(.control(.helloAck)): oldReady.fulfill()
            case .message(.control(.controlTarget)), .message(.control(.remotePointer)): strayMessages.withLock { $0 += 1 }
            case .message(.control(.pong)): oldAnswered.fulfill()
            default: break
            }
        }
        await fulfillment(of: [arrived[0], oldReady], timeout: 5)
        let shown = WindowInfo(windowID: 100, processID: 1, bundleID: "com.example", appName: "Example", title: "One",
                               frame: CGRect(x: 0, y: 0, width: 400, height: 300))
        var tab = shown
        tab.windowID = 101
        // Another client shows a window, switches its tab and goes away.
        let display = UUID()
        controls.choose(session: display, streamID: 1, window: shown, isActive: true)
        await fulfillment(of: [arrived[1]], timeout: 5)
        controls.follow(session: display, streamID: 1, window: tab)
        await fulfillment(of: [arrived[2]], timeout: 5)
        let controllerID = try XCTUnwrap(sessions.withLock { $0.first { controls.pointerRole(of: $0.id) == .controller } }).id
        XCTAssertEqual(controls.operatedView(session: controllerID, windowID: 101)?.session, display)
        XCTAssertNil(controls.operatedView(session: controllerID, windowID: 100))
        // The pointer role of the others follows who moved it last; the older client is told nothing.
        controls.notePointer(session: controllerID)
        XCTAssertEqual(controls.pointerRole(of: display), .display)
        // It goes on to a child of the window, says that it left the window first: nothing is told of that.
        controls.setActive(session: display, streamID: 1, isActive: false)
        try await Task.sleep(for: .milliseconds(50))
        controls.setActive(session: display, streamID: 1, isActive: true)
        try await Task.sleep(for: .milliseconds(300))
        XCTAssertEqual(targets.withLock { $0.count }, 3)
        // It goes for less than that twice, the second time while the first would be told: each gap counts for itself.
        controls.setActive(session: display, streamID: 1, isActive: false)
        try await Task.sleep(for: .milliseconds(120))
        controls.setActive(session: display, streamID: 1, isActive: true)
        try await Task.sleep(for: .milliseconds(20))
        controls.setActive(session: display, streamID: 1, isActive: false)
        try await Task.sleep(for: .milliseconds(120))
        controls.setActive(session: display, streamID: 1, isActive: true)
        try await Task.sleep(for: .milliseconds(300))
        XCTAssertEqual(targets.withLock { $0.count }, 3)
        controls.leave(display)
        await fulfillment(of: [arrived[3]], timeout: 5)
        XCTAssertEqual(targets.withLock { $0 }, [nil, shown, tab, nil])
        old.send(.control(.ping(clientTime: 1)))
        await fulfillment(of: [oldAnswered], timeout: 5)
        XCTAssertEqual(strayMessages.withLock { $0 }, 0)
        controller.cancel()
        old.cancel()
    }

    private enum Answer: Equatable {
        case ack(pairingCode: String?)
        case refused(String?)
    }

    /// G-94: the six digits shown by "Pair with Code" let a client in once, and its `helloAck` carries the pairing code.
    func testSixDigitCodePassesOnceAndHandsOutThePairingCode() async throws {
        let original = ServerSettings.current.withLock { $0 }
        defer {
            ServerSettings.current.withLock { $0 = original }
            OneTimePairing.shown.withLock { $0 = nil }
        }
        ServerSettings.current.withLock {
            $0.serverName = "Integration Test"
            $0.pairingCode = "ABCD-EFGH-JKMN-PQRS"
            $0.allowsFileTransfer = false
        }
        OneTimePairing.shown.withLock { $0 = nil }
        let config = ServerInstanceConfig(instanceName: "test-\(UUID().uuidString)", port: 0, serverID: UUID())
        let listener = try NWListener(using: .deskMelt, on: .any)
        let sessions = Mutex<[ClientSession]>([])
        listener.newConnectionHandler = { connection in
            let session = ClientSession(connection: connection, config: config, onAuthenticated: { _ in }, onClose: { _ in })
            sessions.withLock { $0.append(session) }
            session.start()
        }
        let port = try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<UInt16, Error>) in
            listener.stateUpdateHandler = { state in
                switch state {
                case .ready: continuation.resume(returning: listener.port!.rawValue)
                case .failed(let error): continuation.resume(throwing: error)
                default: break
                }
            }
            listener.start(queue: DispatchQueue(label: "test.short-code.listener"))
        }
        defer {
            listener.cancel()
            sessions.withLock { $0.forEach { $0.cancel() } }
        }
        func answer(_ code: String) async -> Answer {
            let client = MessageConnection(host: "127.0.0.1", port: port)
            defer { client.cancel() }
            let isAnswered = Mutex(false)
            return await withCheckedContinuation { (continuation: CheckedContinuation<Answer, Never>) in
                @Sendable func finish(_ answer: Answer) {
                    guard isAnswered.withLock({ answered in defer { answered = true }; return !answered }) else { return }
                    continuation.resume(returning: answer)
                }
                client.start { event in
                    switch event {
                    case .ready: client.send(.control(.hello(Hello(appVersion: "test", deviceName: "phone", pairingCode: code))))
                    case .message(.control(.helloAck(let ack))): finish(.ack(pairingCode: ack.pairingCode))
                    case .message(.control(.error(let text, _))): finish(.refused(text))
                    case .closed: finish(.refused(nil))
                    default: break
                    }
                }
            }
        }

        let notShown = await answer("123456")
        XCTAssertEqual(notShown, .refused(OneTimePairing.refusal(for: .notShown)))
        OneTimePairing.shown.withLock { $0 = OneTimePairing.Shown(code: OneTimePairingCode(code: "123456", now: OneTimePairing.now())) }
        let wrong = await answer("000000")
        XCTAssertEqual(wrong, .refused(OneTimePairing.refusal(for: .wrong)))
        let accepted = await answer("123 456")
        XCTAssertEqual(accepted, .ack(pairingCode: "ABCD-EFGH-JKMN-PQRS"))
        XCTAssertEqual(OneTimePairing.shown.withLock { $0?.pairedDevice }, "phone")
        let again = await answer("123456")
        XCTAssertEqual(again, .refused(OneTimePairing.refusal(for: .notShown)), "a code passes once")
        let normal = await answer("abcd efgh jkmn pqrs")
        XCTAssertEqual(normal, .ack(pairingCode: nil), "the pairing code still works and is not sent back")

        OneTimePairing.shown.withLock {
            $0 = OneTimePairing.Shown(code: OneTimePairingCode(code: "654321", now: OneTimePairing.now() - OneTimePairingCode.lifetime - OneTimePairingCode.grace))
        }
        let expired = await answer("654321")
        XCTAssertEqual(expired, .refused(OneTimePairing.refusal(for: .expired)))

        OneTimePairing.shown.withLock { $0 = OneTimePairing.Shown(code: OneTimePairingCode(code: "111111", now: OneTimePairing.now())) }
        for wrongCode in ["000001", "000002", "000003", "000004", "000005"] {
            let answered = await answer(wrongCode)
            XCTAssertNotEqual(answered, .ack(pairingCode: "ABCD-EFGH-JKMN-PQRS"))
        }
        let locked = await answer("111111")
        XCTAssertEqual(locked, .refused(OneTimePairing.refusal(for: .tooManyAttempts)), "five wrong codes lock the display")
        XCTAssertEqual(OneTimePairing.shown.withLock { $0?.code.isLocked }, true)
    }
}

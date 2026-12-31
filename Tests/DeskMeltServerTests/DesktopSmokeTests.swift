import AppKit
import DMInput
import DMProtocol
import DMTransport
import Foundation
import Network
import Synchronization
import XCTest

/// Opt-in: captures only the disposable fixture and sends it one key on a signed-in desktop.
@MainActor
final class DesktopSmokeTests: XCTestCase {
    private struct Observed {
        var authenticated = false
        var windows: [WindowInfo] = []
        var windowLists = 0
        var stream: UInt32?
        var videoStreams: Set<UInt32> = []
        var error: String?
    }

    private func waitFor(_ description: String, seconds: TimeInterval = 10,
                         condition: () -> Bool) async throws {
        let end = Date().addingTimeInterval(seconds)
        while !condition() {
            if Date() >= end { throw SmokeError.timeout(description) }
            try await Task.sleep(for: .milliseconds(100))
        }
    }

    private enum SmokeError: Error { case timeout(String) }

    func testFixtureWindowCaptureAndInput() async throws {
        guard ProcessInfo.processInfo.environment["DESKMELT_DESKTOP_SMOKE"] == "1" else {
            throw XCTSkip("Run scripts/run-macos-desktop-smoke.sh on an unlocked test desktop.")
        }
        guard SessionMonitor.current().acceptsInput else { throw XCTSkip("A signed-in, unlocked desktop is required.") }
        let environment = ProcessInfo.processInfo.environment
        let executable = try XCTUnwrap(environment["DESKMELT_SMOKE_FIXTURE_PATH"])
        let serverPath = try XCTUnwrap(environment["DESKMELT_SMOKE_SERVER"])
        let instance = try XCTUnwrap(environment["DESKMELT_SMOKE_INSTANCE"])
        let port = try XCTUnwrap(environment["DESKMELT_SMOKE_PORT"].flatMap(UInt16.init))
        let serverID = try XCTUnwrap(environment["DESKMELT_SMOKE_SERVER_ID"].flatMap(UUID.init(uuidString:)))
        let pairing = try XCTUnwrap(environment["DESKMELT_SMOKE_CODE"])
        let serverConfiguration = NSWorkspace.OpenConfiguration()
        serverConfiguration.createsNewApplicationInstance = true
        serverConfiguration.activates = false
        serverConfiguration.arguments = ["--instance", instance, "--port", String(port)]
        let server = try await NSWorkspace.shared.openApplication(at: URL(fileURLWithPath: serverPath), configuration: serverConfiguration)
        // Launch Services must have returned the new instance, not an already-running server.
        let inspect = Process()
        let outputPipe = Pipe()
        inspect.executableURL = URL(fileURLWithPath: "/bin/ps")
        inspect.arguments = ["-p", String(server.processIdentifier), "-o", "command="]
        inspect.standardOutput = outputPipe
        try inspect.run()
        inspect.waitUntilExit()
        let command = String(decoding: outputPipe.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
        guard command.contains("--instance \(instance)") else {
            XCTFail("Launch Services did not return the requested test instance; no process was terminated")
            return
        }
        defer { server.terminate() }
        let pidPath = try XCTUnwrap(environment["DESKMELT_SMOKE_PID_PATH"])
        try String(server.processIdentifier).write(toFile: pidPath, atomically: true, encoding: .utf8)
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("DeskMelt-smoke-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        let output = root.appendingPathComponent("key.txt")
        let title = "DeskMelt smoke \(UUID().uuidString)"
        let fixture = Process()
        fixture.executableURL = URL(fileURLWithPath: executable)
        fixture.arguments = [title, output.path]
        try fixture.run()
        defer { if fixture.isRunning { fixture.terminate(); fixture.waitUntilExit() } }
        let pid = fixture.processIdentifier
        let ready = URL(fileURLWithPath: output.path + ".ready")
        try await waitFor("fixture window ready", seconds: 20) { FileManager.default.fileExists(atPath: ready.path) }
        let fixtureWindowID = try XCTUnwrap(UInt32(try String(contentsOf: ready, encoding: .utf8)))

        // Probe only loopback while the newly launched instance starts. A matching server ID is required below.
        var isListening = false
        for _ in 0..<200 {
            let connection = NWConnection(host: "127.0.0.1", port: NWEndpoint.Port(rawValue: port)!, using: .tcp)
            let state = Mutex<Int>(0)
            connection.stateUpdateHandler = { value in
                switch value {
                case .ready: state.withLock { $0 = 1 }
                case .failed, .waiting: state.withLock { $0 = -1 }
                default: break
                }
            }
            connection.start(queue: DispatchQueue.global())
            try await Task.sleep(for: .milliseconds(300))
            isListening = state.withLock { $0 == 1 }
            connection.cancel()
            if isListening { break }
            if server.isTerminated { XCTFail("Server exited before listening"); return }
        }
        guard isListening else { XCTFail("Server did not start listening"); return }
        let observed = Mutex(Observed())
        let client = MessageConnection(host: "127.0.0.1", port: port)
        defer { client.cancel() }
        client.start { event in
            switch event {
            case .ready:
                client.send(.control(.hello(Hello(appVersion: "test", deviceName: "smoke", pairingCode: pairing))))
            case .message(.control(.helloAck(let ack))):
                observed.withLock {
                    if ack.serverID == serverID { $0.authenticated = true }
                    else { $0.error = "Unexpected server ID" }
                }
            case .message(.control(.windowList(let windows))):
                observed.withLock { $0.windows = windows; $0.windowLists += 1 }
            case .message(.control(.streamStarted(let started))):
                observed.withLock { $0.stream = started.streamID }
            case .message(.video(let packet)):
                _ = observed.withLock { $0.videoStreams.insert(packet.streamID) }
            case .message(.control(.error(let message, _))):
                observed.withLock { $0.error = message }
            case .message(.control(.streamEnded(_, let reason))):
                observed.withLock { $0.error = reason }
            default: break
            }
        }
        try await waitFor("authentication") { observed.withLock { $0.authenticated || $0.error != nil } }
        if let error = observed.withLock({ $0.error }) { XCTFail(error); return }
        // The fixture is selected by both PID and a random title; no existing window can be targeted.
        var target: WindowInfo?
        for _ in 0..<5 {
            let previous = observed.withLock { $0.windowLists }
            client.send(.control(.listWindows))
            try await waitFor("window list response", seconds: 15) {
                observed.withLock { $0.windowLists > previous || $0.error != nil }
            }
            target = observed.withLock { $0.windows.first { $0.processID == pid && $0.windowID == fixtureWindowID && $0.title == title } }
            if target != nil || observed.withLock({ $0.error != nil }) { break }
            try await Task.sleep(for: .milliseconds(500))
        }
        if let error = observed.withLock({ $0.error }) { XCTFail("Server reported: \(error)"); return }
        let matches = observed.withLock { $0.windows.filter { $0.processID == pid } }
        let window = try XCTUnwrap(target, "Fixture window was not offered: replies=\(observed.withLock { $0.windowLists }), catalog count=\(observed.withLock { $0.windows.count }), fixture PID matches=\(matches.count), fixture window ID matches=\(matches.contains { $0.windowID == fixtureWindowID })")
        client.send(.control(.openStream(OpenStream(windowID: window.windowID))))
        try await waitFor("stream and video", seconds: 20) {
            observed.withLock { state in state.error != nil || state.stream.map { state.videoStreams.contains($0) } == true }
        }
        if let error = observed.withLock({ $0.error }) { XCTFail(error); return }
        let stream = try XCTUnwrap(observed.withLock { $0.stream })
        // Activate only the disposable fixture, then verify it is foreground before sending a system-wide key.
        let fixtureApp = try XCTUnwrap(NSRunningApplication(processIdentifier: pid))
        fixtureApp.activate(options: [.activateIgnoringOtherApps])
        try await waitFor("fixture foreground", seconds: 5) {
            NSWorkspace.shared.frontmostApplication?.processIdentifier == pid
        }
        guard NSWorkspace.shared.frontmostApplication?.processIdentifier == pid else {
            XCTFail("Fixture lost foreground; refusing to send input")
            return
        }
        client.send(.control(.input(streamID: stream, event: .key(keyCode: 0, isDown: true, isRepeat: false, modifiers: 0))))
        client.send(.control(.input(streamID: stream, event: .key(keyCode: 0, isDown: false, isRepeat: false, modifiers: 0))))
        try await waitFor("fixture received key") { FileManager.default.fileExists(atPath: output.path) }
        XCTAssertEqual(try String(contentsOf: output, encoding: .utf8), "received")
        client.send(.control(.closeStream(streamID: stream)))
    }
}

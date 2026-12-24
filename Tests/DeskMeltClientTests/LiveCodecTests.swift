import AppKit
import DMClient
import DMProtocol
import XCTest

/// Opt-in: the QA config points only to the isolated synthetic Windows fixture.
@MainActor final class LiveCodecTests: XCTestCase {
    func testWindowsHEVCCaptureAndNativePresentation() async throws {
        let path = "/private/tmp/deskmelt-hevc-live-config.json"
        guard let data = FileManager.default.contents(atPath: path) else {
            throw XCTSkip("Start the isolated Windows codec fixture and provide its temporary QA configuration")
        }
        _ = NSApplication.shared
        let config = try JSONDecoder().decode(LiveClientProbe.Configuration.self, from: data)
        let suite = "com.dmng.deskmelt.CodecQA.\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let probe = LiveClientProbe(config)
        let platform = CodecQAPlatform(probe: probe)
        let manager = ConnectionManager(platform: platform, settings: ClientSettings(defaults: defaults), servers: SavedServerStore(defaults: defaults))
        let passed = await probe.run(manager: manager)
        XCTAssertTrue(passed, "See \(config.report) for real capture/native rendering evidence")
    }
}

@MainActor private final class CodecQAPlatform: ClientPlatform {
    weak var probe: LiveClientProbe?
    init(probe: LiveClientProbe) { self.probe = probe }
    var deviceName: String { "Codec QA Mac" }
    var keyboardType: UInt32? { nil }
    var mainDisplayScale: Double { 1 }
    var clipboard: (any ClipboardAccess)? { nil }
    var acceptsVideoCanvas: Bool { true }
    func makeWindow(for started: StreamStarted, hostName: String, hostKey: String, serverPlatform: ServerPlatform) -> any RemoteWindowSession {
        let window = RemoteWindowController(started: started, hostName: hostName, serverPlatform: serverPlatform)
        probe?.register(started, window)
        return window
    }
    func installMenus(_ menus: [RemoteMenuItem], streamID: UInt32, owner: any RemoteWindowSession, send: @escaping (ControlMessage) -> Void) {}
    func updateMenus(streamID: UInt32, path: [MenuPathElement], items: [RemoteMenuItem]) {}
}


/// Opt-in real-server boundaries. The launcher owns the temporary config, proxy and disposable window.
@MainActor final class LiveBoundaryTests: XCTestCase {
    private struct Configuration: Decodable {
        let port: UInt16
        let pairing: String
        let windowID: UInt32
        let directory: String
    }

    private func configuration() throws -> Configuration {
        guard let data = FileManager.default.contents(atPath: "/private/tmp/deskmelt-live-boundary-config.json") else {
            throw XCTSkip("Start docs/tests/remaining-live-20261115/live-proxy.py with an owned real-server window")
        }
        return try JSONDecoder().decode(Configuration.self, from: data)
    }

    private func waitFor(_ label: String, _ predicate: () -> Bool) async throws {
        let deadline = Date().addingTimeInterval(18)
        while !predicate() {
            guard Date() < deadline else { throw NSError(domain: "LiveBoundary", code: 1, userInfo: [NSLocalizedDescriptionKey: label]) }
            try await Task.sleep(for: .milliseconds(50))
        }
    }

    private func command(_ config: Configuration, _ operation: String, minimized: Bool? = nil) async throws {
        let directory = URL(filePath: config.directory)
        var value: [String: Any] = ["operation": operation, "id": UUID().uuidString]
        if let minimized { value["minimized"] = minimized }
        let response = directory.appending(path: "response.json")
        try? FileManager.default.removeItem(at: response)
        try JSONSerialization.data(withJSONObject: value).write(to: directory.appending(path: "command.json"), options: .atomic)
        try await waitFor("proxy command: \(operation)") { FileManager.default.fileExists(atPath: response.path) }
        let result = try JSONSerialization.jsonObject(with: Data(contentsOf: response)) as? [String: Any]
        XCTAssertEqual(result?["id"] as? String, value["id"] as? String)
        XCTAssertEqual(result?["ok"] as? Bool, true)
    }

    private func connected(_ config: Configuration) async throws -> (ConnectionManager, SavedServerStore, UserDefaults, String, BoundaryQAPlatform, HostConnection) {
        _ = NSApplication.shared
        let suite = "com.dmng.deskmelt.LiveBoundary.\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let settings = ClientSettings(defaults: defaults)
        settings.sharesClipboard = false
        settings.transfersFiles = false
        settings.showsRemoteNotifications = false
        settings.audioMode = .off
        settings.showsRemoteAppsInDock = false
        settings.windowSizeMode = .keep
        let store = SavedServerStore(defaults: defaults)
        let platform = BoundaryQAPlatform()
        let manager = ConnectionManager(platform: platform, settings: settings, servers: store)
        let host = manager.connect(host: "127.0.0.1", port: config.port, pairingCode: config.pairing)
        do {
            try await waitFor("real hello and owned window") { host.state == .connected && host.windows.contains { $0.windowID == config.windowID && $0.title == "dm-live-20261115.txt" } }
        } catch {
            cleanup(manager, store, defaults, suite, host)
            throw error
        }
        return (manager, store, defaults, suite, platform, host)
    }

    private func cleanup(_ manager: ConnectionManager, _ store: SavedServerStore, _ defaults: UserDefaults, _ suite: String, _ host: HostConnection) {
        manager.remove(host)
        for server in store.servers { store.forget(server) }
        defaults.removePersistentDomain(forName: suite)
    }

    func testMinimizeAndRestoreWith650msRoundTrip() async throws {
        let config = try configuration()
        try await command(config, "delay650")
        let (manager, store, defaults, suite, platform, host) = try await connected(config)
        defer { cleanup(manager, store, defaults, suite, host) }
        host.open(try XCTUnwrap(host.windows.first { $0.windowID == config.windowID }))
        try await waitFor("native viewer") { platform.window != nil }
        let controller = try XCTUnwrap(platform.window)
        let window = try XCTUnwrap(controller.window)
        var samples: [[String: Any]] = []
        for (phase, minimized, remote) in [("client-minimize", true, false), ("client-restore", false, false), ("server-minimize", true, true), ("server-restore", false, true)] {
            if remote { try await command(config, "remoteMinimized", minimized: minimized) }
            else if minimized { window.miniaturize(nil) }
            else { window.deminiaturize(nil) }
            try await waitFor("settle \(phase)") {
                window.isMiniaturized == minimized && (host.windows.first { $0.windowID == config.windowID }?.isMinimized ?? false) == minimized
            }
            let end = Date().addingTimeInterval(6)
            while Date() < end {
                let server = host.windows.first { $0.windowID == config.windowID }?.isMinimized ?? false
                samples.append(["phase": phase, "clientMinimized": window.isMiniaturized, "serverMinimized": server, "time": Date().timeIntervalSince1970])
                XCTAssertEqual(window.isMiniaturized, minimized, phase)
                XCTAssertEqual(server, minimized, phase)
                try await Task.sleep(for: .milliseconds(100))
            }
        }
        try JSONSerialization.data(withJSONObject: samples, options: [.prettyPrinted, .sortedKeys]).write(to: URL(filePath: config.directory).appending(path: "minimize-samples.json"))
    }

    func testRealServerScreenshotDisconnectCompletesOnce() async throws {
        let config = try configuration()
        var reports: [[String: Any]] = []
        for operation in ["drop-before-offer", "drop-before-bytes"] {
            try await command(config, "delay0")
            let (manager, store, defaults, suite, _, host) = try await connected(config)
            defer { cleanup(manager, store, defaults, suite, host) }
            host.open(try XCTUnwrap(host.windows.first { $0.windowID == config.windowID }))
            // The proxy forwards streamStarted before acknowledging the arm command.
            try await Task.sleep(for: .seconds(1))
            try await command(config, operation)
            var completions: [Result<URL, ScreenshotError>] = []
            let start = Date()
            host.requestScreenshot(streamID: 1) { completions.append($0) }
            try await waitFor(operation) { !completions.isEmpty }
            let elapsed = Date().timeIntervalSince(start)
            if case .failure(.failed(let reason)) = completions[0] { XCTAssertFalse(reason.isEmpty) }
            else { XCTFail("Expected immediate transport failure") }
            manager.remove(host)
            try await Task.sleep(for: .milliseconds(800))
            XCTAssertEqual(completions.count, 1)
            XCTAssertLessThan(elapsed, 5)
            reports.append(["scenario": operation, "completionCount": completions.count, "elapsedMs": elapsed * 1000])
        }
        try JSONSerialization.data(withJSONObject: reports, options: [.prettyPrinted, .sortedKeys]).write(to: URL(filePath: config.directory).appending(path: "disconnect-completions.json"))
    }
}

@MainActor private final class BoundaryQAPlatform: ClientPlatform {
    var window: RemoteWindowController?
    var deviceName: String { "Owned live boundary verification" }
    var keyboardType: UInt32? { nil }
    var mainDisplayScale: Double { 1 }
    var clipboard: (any ClipboardAccess)? { nil }
    var acceptsVideoCanvas: Bool { true }
    func makeWindow(for started: StreamStarted, hostName: String, hostKey: String, serverPlatform: ServerPlatform) -> any RemoteWindowSession {
        let controller = RemoteWindowController(started: started, hostName: hostName, serverPlatform: serverPlatform)
        window = controller
        return controller
    }
    func installMenus(_ menus: [RemoteMenuItem], streamID: UInt32, owner: any RemoteWindowSession, send: @escaping (ControlMessage) -> Void) {}
    func updateMenus(streamID: UInt32, path: [MenuPathElement], items: [RemoteMenuItem]) {}
}

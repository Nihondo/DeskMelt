import AppKit
import DMClient
import DMProtocol
import XCTest

@MainActor
final class ProxyLaunchTests: XCTestCase {
    func testBundleMetadataForwardsOnlyOpaqueKey() throws {
        let key = UUID()
        let request = try XCTUnwrap(ProxyLaunchRequest(info: [ProxyLaunchRequest.keyName: key.uuidString,
                                                            ProxyLaunchRequest.clientName: "file:///Applications/DeskMelt.app"]))
        XCTAssertEqual(AppLaunchTarget.key(from: request.url), key)
        XCTAssertEqual(request.clientURL?.path, "/Applications/DeskMelt.app")
        XCTAssertFalse(ProxyLaunchRequest.openConfiguration().activates)
        XCTAssertNil(ProxyLaunchRequest(info: [ProxyLaunchRequest.keyName: "bad"]))
        XCTAssertNil(ProxyLaunchRequest(info: [:]))
        let invalidClient = try XCTUnwrap(ProxyLaunchRequest(info: [ProxyLaunchRequest.keyName: key.uuidString,
                                                                  ProxyLaunchRequest.clientName: "https://example.invalid/Client.app"]))
        XCTAssertNil(invalidClient.clientURL)
    }

    func testUrlDeliveredBeforeManagerStartsIsNotLost() async throws {
        let suite = "ProxyLaunchTests.\(UUID())"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let settings = ClientSettings(defaults: defaults)
        settings.showsRemoteAppsInDock = false
        let launches = AppLaunchStore(defaults: defaults)
        let manager = ConnectionManager(platform: MacClientPlatform(), settings: settings,
                                        servers: SavedServerStore(defaults: defaults), launchers: launches)
        let proxy = DockProxyManager()
        let target = try XCTUnwrap(launches.register(serverID: "forgotten:1", bundleID: "app.note", name: "Notes"))
        proxy.openLauncher(url: target.url)
        proxy.openLauncher(url: target.url)
        proxy.start(manager: manager)
        XCTAssertNil(manager.launchRequestID, "wait for the main view before launching")
        proxy.commands = DockProxyManager.Commands()
        await withCheckedContinuation { continuation in DispatchQueue.main.async { continuation.resume() } }
        XCTAssertEqual(manager.launchServerID, target.serverID)
        XCTAssertNotNil(manager.launchError)
        XCTAssertTrue(manager.connections.isEmpty, "a stale shortcut must not create a new saved server")
    }

    func testExplicitReopenLaunchesWithoutRaisingAnExistingList() throws {
        let suite = "ProxyLaunchTests.\(UUID())"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let settings = ClientSettings(defaults: defaults)
        settings.showsRemoteAppsInDock = false
        let launches = AppLaunchStore(defaults: defaults)
        let manager = ConnectionManager(platform: MacClientPlatform(), settings: settings,
                                        servers: SavedServerStore(defaults: defaults), launchers: launches)
        let proxy = DockProxyManager()
        proxy.start(manager: manager)
        let target = try XCTUnwrap(launches.register(serverID: "forgotten:1", bundleID: "app.note", name: "Notes"))
        let controller = RemoteWindowController(started: StreamStarted(streamID: 1,
            window: WindowInfo(windowID: 1, processID: 1, bundleID: target.bundleID, appName: "Notes", title: "Notes",
                               frame: CGRect(x: 20, y: 20, width: 400, height: 300)),
            encoding: EncodingProfile(codec: .hevc, lowLatency: true, scale: .native, maxFrameRate: 60)),
            hostName: "Test", serverPlatform: .macOS)
        defer { controller.close() }
        proxy.register(controller, hostKey: target.serverID, hostName: "Test")
        let group = try XCTUnwrap(proxy.groups.values.first)
        let channel = ProxyChannel(socketPath: "/private/tmp/deskmelt-launch-unused.sock")
        group.channel = channel
        var shown = 0
        proxy.commands.showServers = {
            XCTAssertNil(manager.launchRequestID, "the list must be shown before a launch can present its target")
            shown += 1
        }
        proxy.handle(.holdActivation(false), from: channel)
        XCTAssertNil(manager.launchRequestID)
        proxy.handle(.launchApp, from: ProxyChannel(socketPath: "/private/tmp/deskmelt-launch-other.sock"))
        XCTAssertNil(manager.launchRequestID)
        proxy.handle(.launchApp, from: channel)
        XCTAssertEqual(shown, 0, "an already-created server list must not be shown or activated")
        XCTAssertEqual(manager.launchServerID, target.serverID)
        XCTAssertNotNil(manager.launchError)
        XCTAssertEqual(try JSONDecoder().decode(ProxyMessage.self, from: JSONEncoder().encode(ProxyMessage.launchApp)), .launchApp)
    }

    /// M-23: a dialog that opens while the user is in another app bounces the app's Dock icon; nothing else does.
    func testOnlyADialogOpenedInTheBackgroundRequestsAttention() throws {
        XCTAssertTrue(DockProxyManager.requestsAttention(isDialog: true, isDeskMeltActive: false))
        XCTAssertFalse(DockProxyManager.requestsAttention(isDialog: true, isDeskMeltActive: true))
        XCTAssertFalse(DockProxyManager.requestsAttention(isDialog: false, isDeskMeltActive: false))
        let message = try JSONDecoder().decode(ProxyMessage.self, from: JSONEncoder().encode(ProxyMessage.requestAttention))
        XCTAssertEqual(message, .requestAttention)
    }

    func testClosingTheMainViewQueuesUntilTheReplacementAppears() async throws {
        let suite = "ProxyLaunchTests.\(UUID())"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let settings = ClientSettings(defaults: defaults)
        settings.showsRemoteAppsInDock = false
        let launches = AppLaunchStore(defaults: defaults)
        let manager = ConnectionManager(platform: MacClientPlatform(), settings: settings,
                                        servers: SavedServerStore(defaults: defaults), launchers: launches)
        let proxy = DockProxyManager()
        proxy.start(manager: manager)
        var reopened = 0
        proxy.commands.showServers = { reopened += 1 }
        proxy.mainViewDidDisappear()
        let target = try XCTUnwrap(launches.register(serverID: "forgotten:1", bundleID: "app.note", name: "Notes"))
        proxy.openLauncher(url: target.url)
        XCTAssertEqual(reopened, 1)
        XCTAssertNil(manager.launchRequestID)
        proxy.commands = DockProxyManager.Commands()
        await withCheckedContinuation { continuation in DispatchQueue.main.async { continuation.resume() } }
        XCTAssertEqual(manager.launchServerID, target.serverID)
        XCTAssertNotNil(manager.launchError)
    }

}

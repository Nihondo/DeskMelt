import AppKit
import DMClient
import DMProtocol
import XCTest

@MainActor
final class ProxyMenuSnapshotTests: XCTestCase {
    private func controller(_ id: UInt32) -> RemoteWindowController {
        RemoteWindowController(started: StreamStarted(streamID: id,
            window: WindowInfo(windowID: id, processID: 1, bundleID: "com.example.menu-test", appName: "Test", title: "Test",
                               frame: CGRect(x: 20, y: 30, width: 400, height: 300)),
            encoding: EncodingProfile(codec: .hevc, lowLatency: true, scale: .native, maxFrameRate: 60)),
            hostName: "Test", serverPlatform: .macOS)
    }

    private func checkTarget(closeFirst: Bool, endBeforeAction: Bool) async {
        let first = controller(100), second = controller(101)
        first.window?.orderFrontRegardless()
        second.window?.orderFrontRegardless()
        let saved = NSApp.mainMenu
        defer {
            NotificationCenter.default.post(name: NSMenu.didEndTrackingNotification, object: nil)
            NSApp.mainMenu = saved
            first.close(); second.close()
        }
        let manager = DockProxyManager()
        manager.register(first, hostKey: "test:0", hostName: "Test")
        manager.register(second, hostKey: "test:0", hostName: "Test")
        let group = manager.groups[RemoteAppID(hostKey: "test:0", window: first.remoteWindow)]!
        let channel = ProxyChannel(socketPath: "/private/tmp/deskmelt-menu-test-unstarted.sock")
        group.channel = channel
        group.menus = (first.streamID, [], { _ in })
        let (firstID, firstSnapshot) = manager.deskMeltMenu(for: group)
        let proxy = ProxyMenuBar()
        proxy.onChoose = { source, path, id in
            manager.handle(.choose(source: source, path: path, clientMenuID: id), from: channel)
        }
        proxy.onReleaseClientMenus = { ids in manager.handle(.releaseClientMenus(ids), from: channel) }
        proxy.install(remote: [], deskMelt: firstSnapshot.items, clientMenuID: firstID)
        let root = NSApp.mainMenu!.items.last!.submenu!
        let pin = root.item(at: 4)!
        NotificationCenter.default.post(name: NSMenu.didBeginTrackingNotification, object: root)
        proxy.menuWillOpen(root)
        if closeFirst { first.close() }
        group.menus = (second.streamID, [], { _ in })
        let (secondID, secondSnapshot) = manager.deskMeltMenu(for: group)
        proxy.install(remote: [], deskMelt: secondSnapshot.items, clientMenuID: secondID)
        XCTAssertTrue(NSApp.mainMenu!.items.last!.submenu === root)
        if endBeforeAction {
            NotificationCenter.default.post(name: NSMenu.didEndTrackingNotification, object: root)
            XCTAssertFalse(NSApp.mainMenu!.items.last!.submenu === root)
        }
        XCTAssertTrue(NSApp.sendAction(pin.action!, to: pin.target, from: pin))
        XCTAssertEqual(first.isPinned, !closeFirst)
        XCTAssertFalse(second.isPinned)
        if !endBeforeAction { NotificationCenter.default.post(name: NSMenu.didEndTrackingNotification, object: root) }
        await nextTurn()
        XCTAssertEqual(Set(group.clientMenus.keys), [secondID], "discarded snapshots must be released after the action")
    }

    private func nextTurn() async {
        await withCheckedContinuation { continuation in DispatchQueue.main.async { continuation.resume() } }
    }

    func testProxyCommandKeepsItsTargetWhileTracking() async {
        await checkTarget(closeFirst: false, endBeforeAction: false)
    }

    func testProxyCommandDoesNotFallBackAfterTargetCloses() async {
        await checkTarget(closeFirst: true, endBeforeAction: false)
    }

    func testProxyActionAfterTrackingEndsStillUsesTheOldSnapshot() async {
        await checkTarget(closeFirst: false, endBeforeAction: true)
    }

    func testClosedTargetActionAfterTrackingEndsDoesNothing() async {
        await checkTarget(closeFirst: true, endBeforeAction: true)
    }

    func testRefreshUsesCapturedTargetAndIgnoresLateReplies() async {
        let first = controller(100), second = controller(101)
        first.window?.orderFrontRegardless()
        let saved = NSApp.mainMenu
        defer { NSApp.mainMenu = saved; first.close(); second.close() }
        let manager = DockProxyManager()
        manager.register(first, hostKey: "test:0", hostName: "Test")
        manager.register(second, hostKey: "test:0", hostName: "Test")
        let group = manager.groups[RemoteAppID(hostKey: "test:0", window: first.remoteWindow)]!
        let channel = ProxyChannel(socketPath: "/private/tmp/deskmelt-menu-test-unstarted.sock")
        group.channel = channel
        group.menus = (first.streamID, [], { _ in })
        let (firstID, firstSnapshot) = manager.deskMeltMenu(for: group)
        group.menus = (second.streamID, [], { _ in })
        manager.handle(.refreshMenu(source: .deskMelt, path: [], clientMenuID: firstID), from: channel)
        let refreshedID = group.clientMenus.keys.first { $0 != firstID }!
        let refreshed = group.clientMenus[refreshedID]!
        XCTAssertTrue(refreshed.target === first)
        let proxy = ProxyMenuBar()
        var chosenID: UUID?
        proxy.onChoose = { _, _, id in chosenID = id }
        proxy.install(remote: [], deskMelt: firstSnapshot.items, clientMenuID: firstID)
        proxy.update(source: .deskMelt, path: [], items: refreshed.items, clientMenuID: refreshedID, replacesClientMenuID: firstID)
        let pin = NSApp.mainMenu!.items.last!.submenu!.item(at: 4)!
        XCTAssertTrue(NSApp.sendAction(pin.action!, to: pin.target, from: pin))
        XCTAssertEqual(chosenID, refreshedID)
        let (secondID, secondSnapshot) = manager.deskMeltMenu(for: group)
        proxy.install(remote: [], deskMelt: secondSnapshot.items, clientMenuID: secondID)
        proxy.update(source: .deskMelt, path: [], items: refreshed.items, clientMenuID: UUID(), replacesClientMenuID: refreshedID)
        let secondPin = NSApp.mainMenu!.items.last!.submenu!.item(at: 4)!
        XCTAssertTrue(NSApp.sendAction(secondPin.action!, to: secondPin.target, from: secondPin))
        XCTAssertEqual(chosenID, secondID, "a late refresh must not rebind the replacement menu")
        first.close()
        manager.handle(.refreshMenu(source: .deskMelt, path: [], clientMenuID: firstID), from: channel)
        XCTAssertFalse(group.clientMenus.values.contains { $0.target === second && $0 !== secondSnapshot })
        manager.handle(.choose(source: .deskMelt, path: [MenuPathElement(index: 9, title: "Pin")], clientMenuID: UUID()), from: channel)
        XCTAssertFalse(second.isPinned)
        await nextTurn()
    }

    func testLocalIPCMenuGenerationsRoundTripAndLegacyPayloadDecodes() throws {
        let id = UUID(), replacement = UUID()
        let messages: [ProxyMessage] = [
            .setMenus(remote: [], deskMelt: [], clientMenuID: id),
            .refreshMenu(source: .deskMelt, path: [], clientMenuID: id),
            .updateMenu(source: .deskMelt, path: [], items: [], clientMenuID: replacement, replacesClientMenuID: id),
            .choose(source: .deskMelt, path: [], clientMenuID: id), .releaseClientMenus([id]),
        ]
        for message in messages {
            XCTAssertEqual(try JSONDecoder().decode(ProxyMessage.self, from: JSONEncoder().encode(message)), message)
        }
        let legacy = Data(#"{"choose":{"source":"deskMelt","path":[]}}"#.utf8)
        XCTAssertEqual(try JSONDecoder().decode(ProxyMessage.self, from: legacy), .choose(source: .deskMelt, path: []))
    }

    func testNestedRefreshDefersStructuralChangesAndRetainsTheSelectedGeneration() async {
        let saved = NSApp.mainMenu
        let proxy = ProxyMenuBar()
        defer {
            NotificationCenter.default.post(name: NSMenu.didEndTrackingNotification, object: nil)
            NSApp.mainMenu = saved
        }
        let firstID = UUID(), refreshedID = UUID(), pendingID = UUID()
        func items(_ name: String, checked: Bool = false) -> [RemoteMenuItem] {
            [RemoteMenuItem(index: 17, title: "Controller", children: [RemoteMenuItem(index: 0, title: name, isChecked: checked)])]
        }
        var chosenID: UUID?
        var released: Set<UUID> = []
        proxy.onChoose = { _, _, id in chosenID = id }
        proxy.onReleaseClientMenus = { released.formUnion($0) }
        proxy.install(remote: [], deskMelt: items("Profile"), clientMenuID: firstID)
        let root = NSApp.mainMenu!.items.last!.submenu!
        let profile = root.items[0].submenu!.items[0]
        NotificationCenter.default.post(name: NSMenu.didBeginTrackingNotification, object: root)
        proxy.menuWillOpen(root)
        proxy.update(source: .deskMelt, path: [], items: items("Profile", checked: true), clientMenuID: refreshedID,
                     replacesClientMenuID: firstID)
        XCTAssertEqual(profile.state, .on)
        proxy.update(source: .deskMelt, path: [], items: items("New profile"), clientMenuID: pendingID,
                     replacesClientMenuID: refreshedID)
        XCTAssertTrue(root.items[0].submenu!.items[0] === profile)
        proxy.menuDidClose(root)
        XCTAssertEqual(root.items[0].submenu!.items[0].title, "New profile")
        XCTAssertTrue(NSApp.sendAction(profile.action!, to: profile.target, from: profile))
        XCTAssertEqual(chosenID, refreshedID)
        await nextTurn()
        XCTAssertEqual(released, [firstID, refreshedID])
    }

    func testRemoteLazyMenuStillFillsInPlaceAndReleasesTheRemoteMenu() {
        let saved = NSApp.mainMenu
        let proxy = ProxyMenuBar()
        defer {
            NotificationCenter.default.post(name: NSMenu.didEndTrackingNotification, object: nil)
            NSApp.mainMenu = saved
        }
        let file = RemoteMenuItem(index: 0, title: "File", children: [])
        proxy.install(remote: [file], deskMelt: [], hasApplicationMenu: false)
        let menu = NSApp.mainMenu!.items[1].submenu!
        var requests: [[MenuPathElement]] = []
        proxy.onRefresh = { source, path, _ in if source == .remote { requests.append(path) } }
        NotificationCenter.default.post(name: NSMenu.didBeginTrackingNotification, object: menu)
        proxy.menuWillOpen(menu)
        XCTAssertEqual(menu.items.first?.title, "Loading…")
        let path = [MenuPathElement(index: 0, title: "File")]
        proxy.update(source: .remote, path: path, items: [RemoteMenuItem(index: 0, title: "Open")])
        XCTAssertTrue(proxy.isTracking)
        XCTAssertTrue(NSApp.mainMenu!.items[1].submenu === menu)
        XCTAssertEqual(menu.items.first?.title, "Open")
        XCTAssertEqual(requests, [path, []])
    }
}

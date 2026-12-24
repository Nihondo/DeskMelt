import AppKit
import DMProtocol
import DMClient
import XCTest

@MainActor
final class ClientMenuTests: XCTestCase {
    private func shape(_ menu: NSMenu) -> [String] {
        menu.items.flatMap { item in
            ["\(item.title)|\(item.isSeparatorItem)|\(item.isEnabled)|\(item.state.rawValue)|\(item.keyEquivalent)|\(item.keyEquivalentModifierMask.rawValue)"] + (item.submenu.map(shape) ?? [])
        }
    }

    func testMainAndProxyRenderExactlyTheSameMenu() {
        let saved = NSApplication.shared.mainMenu
        defer { NSApplication.shared.mainMenu = saved }
        for language in ["en", "ja"] {
            for state in [nil, ClientMenuController.WindowState(isPinned: true, isGhosted: true, isLocalInput: true)] {
                let items = ClientMenuController.items(window: state, gamepad: [RemoteMenuItem(index: 1000, title: "Send as Game Controller", isEnabled: false)], apps: [RemoteMenuItem(index: -1, title: "Server", isEnabled: false), RemoteMenuItem(index: 10000, title: "Notes")], language: language)
                let main = NSMenu()
                for item in items { main.addItem(ClientMenuController.shared.makeItem(item, path: [])) }
                let proxy = ProxyMenuBar()
                proxy.install(remote: [], deskMelt: items)
                XCTAssertEqual(shape(main), shape(NSApp.mainMenu!.items.last!.submenu!))
                XCTAssertEqual(items.filter { !$0.isSeparator }.map(\.index), [3, 12, 13, 9, 10, 11, 17, 0, 18, 1, 19, 20])
                XCTAssertFalse(items.contains { [4, 5, 6, 8].contains($0.index) })
                XCTAssertEqual(items.first?.isEnabled, state != nil)
            }
        }
    }

    /// G-103: "Show Widgets" (⌃⌥⌘G) is there only for a window whose server offers widgets, and the shortcut list names it.
    func testShowWidgetsComesOnlyFromAServerThatOffersThem() {
        let plain = ClientMenuController.items(window: .init(), gamepad: [], apps: [])
        XCTAssertFalse(plain.contains { $0.index == 22 })
        let items = ClientMenuController.items(window: .init(hasWidgets: true), gamepad: [], apps: [])
        XCTAssertEqual(items.filter { !$0.isSeparator }.map(\.index), [3, 12, 13, 9, 10, 11, 17, 22, 0, 18, 1, 19, 20])
        XCTAssertEqual(items.first { $0.index == 22 }?.keyEquivalent, "G")
        XCTAssertEqual(ClientMenuShortcuts.command(character: "g", modifiers: [.command, .control, .option]), 22)
        XCTAssertTrue(ClientMenuController.shortcutSections().flatMap(\.rows).contains { $0.keys == "⌃⌥⌘G" })
    }

    func testEmptyAppsDisableLaunchAndCheckedStatesMatchTheWindow() {
        let items = ClientMenuController.items(window: .init(isPinned: true, isGhosted: false, isLocalInput: true), gamepad: [], apps: [])
        XCTAssertFalse(items.first { $0.index == 18 }!.isEnabled)
        XCTAssertTrue(items.first { $0.index == 9 }!.isChecked)
        XCTAssertFalse(items.first { $0.index == 10 }!.isChecked)
        XCTAssertTrue(items.first { $0.index == 11 }!.isChecked)
    }

    func testMenuKeepsItsTargetAndDoesNotFallBackAfterItCloses() {
        func controller(_ id: UInt32) -> RemoteWindowController {
            RemoteWindowController(started: StreamStarted(streamID: id,
                window: WindowInfo(windowID: id, processID: 1, bundleID: nil, appName: "Test", title: "Test", frame: CGRect(x: 20, y: 30, width: 400, height: 300)),
                encoding: EncodingProfile(codec: .hevc, lowLatency: true, scale: .native, maxFrameRate: 60)), hostName: "Test", serverPlatform: .macOS)
        }
        let first = controller(100)
        let second = controller(101)
        first.window?.orderFrontRegardless()
        defer { first.close(); second.close() }
        let menu = ClientMenuController.shared
        let snapshot = menu.makeSnapshot(target: first)
        RemoteWindowOptions.shared.becameKey(second)
        let path = [MenuPathElement(index: 9, title: "")]
        menu.perform(path, snapshot: snapshot)
        XCTAssertTrue(first.isPinned)
        XCTAssertFalse(second.isPinned)
        first.close()
        menu.perform(path, snapshot: snapshot)
        XCTAssertFalse(second.isPinned)
    }

    func testTrailingMenuSurvivesAReplacementMainMenu() async {
        let saved = NSApplication.shared.mainMenu
        defer { NSApplication.shared.mainMenu = saved }
        let manager = ConnectionManager(platform: MacClientPlatform())
        var keyWindow: NSWindow?
        let controller = ClientMenuController(keyWindow: { keyWindow })
        let remote = remoteController(120)
        remote.window?.orderFrontRegardless()
        let main = NSWindow(contentRect: NSRect(x: 10, y: 10, width: 400, height: 300),
                            styleMask: [.titled, .closable], backing: .buffered, defer: false)
        main.isReleasedWhenClosed = false
        main.title = "DeskMelt"
        defer { remote.close(); main.close() }
        keyWindow = main
        NSApp.mainMenu = NSMenu()
        controller.start(manager: manager)
        await settleMenus()
        XCTAssertFalse(hasClientMenu, "The server list must not have the additional DeskMelt menu")
        keyWindow = remote.window
        NotificationCenter.default.post(name: NSWindow.didBecomeKeyNotification, object: keyWindow)
        await settleMenus()
        XCTAssertTrue(hasClientMenu)
        let replacement = NSMenu()
        let standard = NSMenuItem(title: "Application", action: nil, keyEquivalent: "")
        standard.submenu = NSMenu()
        replacement.addItem(standard)
        NSApp.mainMenu = replacement
        await settleMenus()
        XCTAssertEqual(replacement.items.filter { $0.identifier == ClientMenuShortcuts.menuIdentifier }.count, 1)
        XCTAssertEqual(replacement.items.last?.identifier, ClientMenuShortcuts.menuIdentifier)
        replacement.items.last?.submenu?.update()
        XCTAssertEqual(replacement.items.last?.submenu?.items.filter { !$0.isSeparatorItem }.count, 12)
        XCTAssertTrue(replacement.items.first === standard)
        main.title = "Settings"
        keyWindow = main
        NotificationCenter.default.post(name: NSWindow.didBecomeKeyNotification, object: keyWindow)
        await settleMenus()
        XCTAssertFalse(hasClientMenu, "Settings must keep only the standard application menu")
        XCTAssertTrue(replacement.items.first === standard)
        keyWindow = remote.window
        NotificationCenter.default.post(name: NSWindow.didBecomeKeyNotification, object: keyWindow)
        await settleMenus()
        XCTAssertTrue(hasClientMenu)
        remote.close()
        await settleMenus()
        XCTAssertFalse(hasClientMenu)
        withExtendedLifetime(controller) {}
    }

    func testClientMenuVisibilityWaitsForTrackingAndKeepsTheOriginalTarget() async throws {
        let saved = NSApplication.shared.mainMenu
        defer { NSApp.mainMenu = saved }
        let manager = ConnectionManager(platform: MacClientPlatform())
        var keyWindow: NSWindow?
        let controller = ClientMenuController(keyWindow: { keyWindow })
        let remote = remoteController(121)
        remote.window?.orderFrontRegardless()
        let main = NSWindow(contentRect: NSRect(x: 10, y: 10, width: 400, height: 300),
                            styleMask: [.titled, .closable], backing: .buffered, defer: false)
        main.isReleasedWhenClosed = false
        defer { remote.close(); main.close() }
        NSApp.mainMenu = NSMenu()
        keyWindow = remote.window
        controller.start(manager: manager)
        await settleMenus()
        let menu = try XCTUnwrap(NSApp.mainMenu?.items.first { $0.identifier == ClientMenuShortcuts.menuIdentifier }?.submenu)
        menu.update()
        let pin = try XCTUnwrap(menu.items.first { ($0.representedObject as? [MenuPathElement])?.first?.index == 9 })
        let wasPinned = remote.isPinned
        let center = NotificationCenter.default
        center.post(name: NSMenu.didBeginTrackingNotification, object: NSApp.mainMenu)
        keyWindow = main
        center.post(name: NSWindow.didBecomeKeyNotification, object: keyWindow)
        await settleMenus()
        XCTAssertTrue(hasClientMenu, "Changing the bar during tracking would break the open menu")
        center.post(name: NSMenu.didEndTrackingNotification, object: NSApp.mainMenu)
        // AppKit dispatches the chosen action after didEndTracking, before the queued visibility update.
        XCTAssertTrue(NSApp.sendAction(try XCTUnwrap(pin.action), to: pin.target, from: pin))
        XCTAssertNotEqual(remote.isPinned, wasPinned)
        await settleMenus()
        XCTAssertFalse(hasClientMenu)
        let proxy = ProxyMenuBar()
        proxy.install(remote: [], deskMelt: controller.makeSnapshot(target: remote).items)
        XCTAssertEqual(NSApp.mainMenu?.items.last?.title, "DeskMelt", "A proxy keeps its independent menu")
        withExtendedLifetime(controller) {}
    }

    private var hasClientMenu: Bool {
        NSApp.mainMenu?.items.contains { $0.identifier == ClientMenuShortcuts.menuIdentifier && !$0.isHidden } == true
    }

    private func settleMenus() async {
        await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
            DispatchQueue.main.async { DispatchQueue.main.async { continuation.resume() } }
        }
    }

    private func remoteController(_ id: UInt32) -> RemoteWindowController {
        RemoteWindowController(started: StreamStarted(streamID: id,
            window: WindowInfo(windowID: id, processID: 1, bundleID: nil, appName: "Test", title: "Test",
                               frame: CGRect(x: 20, y: 30, width: 400, height: 300)),
            encoding: EncodingProfile(codec: .hevc, lowLatency: true, scale: .native, maxFrameRate: 60)),
            hostName: "Test", serverPlatform: .macOS)
    }

    func testStatisticsShortcutIgnoresCapsLockButRequiresExactlyTheReservedChord() {
        XCTAssertEqual(ClientMenuShortcuts.command(character: "W", modifiers: [.control, .option, .command]), 3)
        XCTAssertTrue(ClientMenuShortcuts.isStatisticsShortcut(character: "i", modifiers: [.control, .option, .command, .capsLock]))
        XCTAssertFalse(ClientMenuShortcuts.isStatisticsShortcut(character: "i", modifiers: [.control, .option]))
        XCTAssertFalse(ClientMenuShortcuts.isStatisticsShortcut(character: "i", modifiers: [.control, .option, .command, .shift]))
        XCTAssertFalse(ClientMenuShortcuts.isStatisticsShortcut(character: "x", modifiers: [.control, .option, .command]))
    }
}

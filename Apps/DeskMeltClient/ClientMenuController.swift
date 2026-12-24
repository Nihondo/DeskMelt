import AppKit
import DMClient
import DMClientUI
import DMLocalization
import DMProtocol
import Foundation

/// One definition and dispatcher for DeskMelt's own menu, whether the client or a Dock proxy owns the menu bar.
@MainActor
final class ClientMenuController: NSObject, NSMenuDelegate {
    static let shared = ClientMenuController()

    final class Snapshot {
        weak var target: RemoteWindowController?
        let items: [RemoteMenuItem]
        let profiles: [Int: UUID]
        init(target: RemoteWindowController?, items: [RemoteMenuItem], profiles: [Int: UUID] = [:]) {
            self.target = target
            self.items = items
            self.profiles = profiles
        }
    }

    struct WindowState {
        var isPinned = false
        var isGhosted = false
        var isLocalInput = false
        /// The window's server offers its desktop widgets (G-102): only then is "Show Widgets" in the menu.
        var hasWidgets = false
    }

    private weak var manager: ConnectionManager?
    private let shortcuts = ClientMenuShortcuts()
    private var root: NSMenuItem?
    private var snapshot: Snapshot?
    private var observation: NSKeyValueObservation?
    private var restoreScheduled = false
    private var isTracking = false
    private var launchIDs: [String: Int] = [:]
    private var launches: [Int: (hostKey: String, bundleID: String)] = [:]
    private let keyWindow: () -> NSWindow?

    init(keyWindow: @escaping () -> NSWindow? = { NSApplication.shared.keyWindow }) {
        self.keyWindow = keyWindow
        super.init()
    }

    private var target: RemoteWindowController? {
        let target = keyWindow()?.windowController as? RemoteWindowController
        return target?.isOpen == true ? target : nil
    }

    func start(manager: ConnectionManager) {
        guard self.manager == nil else { return }
        self.manager = manager
        shortcuts.start { [weak self] command in
            guard let self else { return }
            self.perform([MenuPathElement(index: command, title: "")], snapshot: self.makeSnapshot(target: self.target))
        }
        observation = NSApplication.shared.observe(\.mainMenu, options: [.initial]) { [weak self] _, _ in
            MainActor.assumeIsolated { self?.scheduleRestore() }
        }
        let center = NotificationCenter.default
        for name in [NSWindow.didBecomeKeyNotification, NSWindow.didResignKeyNotification, NSWindow.willCloseNotification] {
            center.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.scheduleRestore() }
            }
        }
        for name in [NSMenu.didAddItemNotification, NSMenu.didRemoveItemNotification, NSMenu.didChangeItemNotification] {
            center.addObserver(forName: name, object: nil, queue: .main) { [weak self] note in
                let menuID = (note.object as? NSMenu).map(ObjectIdentifier.init)
                MainActor.assumeIsolated {
                    if menuID == NSApp.mainMenu.map(ObjectIdentifier.init) { self?.scheduleRestore() }
                }
            }
        }
        center.addObserver(forName: NSMenu.didBeginTrackingNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.isTracking = true }
        }
        center.addObserver(forName: NSMenu.didEndTrackingNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated {
                self?.isTracking = false
                self?.scheduleRestore()
            }
        }
    }

    private func scheduleRestore() {
        guard !restoreScheduled else { return }
        restoreScheduled = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.restoreScheduled = false
            guard !self.isTracking, let menu = NSApp.mainMenu else { return }
            guard self.target != nil else {
                if let root = self.root { root.menu?.removeItem(root) }
                self.snapshot = nil
                return
            }
            if self.root == nil {
                let item = NSMenuItem(title: "DeskMelt", action: nil, keyEquivalent: "")
                item.identifier = ClientMenuShortcuts.menuIdentifier
                let submenu = NSMenu(title: "DeskMelt")
                submenu.delegate = self
                submenu.autoenablesItems = false
                item.submenu = submenu
                self.root = item
                self.menuNeedsUpdate(submenu)
            }
            guard let root = self.root else { return }
            if menu.items.last === root, !root.isHidden { return }
            root.menu?.removeItem(root)
            root.isHidden = false
            menu.addItem(root)
        }
    }

    /// Pure menu structure, shared by local rendering and the proxy payload.
    static func items(window: WindowState?, gamepad: [RemoteMenuItem], apps: [RemoteMenuItem], language: String? = nil) -> [RemoteMenuItem] {
        let hasWindow = window != nil
        func item(_ id: Int, _ title: String.LocalizationValue, key: String = "", enabled: Bool = true,
                  checked: Bool = false, children: [RemoteMenuItem]? = nil) -> RemoteMenuItem {
            RemoteMenuItem(index: id, title: L10n.text(title, language: language), isEnabled: enabled, isChecked: checked,
                           keyEquivalent: key, keyModifiers: 6, children: children)
        }
        func separator(_ id: Int) -> RemoteMenuItem { RemoteMenuItem(index: id, title: "", isSeparator: true) }
        return [
            item(3, "Stop Viewing Window", key: "W", enabled: hasWindow),
            item(12, "Copy Window Picture", key: "C", enabled: hasWindow),
            item(13, "Save Window Picture", key: "S", enabled: hasWindow), separator(14),
            item(9, "Keep Window on Top", key: "T", enabled: hasWindow, checked: window?.isPinned == true),
            item(10, "Fade Window While Inactive", enabled: hasWindow, checked: window?.isGhosted == true), separator(15),
            item(11, "Use This Mac's Input Method", key: "J", enabled: hasWindow, checked: window?.isLocalInput == true),
            item(17, "Game Controller", enabled: hasWindow, children: gamepad), separator(16),
        ] + (window?.hasWidgets == true ? [item(22, "Show Widgets", key: "G")] : []) + [
            item(0, "Show Servers"), item(18, "Launch App", enabled: apps.contains { $0.isEnabled }, children: apps),
            separator(2), item(1, "Settings…"),
            separator(21), item(19, "Show Tutorial…"), item(20, "Shortcuts"),
        ]
    }

    /// The shortcut sheet (G-76): the DeskMelt menu's own shortcuts, read from `items`, and the statistics shortcut that no
    /// menu item shows (`ClientMenuShortcuts`).
    static func shortcutSections() -> [ShortcutSheetSection] {
        let state = WindowState(isPinned: false, isGhosted: false, isLocalInput: false, hasWidgets: true)
        let rows = items(window: state, gamepad: [], apps: []).filter { !$0.keyEquivalent.isEmpty }.map {
            ShortcutSheetSection.Row(keys: "⌃⌥⌘" + $0.keyEquivalent.uppercased(), action: $0.title,
                                     caps: [["⌃", "⌥", "⌘", $0.keyEquivalent.uppercased()]])
        } + [ShortcutSheetSection.Row(keys: "⌃⌥⌘I", action: L10n.text("Show or Hide Statistics"), caps: [["⌃", "⌥", "⌘", "I"]])]
        return [ShortcutSheetSection(title: L10n.text("DeskMelt Menu"), rows: rows)]
    }

    /// The connection of the window's server when it offers its desktop widgets.
    private func widgetConnection(of target: RemoteWindowController) -> HostConnection? {
        guard let connection = manager?.connection(hostKey: target.hostKey), connection.supportsWidgets else { return nil }
        return connection
    }

    func makeSnapshot(target: RemoteWindowController?) -> Snapshot {
        let target = target?.isOpen == true ? target : nil
        let state = target.map {
            WindowState(isPinned: $0.isPinned, isGhosted: $0.isGhostedWhenInactive, isLocalInput: $0.isLocalInputEnabled,
                        hasWidgets: widgetConnection(of: $0) != nil)
        }
        let forwarder = GamepadForwarder.shared
        let window = target?.windowOptionsOwner.remoteWindow
        let gamepad = [
            RemoteMenuItem(index: 1000, title: L10n.text("Send as Game Controller"), isEnabled: target?.gamepadOutput != nil,
                           isChecked: target?.gamepadOutput != nil && window.map { forwarder.sendsAsController(for: $0) } == true),
            RemoteMenuItem(index: 1001, title: "", isSeparator: true),
        ] + forwarder.profiles.enumerated().map { index, profile in
            RemoteMenuItem(index: index, title: KeyPaletteText.name(of: profile), isChecked: window.map { forwarder.profile(for: $0).id } == profile.id)
        }
        var apps: [RemoteMenuItem] = []
        for connection in manager?.connections ?? [] where connection.state == .connected && !connection.apps.isEmpty {
            apps.append(RemoteMenuItem(index: -1, title: connection.displayName, isEnabled: false))
            for app in connection.sortedApps(connection.apps) {
                let key = "\(connection.hostKey)|\(app.bundleID)"
                let id = launchIDs[key] ?? 10000 + launchIDs.count
                launchIDs[key] = id
                launches[id] = (connection.hostKey, app.bundleID)
                apps.append(RemoteMenuItem(index: id, title: app.name, isEnabled: !connection.launchingApps.contains(app.bundleID)))
            }
        }
        return Snapshot(target: target, items: Self.items(window: state, gamepad: gamepad, apps: apps),
                        profiles: Dictionary(uniqueKeysWithValues: forwarder.profiles.enumerated().map { ($0.offset, $0.element.id) }))
    }

    func perform(_ path: [MenuPathElement], snapshot: Snapshot?) {
        guard let first = path.first else { return }
        // Kept for the statistics shortcut; no visible menu item uses this command.
        if first.index == 4, let manager {
            manager.setStatisticsVisible(!manager.settings.showsStatistics)
            return
        }
        // ⌃⌥⌘G again while the widgets are up (the panel is key, so no remote window is the target): they go.
        if first.index == 22, WidgetPanelController.shared.isShown {
            WidgetPanelController.shared.close()
            return
        }
        guard let snapshot else { return }
        var items = snapshot.items
        var selected: RemoteMenuItem?
        for step in path {
            guard let item = items.first(where: { $0.index == step.index }), item.isEnabled else { return }
            selected = item
            items = item.children ?? []
        }
        guard selected?.children == nil else { return }
        if first.index == 0 { DockProxyManager.shared.commands.showServers(); return }
        if first.index == 1 { DockProxyManager.shared.commands.showSettings(); return }
        if first.index == 19 { DockProxyManager.shared.commands.showWelcome(); return }
        if first.index == 20 { DockProxyManager.shared.commands.showShortcuts(); return }
        if first.index == 18, let id = path.last?.index, let launch = launches[id],
           let connection = manager?.connections.first(where: { $0.hostKey == launch.hostKey && $0.state == .connected }),
           let app = connection.apps.first(where: { $0.bundleID == launch.bundleID }), !connection.launchingApps.contains(app.bundleID) {
            connection.launch(app)
            return
        }
        guard let target = snapshot.target, target.isOpen else { return }
        switch first.index {
        case 3: target.close()
        case 9: target.setPinned(!target.isPinned)
        case 10: target.setGhostedWhenInactive(!target.isGhostedWhenInactive)
        case 11: target.setLocalInput(!target.isLocalInputEnabled)
        case 22:
            guard let connection = widgetConnection(of: target) else { return }
            WidgetPanelController.shared.toggle(connection: connection, over: target.window)
        case 12: target.copyScreenshot()
        case 13: target.saveScreenshot()
        case 17:
            guard path.count == 2 else { return }
            let forwarder = GamepadForwarder.shared
            let window = target.windowOptionsOwner.remoteWindow
            if path[1].index == 1000 {
                if target.gamepadOutput != nil { forwarder.setSendsAsController(!forwarder.sendsAsController(for: window), for: window) }
            } else if let profileID = snapshot.profiles[path[1].index], forwarder.profiles.contains(where: { $0.id == profileID }) {
                forwarder.choose(profileID, for: window)
            }
        default: break
        }
    }

    func menuWillOpen(_ menu: NSMenu) {
        menuNeedsUpdate(menu)
    }

    func menuNeedsUpdate(_ menu: NSMenu) {
        guard menu === root?.submenu else { return }
        let snapshot = makeSnapshot(target: target)
        self.snapshot = snapshot
        menu.removeAllItems()
        for item in snapshot.items { menu.addItem(makeItem(item, path: [])) }
    }

    func makeItem(_ remote: RemoteMenuItem, path: [MenuPathElement]) -> NSMenuItem {
        if remote.isSeparator { return .separator() }
        let path = path + [MenuPathElement(index: remote.index, title: remote.title)]
        let item = NSMenuItem(title: remote.title, action: #selector(choose(_:)), keyEquivalent: "")
        item.target = self
        item.representedObject = path
        item.isEnabled = remote.isEnabled
        item.state = remote.isChecked ? .on : .off
        item.applyKeyEquivalent(of: remote)
        if let children = remote.children {
            let submenu = NSMenu(title: remote.title)
            submenu.autoenablesItems = false
            for child in children { submenu.addItem(makeItem(child, path: path)) }
            item.submenu = submenu
            item.action = nil
        }
        return item
    }

    @objc private func choose(_ item: NSMenuItem) {
        guard let path = item.representedObject as? [MenuPathElement] else { return }
        perform(path, snapshot: snapshot)
    }
}

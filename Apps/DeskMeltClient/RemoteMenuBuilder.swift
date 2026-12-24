import AppKit
import DMLocalization
import DMProtocol

/// Shows the menus of the remote app whose window is key in the local menu bar (R5). They are inserted after
/// DeskMelt's application menu while the window is key; DeskMelt's own standard menus (File, Edit, …) are hidden
/// meanwhile so they do not appear twice. DeskMelt's application menu and trailing client-command menu stay.
///
/// Key equivalents are only displayed: while a remote window is key, keys go to the server through
/// `KeyboardForwarder`, so these items are never triggered by the keyboard locally.
@MainActor
final class RemoteMenuBuilder: NSObject, NSMenuDelegate {
    typealias Sender = (ControlMessage) -> Void

    static let shared = RemoteMenuBuilder()

    private var owner: ObjectIdentifier?
    private var streamID: UInt32 = 0
    private var send: Sender?
    private var insertedItems: [NSMenuItem] = []
    private var hiddenItems: [NSMenuItem] = []
    /// Path of each remote menu, so that opening it can ask the server for its current state.
    private var pathsByMenu: [ObjectIdentifier: [MenuPathElement]] = [:]
    private var menusByPath: [[MenuPathElement]: NSMenu] = [:]
    private var openMenus: Set<ObjectIdentifier> = []
    private var loading: Set<ObjectIdentifier> = []
    private var pendingUpdates: [[MenuPathElement]: [RemoteMenuItem]] = [:]
    private var isTracking = false
    private var openedOnDemand = false
    /// Menus asked for and not answered yet (on-demand servers): the server's open menu is let go once all are in.
    private var outstanding: Set<[MenuPathElement]> = []
    private var didChooseItem = false
    /// The server reads a menu only while it is open (Windows): an unread menu shows a placeholder, and ending menu
    /// tracking is reported so that the server closes what it opened.
    private var opensOnDemand = false
    private var mainMenuObservation: NSKeyValueObservation?
    private var isRestoreScheduled = false

    override init() {
        super.init()
        let center = NotificationCenter.default
        // SwiftUI rebuilds the main menu when menu state changes (settings, …) and drops what was
        // inserted: put the remote menus back. Our own inserts and removals post these too; `restoreIfNeeded` does
        // nothing when everything is still in place, so they end there.
        for name in [NSMenu.didAddItemNotification, NSMenu.didRemoveItemNotification, NSMenu.didChangeItemNotification] {
            center.addObserver(forName: name, object: nil, queue: .main) { [weak self] note in
                let menuID = (note.object as? NSMenu).map(ObjectIdentifier.init)
                MainActor.assumeIsolated {
                    guard let self, !self.insertedItems.isEmpty, let menuID,
                          NSApp.mainMenu.map(ObjectIdentifier.init) == menuID else { return }
                    self.scheduleRestore()
                }
            }
        }
        mainMenuObservation = NSApplication.shared.observe(\.mainMenu, options: []) { [weak self] _, _ in
            MainActor.assumeIsolated {
                guard let self, !self.insertedItems.isEmpty else { return }
                self.scheduleRestore()
            }
        }
        center.addObserver(forName: NSMenu.didBeginTrackingNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated {
                self?.isTracking = true
                self?.openedOnDemand = false
                self?.didChooseItem = false
            }
        }
        center.addObserver(forName: NSMenu.didEndTrackingNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.endTracking() }
        }
    }

    /// Checks once per run loop turn, after SwiftUI has finished changing the menu.
    private func scheduleRestore() {
        guard !isRestoreScheduled else { return }
        isRestoreScheduled = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.isRestoreScheduled = false
            self.restoreIfNeeded()
        }
    }

    /// Puts the remote menus back into the main menu and hides DeskMelt's own menus again if a rebuild undid either.
    /// The menus themselves are kept, so what the server last sent and any pending updates stay as they are. Not while a
    /// menu is open: changing the menu bar then would break AppKit's tracking, and the end of tracking checks again.
    private func restoreIfNeeded() {
        guard !insertedItems.isEmpty, let mainMenu = NSApp.mainMenu else { return }
        guard !isTracking else { return }
        let isIntact = insertedItems.enumerated().allSatisfy { offset, item in
            item.menu === mainMenu && mainMenu.index(of: item) == 1 + offset
        }
        let visibleOthers = mainMenu.items.dropFirst().filter { item in
            item.identifier != ClientMenuShortcuts.menuIdentifier && !item.isHidden && !insertedItems.contains { $0 === item }
        }
        if isIntact, visibleOthers.isEmpty { return }
        insertedItems.forEach { $0.menu?.removeItem($0) }
        let newlyHidden = mainMenu.items.dropFirst().filter { !$0.isHidden && $0.identifier != ClientMenuShortcuts.menuIdentifier }
        newlyHidden.forEach { $0.isHidden = true }
        hiddenItems.append(contentsOf: newlyHidden)
        for (offset, item) in insertedItems.enumerated() {
            mainMenu.insertItem(item, at: min(1 + offset, mainMenu.items.count))
        }
    }

    private func endTracking() {
        isTracking = false
        scheduleRestore()
        openMenus.removeAll()
        loading.removeAll()
        outstanding.removeAll()
        let shouldClose = opensOnDemand && openedOnDemand
        openedOnDemand = false
        let streamID = self.streamID
        let send = self.send
        guard shouldClose else { return }
        // AppKit posts didEndTracking before dispatching the chosen item's action: wait one turn so `choose` can
        // suppress a redundant close (pressing an item already collapses the server's held menu).
        DispatchQueue.main.async { [weak self] in
            guard let self, !self.isTracking, !self.didChooseItem else { return }
            send?(.refreshMenu(streamID: streamID, path: []))
        }
    }

    func install(_ menus: [RemoteMenuItem], streamID: UInt32, owner: AnyObject, opensOnDemand: Bool = false,
                 send: @escaping Sender) {
        removeRemoteMenus()
        self.opensOnDemand = opensOnDemand
        guard let mainMenu = NSApp.mainMenu else { return }
        self.owner = ObjectIdentifier(owner)
        self.streamID = streamID
        self.send = send
        hiddenItems = mainMenu.items.dropFirst().filter { !$0.isHidden && $0.identifier != ClientMenuShortcuts.menuIdentifier }
        hiddenItems.forEach { $0.isHidden = true }
        for (offset, menu) in menus.enumerated() {
            let item = makeItem(menu, path: [])
            mainMenu.insertItem(item, at: 1 + offset)
            insertedItems.append(item)
        }
    }

    /// Removes the remote menus if `owner` installed them (the window resigned key or closed).
    func uninstall(owner: AnyObject) {
        guard self.owner == ObjectIdentifier(owner) else { return }
        removeRemoteMenus()
    }

    /// Gives the items of a menu their current state. Rebuilding an open menu (`removeAllItems`) breaks AppKit's
    /// tracking, so if the structure matches we update enabled/checked states in place, and otherwise wait until close.
    /// A menu showing only its initial loading placeholder is filled at once.
    func update(streamID: UInt32, path: [MenuPathElement], items: [RemoteMenuItem]) {
        guard streamID == self.streamID else { return }
        outstanding.remove(path)
        defer { releaseRemoteMenuIfIdle() }
        guard let menu = menusByPath[path] else { return }
        if openMenus.contains(ObjectIdentifier(menu)), !menu.items.isEmpty, !loading.contains(ObjectIdentifier(menu)) {
            if !menu.applyStatesInPlace(from: items) {
                pendingUpdates[path] = items
            }
            return
        }
        fill(menu, with: items, path: path)
    }

    /// An on-demand server (Windows) opens a menu on its screen to read it. Once everything asked for is here, let it go
    /// instead of leaving it open until the menu is closed here (choosing an item expands what it needs again).
    private func releaseRemoteMenuIfIdle() {
        guard opensOnDemand, openedOnDemand, outstanding.isEmpty else { return }
        openedOnDemand = false
        send?(.refreshMenu(streamID: streamID, path: []))
    }

    private func removeRemoteMenus() {
        if opensOnDemand, openedOnDemand {
            openedOnDemand = false
            send?(.refreshMenu(streamID: streamID, path: []))
        }
        // SwiftUI rebuilds the main menu when menu state changes (e.g. settings), which drops the inserted
        // items; removing an item from a menu it is no longer in raises an exception.
        insertedItems.forEach { $0.menu?.removeItem($0) }
        insertedItems.removeAll()
        hiddenItems.forEach { $0.isHidden = false }
        hiddenItems.removeAll()
        pathsByMenu.removeAll()
        menusByPath.removeAll()
        openMenus.removeAll()
        loading.removeAll()
        pendingUpdates.removeAll()
        outstanding.removeAll()
        owner = nil
        send = nil
    }

    private func makeItem(_ remote: RemoteMenuItem, path: [MenuPathElement]) -> NSMenuItem {
        if remote.isSeparator { return .separator() }
        let itemPath = path + [MenuPathElement(index: remote.index, title: remote.title)]
        let item = NSMenuItem(title: remote.title, action: #selector(choose(_:)), keyEquivalent: "")
        item.target = self
        item.representedObject = itemPath
        item.applyState(of: remote)
        if let children = remote.children {
            let submenu = NSMenu(title: remote.title)
            submenu.autoenablesItems = false
            submenu.delegate = self
            pathsByMenu[ObjectIdentifier(submenu)] = itemPath
            menusByPath[itemPath] = submenu
            fill(submenu, with: children, path: itemPath)
            item.submenu = submenu
            item.action = nil
        }
        return item
    }

    private func fill(_ menu: NSMenu, with items: [RemoteMenuItem], path: [MenuPathElement]) {
        loading.remove(ObjectIdentifier(menu))
        menu.items.compactMap(\.submenu).forEach(forget)
        menu.removeAllItems()
        items.forEach { menu.addItem(makeItem($0, path: path)) }
    }

    /// Drops a submenu that is being replaced, and its own submenus, from the lookup tables.
    private func forget(_ menu: NSMenu) {
        if let path = pathsByMenu.removeValue(forKey: ObjectIdentifier(menu)) { menusByPath[path] = nil }
        menu.items.compactMap(\.submenu).forEach(forget)
    }

    @objc private func choose(_ sender: NSMenuItem) {
        guard let path = sender.representedObject as? [MenuPathElement] else { return }
        didChooseItem = true
        send?(.pressMenuItem(streamID: streamID, path: path))
    }

    // MARK: NSMenuDelegate

    func menuWillOpen(_ menu: NSMenu) {
        // AppKit's Accessibility inspection (`-[NSMenu _openForInspection:]`) simulates opening every top-level menu on
        // app activation without entering menu tracking; ignore it so remote menus never flash open on Windows.
        guard isTracking else { return }
        openMenus.insert(ObjectIdentifier(menu))
        guard let path = pathsByMenu[ObjectIdentifier(menu)] else { return }
        if opensOnDemand {
            openedOnDemand = true
            outstanding.insert(path)
        }
        if opensOnDemand, menu.items.isEmpty {
            menu.addItem(Self.loadingItem())
            loading.insert(ObjectIdentifier(menu))
        }
        send?(.refreshMenu(streamID: streamID, path: path))
    }

    func menuDidClose(_ menu: NSMenu) {
        guard openMenus.remove(ObjectIdentifier(menu)) != nil else { return }
        guard let path = pathsByMenu[ObjectIdentifier(menu)] else { return }
        if let items = pendingUpdates.removeValue(forKey: path) {
            fill(menu, with: items, path: path)
        }
        guard opensOnDemand else { return }
        loading.remove(ObjectIdentifier(menu))
    }

    private static func loadingItem() -> NSMenuItem {
        let item = NSMenuItem(title: L10n.text("Loading…"), action: nil, keyEquivalent: "")
        item.isEnabled = false
        return item
    }
}

import AppKit
import DMProtocol

/// The proxy's menu bar: the remote app's application menu fills the proxy's own (named "<app> (<server>)"), its
/// other menus follow, and DeskMelt's commands come last. The menu bar is the proxy's while DeskMelt is active,
/// because DeskMelt is an accessory app then (S10).
@MainActor
final class ProxyMenuBar: NSObject, NSMenuDelegate {

    /// Asks DeskMelt for the current state of a menu (`updateMenu` answers).
    var onRefresh: ((ProxyMenuSource, [MenuPathElement], UUID?) -> Void)?
    var onChoose: ((ProxyMenuSource, [MenuPathElement], UUID?) -> Void)?
    var onReleaseClientMenus: (([UUID]) -> Void)?

    private struct MenuPath: Hashable {
        let source: ProxyMenuSource
        let path: [MenuPathElement]
    }

    private var pathsByMenu: [ObjectIdentifier: MenuPath] = [:]
    private var menusByPath: [MenuPath: NSMenu] = [:]
    private var clientMenuIDsByMenu: [ObjectIdentifier: UUID] = [:]
    private var knownClientMenuIDs: Set<UUID> = []
    private var releaseScheduled = false
    private struct Menus: Equatable {
        var remote: [RemoteMenuItem]
        var deskMelt: [RemoteMenuItem]
        var hasApplicationMenu: Bool
        var loadingTitle: String
        /// Fills the first menu when the server has none (`hasApplicationMenu` false).
        var application: [RemoteMenuItem]
        var clientMenuID: UUID?
    }

    private var installed: Menus?
    /// Menus that arrived while a menu was open; replacing the main menu would close it.
    private var pending: Menus?
    private(set) var isTracking = false
    /// Menus whose placeholder "Loading…" item stands in until the server's items arrive.
    private var loading: Set<ObjectIdentifier> = []
    private var openMenus: Set<ObjectIdentifier> = []
    private struct Update {
        let items: [RemoteMenuItem]
        let clientMenuID: UUID?
    }
    private var pendingUpdates: [MenuPath: Update] = [:]
    private var openedRemoteOnDemand = false
    /// Remote menus asked for and not answered yet (on-demand servers): the server's open menu is let go once all are in.
    private var outstanding: Set<MenuPath> = []
    private var didChooseRemoteItem = false
    /// The user closed the menus.
    var onEndTracking: (() -> Void)?

    override init() {
        super.init()
        let center = NotificationCenter.default
        center.addObserver(forName: NSMenu.didBeginTrackingNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated {
                self?.isTracking = true
                self?.openedRemoteOnDemand = false
                self?.didChooseRemoteItem = false
            }
        }
        center.addObserver(forName: NSMenu.didEndTrackingNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.endTracking() }
        }
    }

    private func endTracking() {
        isTracking = false
        openMenus.removeAll()
        loading.removeAll()
        outstanding.removeAll()
        let shouldCloseRemote = openedRemoteOnDemand
        openedRemoteOnDemand = false
        if let pending {
            self.pending = nil
            install(remote: pending.remote, deskMelt: pending.deskMelt, hasApplicationMenu: pending.hasApplicationMenu,
                    loadingTitle: pending.loadingTitle, applicationMenu: pending.application, clientMenuID: pending.clientMenuID)
        }
        onEndTracking?()
        guard shouldCloseRemote else { return }
        // AppKit posts didEndTracking before dispatching the chosen item's action: wait one turn so `choose` can
        // suppress a redundant close (pressing an item already collapses the server's held menu).
        DispatchQueue.main.async { [weak self] in
            guard let self, !self.isTracking, !self.didChooseRemoteItem else { return }
            self.onRefresh?(.remote, [], nil)
        }
    }

    func install(remote: [RemoteMenuItem], deskMelt: [RemoteMenuItem], hasApplicationMenu: Bool = true,
                 loadingTitle: String = "Loading…", applicationMenu: [RemoteMenuItem] = [], clientMenuID: UUID? = nil) {
        remember(clientMenuID)
        defer { scheduleReleases() }
        let menus = Menus(remote: remote, deskMelt: deskMelt, hasApplicationMenu: hasApplicationMenu,
                          loadingTitle: loadingTitle, application: applicationMenu, clientMenuID: clientMenuID)
        guard installed != menus else { return }
        guard !isTracking else {
            pending = menus
            return
        }
        installed = menus
        pendingUpdates.removeAll()
        pathsByMenu.removeAll()
        menusByPath.removeAll()
        clientMenuIDsByMenu.removeAll()
        let main = NSMenu()
        let appItem = NSMenuItem()
        let appMenu = NSMenu()
        if hasApplicationMenu, let first = remote.first, let children = first.children {
            register(appMenu, MenuPath(source: .remote, path: [MenuPathElement(index: first.index, title: first.title)]))
            fill(appMenu, with: children, source: .remote, path: [MenuPathElement(index: first.index, title: first.title)])
        } else if !hasApplicationMenu, !applicationMenu.isEmpty {
            register(appMenu, MenuPath(source: .application, path: []))
            fill(appMenu, with: applicationMenu, source: .application, path: [])
        }
        appItem.submenu = appMenu
        main.addItem(appItem)
        for menu in remote.dropFirst(hasApplicationMenu ? 1 : 0) where !menu.isSeparator {
            main.addItem(makeItem(menu, source: .remote, path: []))
        }
        let deskMeltItem = NSMenuItem(title: "DeskMelt", action: nil, keyEquivalent: "")
        let deskMeltMenu = NSMenu(title: "DeskMelt")
        register(deskMeltMenu, MenuPath(source: .deskMelt, path: []))
        fill(deskMeltMenu, with: deskMelt, source: .deskMelt, path: [], clientMenuID: clientMenuID)
        deskMeltItem.identifier = ClientMenuShortcuts.menuIdentifier
        deskMeltItem.submenu = deskMeltMenu
        main.addItem(deskMeltItem)
        NSApp.mainMenu = main
    }

    /// Gives the items of a menu their current state. Rebuilding an open menu (`removeAllItems`) breaks AppKit's
    /// tracking, so if the structure matches we update enabled/checked states in place, and otherwise wait until close.
    /// A menu showing only its initial loading placeholder is filled at once.
    func update(source: ProxyMenuSource, path: [MenuPathElement], items: [RemoteMenuItem], clientMenuID: UUID? = nil,
                replacesClientMenuID: UUID? = nil) {
        remember(clientMenuID)
        defer { scheduleReleases() }
        let key = MenuPath(source: source, path: path)
        if source == .remote {
            outstanding.remove(key)
        }
        defer { releaseRemoteMenuIfIdle() }
        guard let menu = menusByPath[key] else { return }
        if source == .deskMelt, clientMenuIDsByMenu[ObjectIdentifier(menu)] != replacesClientMenuID { return }
        if openMenus.contains(ObjectIdentifier(menu)), !menu.items.isEmpty, !loading.contains(ObjectIdentifier(menu)) {
            if source == .deskMelt {
                if Self.sameStructure(menu, items) {
                    applyClientStates(menu, items: items, id: clientMenuID)
                    pendingUpdates[key] = nil
                } else {
                    pendingUpdates[key] = Update(items: items, clientMenuID: clientMenuID)
                }
            } else if !menu.applyStatesInPlace(from: items) {
                pendingUpdates[key] = Update(items: items, clientMenuID: nil)
            }
            return
        }
        fill(menu, with: items, source: source, path: path, clientMenuID: clientMenuID)
    }

    /// An on-demand server (Windows) opens a menu on its screen to read it. Once everything asked for is here, let it go
    /// instead of leaving it open until the menu is closed here (choosing an item expands what it needs again).
    private func releaseRemoteMenuIfIdle() {
        guard openedRemoteOnDemand, outstanding.isEmpty else { return }
        openedRemoteOnDemand = false
        onRefresh?(.remote, [], nil)
    }

    /// Check the whole local tree before changing any state or action's snapshot. Remote lazy menus keep
    /// their existing shallow update behavior.
    private static func sameStructure(_ menu: NSMenu, _ items: [RemoteMenuItem]) -> Bool {
        guard menu.items.count == items.count else { return false }
        return zip(menu.items, items).allSatisfy { item, remote in
            guard item.isSeparatorItem == remote.isSeparator else { return false }
            if remote.isSeparator { return true }
            guard item.title == remote.title, let box = item.representedObject as? MenuPathBox,
                  box.path.last?.index == remote.index else { return false }
            switch (item.submenu, remote.children) {
            case (nil, nil): return true
            case (.some(let submenu), .some(let children)): return sameStructure(submenu, children)
            default: return false
            }
        }
    }

    private func applyClientStates(_ menu: NSMenu, items: [RemoteMenuItem], id: UUID?) {
        clientMenuIDsByMenu[ObjectIdentifier(menu)] = id
        for (item, remote) in zip(menu.items, items) where !remote.isSeparator {
            item.applyState(of: remote)
            (item.representedObject as? MenuPathBox)?.clientMenuID = id
            if let submenu = item.submenu, let children = remote.children {
                applyClientStates(submenu, items: children, id: id)
            }
        }
    }

    private func remember(_ id: UUID?) {
        if let id { knownClientMenuIDs.insert(id) }
    }

    private func scheduleReleases() {
        guard !releaseScheduled else { return }
        releaseScheduled = true
        // didEndTracking/menuDidClose run before AppKit dispatches the selected item's action. Releasing
        // on the next turn preserves that item's snapshot even if a pending menu was already installed.
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.releaseScheduled = false
            var retained = Set(self.clientMenuIDsByMenu.values)
            if let id = self.pending?.clientMenuID { retained.insert(id) }
            retained.formUnion(self.pendingUpdates.values.compactMap(\.clientMenuID))
            let released = self.knownClientMenuIDs.subtracting(retained)
            self.knownClientMenuIDs.subtract(released)
            if !released.isEmpty { self.onReleaseClientMenus?(Array(released)) }
        }
    }

    private func register(_ menu: NSMenu, _ path: MenuPath) {
        menu.autoenablesItems = false
        menu.delegate = self
        pathsByMenu[ObjectIdentifier(menu)] = path
        menusByPath[path] = menu
    }

    private func makeItem(_ remote: RemoteMenuItem, source: ProxyMenuSource, path: [MenuPathElement], clientMenuID: UUID? = nil) -> NSMenuItem {
        if remote.isSeparator { return .separator() }
        let itemPath = path + [MenuPathElement(index: remote.index, title: remote.title)]
        let item = NSMenuItem(title: remote.title, action: #selector(choose(_:)), keyEquivalent: "")
        item.target = self
        item.representedObject = MenuPathBox(source: source, path: itemPath, clientMenuID: clientMenuID)
        item.applyState(of: remote)
        if let children = remote.children {
            let submenu = NSMenu(title: remote.title)
            register(submenu, MenuPath(source: source, path: itemPath))
            fill(submenu, with: children, source: source, path: itemPath, clientMenuID: clientMenuID)
            item.submenu = submenu
            item.action = nil
        }
        return item
    }

    private func fill(_ menu: NSMenu, with items: [RemoteMenuItem], source: ProxyMenuSource, path: [MenuPathElement], clientMenuID: UUID? = nil) {
        clientMenuIDsByMenu[ObjectIdentifier(menu)] = clientMenuID
        loading.remove(ObjectIdentifier(menu))
        menu.items.compactMap(\.submenu).forEach(forget)
        menu.removeAllItems()
        items.forEach { menu.addItem(makeItem($0, source: source, path: path, clientMenuID: clientMenuID)) }
    }

    /// Drops a submenu that is being replaced, and its own submenus, from the lookup tables.
    private func forget(_ menu: NSMenu) {
        clientMenuIDsByMenu[ObjectIdentifier(menu)] = nil
        if let path = pathsByMenu.removeValue(forKey: ObjectIdentifier(menu)) { menusByPath[path] = nil }
        menu.items.compactMap(\.submenu).forEach(forget)
    }

    @objc private func choose(_ sender: NSMenuItem) {
        guard let box = sender.representedObject as? MenuPathBox else { return }
        if box.source == .remote { didChooseRemoteItem = true }
        onChoose?(box.source, box.path, box.clientMenuID)
    }

    // MARK: NSMenuDelegate

    /// The state from the last focus or the last close is shown; only menus not read yet (or on-demand Windows menus)
    /// are asked for now.
    func menuWillOpen(_ menu: NSMenu) {
        // AppKit's Accessibility inspection (`-[NSMenu _openForInspection:]`) simulates opening every top-level menu on
        // app activation without entering menu tracking; ignore it so remote menus never flash open on Windows.
        guard isTracking else { return }
        openMenus.insert(ObjectIdentifier(menu))
        guard let path = pathsByMenu[ObjectIdentifier(menu)] else { return }
        // A menu of a server that opens menus on demand (no application menu: Windows) is read at every opening.
        let onDemand = path.source == .remote && installed?.hasApplicationMenu == false
        guard menu.items.isEmpty || onDemand || path.source == .deskMelt else { return }
        if onDemand {
            openedRemoteOnDemand = true
            outstanding.insert(path)
        }
        if menu.items.isEmpty, onDemand {
            let item = NSMenuItem(title: installed?.loadingTitle ?? "Loading…", action: nil, keyEquivalent: "")
            item.isEnabled = false
            menu.addItem(item)
            loading.insert(ObjectIdentifier(menu))
        }
        onRefresh?(path.source, path.path, clientMenuIDsByMenu[ObjectIdentifier(menu)])
    }

    /// Applies what arrived while it was open, and asks for the current state for the next time it opens.
    func menuDidClose(_ menu: NSMenu) {
        guard openMenus.remove(ObjectIdentifier(menu)) != nil else { return }
        guard let path = pathsByMenu[ObjectIdentifier(menu)] else { return }
        if let update = pendingUpdates.removeValue(forKey: path) {
            fill(menu, with: update.items, source: path.source, path: path.path, clientMenuID: update.clientMenuID)
            scheduleReleases()
        }
        if path.source == .remote, installed?.hasApplicationMenu == false {
            loading.remove(ObjectIdentifier(menu))
            return
        }
        if path.source != .deskMelt { onRefresh?(path.source, path.path, nil) }
    }
}

private final class MenuPathBox: NSObject {
    let source: ProxyMenuSource
    let path: [MenuPathElement]
    var clientMenuID: UUID?

    init(source: ProxyMenuSource, path: [MenuPathElement], clientMenuID: UUID?) {
        self.source = source
        self.path = path
        self.clientMenuID = clientMenuID
    }
}

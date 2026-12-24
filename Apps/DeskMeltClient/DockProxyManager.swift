import AppKit
import DMClient
import DMClientUI
import DMLocalization
import DMProtocol
import OSLog

/// Gives each remote app with open windows an app of its own in the Dock and the app switcher (Phase 10, S10).
///
/// - One proxy per server and app (`RemoteAppID`; dialogs count as their parent's app), running while the app has
///   windows here. Bundles come from `ProxyBundleBuilder`.
/// - A proxy that becomes active (Dock click, ⌘Tab) activates DeskMelt (`activate(from:)`); DeskMelt then brings
///   that app's windows to the front (`raise`).
/// - DeskMelt is an accessory app while proxies run, so that ⌘Tab goes back to the previous app in one step. An
///   accessory app does not own the menu bar: the last active proxy keeps it, so the proxy shows the remote app's
///   menus and DeskMelt's commands (`ProxyChannel`). When a window becomes key without going through its proxy
///   (a click), `syncProxy` activates that proxy, which hands activation straight back.
/// - While one of DeskMelt's own windows (servers, settings) is key, DeskMelt is a regular app again and takes the
///   menu bar back by the same round trip.
@MainActor
final class DockProxyManager {
    static let shared = DockProxyManager()

    /// DeskMelt's commands in a proxy's menu bar; set by `DeskMeltClientApp`.
    struct Commands {
        var showServers: () -> Void = {}
        var showSettings: () -> Void = {}
        var showWelcome: () -> Void = {}
        var showShortcuts: () -> Void = {}
    }

    final class Group {
        let id: RemoteAppID
        let key: String
        let appName: String
        let hostName: String
        let bundleID: String?
        var launchKey: UUID?
        let serverPlatform: ServerPlatform
        var windows: [RemoteWindowController] = []
        var proxy: NSRunningApplication?
        var channel: ProxyChannel?
        var clientMenus: [UUID: ClientMenuController.Snapshot] = [:]
        var isLaunching = false
        var isWaitingForIcon = false
        /// A dialog opened in the background before the proxy connected: it bounces the icon once it does (M-23).
        var isAttentionPending = false
        /// The key window's menus, from the server.
        var menus: (streamID: UInt32, items: [RemoteMenuItem], send: (ControlMessage) -> Void)?

        init(id: RemoteAppID, window: WindowInfo, hostName: String, serverPlatform: ServerPlatform) {
            self.id = id
            key = ProxyBundleBuilder.key(for: id.stableKey)
            appName = window.appName
            self.hostName = hostName
            self.serverPlatform = serverPlatform
            bundleID = window.bundleID
        }

        var displayName: String { "\(appName) (\(hostName))" }
    }

    /// After DeskMelt becomes active, the menu bar must belong to the key window's proxy; checked this much later
    /// and fixed with another round trip at most `maxMenuBarRetries` times.
    private static let menuBarCheckDelay: TimeInterval = 0.4
    private static let maxMenuBarRetries = 2
    /// How long a proxy stays active before handing activation to DeskMelt, so that its menus appear on screen.
    /// `defaults write com.dmng.deskmelt.DeskMeltClient dockProxyHandoffDelay -float 0.3` changes it (new proxies).
    private static var handoffDelay: TimeInterval {
        UserDefaults.standard.object(forKey: "dockProxyHandoffDelay") as? TimeInterval ?? 0.15
    }
    /// How long a new proxy waits for the server's icon before it uses the generic one.
    private static let iconWait: Duration = .milliseconds(1500)
    private static let logger = Logger(subsystem: "com.dmng.deskmelt", category: "DockProxy")

    var commands = Commands() {
        didSet {
            hasCommands = true
            DispatchQueue.main.async { [weak self] in self?.flushLaunchRequests() }
        }
    }
    private var hasCommands = false
    private var pendingLaunchKeys: [UUID] = []
    private weak var manager: ConnectionManager?
    private(set) var groups: [RemoteAppID: Group] = [:]
    private var groupOfWindow: [ObjectIdentifier: RemoteAppID] = [:]
    /// Icons from the servers, by `hostKey|bundleID`.
    private var icons: [String: Data?] = [:]
    private var listener: ProxyListener?
    /// Every accepted connection, until it closes (a group only knows its channel after `hello`).
    private var channels: [ProxyChannel] = []
    /// Proxies DeskMelt quit itself (the app's last window closed); others were quit by the user.
    private var expectedTerminations: Set<pid_t> = []
    /// Set when a proxy handed activation over, until DeskMelt becomes active.
    private var isActivatedByProxy = false
    /// A proxy DeskMelt activated itself (`syncProxy`, `takeMenuBar`) to give it the menu bar; it must not raise
    /// its windows.
    private var bouncingProxy: pid_t?
    /// One of DeskMelt's own windows was key last.
    private var isOwnWindowKey = false
    private var menuBarRetries = 0
    /// Becoming an accessory app while active deactivates DeskMelt and leaves its windows behind other apps', so the
    /// switch waits until a proxy has taken activation (it hands it back).
    private var switchesToAccessoryOnResign = false
    private var lastResignTime: Date?
    /// Polls the pointer while DeskMelt is active (and while a proxy is held): a click on the menu bar reaches the
    /// active app first, so a proxy that only owns the menu bar opens its menus without the mouse-down and then
    /// ignores the second click on the menu's title. The proxy is activated as the pointer enters the menu bar.
    private var pointerTimer: Timer?
    private var heldGroup: RemoteAppID?
    private static let pointerInterval: TimeInterval = 0.05

    private var isEnabled: Bool { manager?.settings.showsRemoteAppsInDock ?? false }

    func start(manager: ConnectionManager) {
        guard self.manager == nil else { return }
        self.manager = manager
        // Runtime proxies already watch their parent and channel. Do not kill a standalone bootstrap
        // that is delivering the URL which started this client.
        DispatchQueue.main.async { [weak self] in self?.flushLaunchRequests() }
        let workspace = NSWorkspace.shared.notificationCenter
        workspace.addObserver(forName: NSWorkspace.didActivateApplicationNotification, object: nil, queue: .main) { [weak self] note in
            let app = note.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication
            MainActor.assumeIsolated { self?.applicationActivated(app) }
        }
        workspace.addObserver(forName: NSWorkspace.didTerminateApplicationNotification, object: nil, queue: .main) { [weak self] note in
            let app = note.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication
            MainActor.assumeIsolated { self?.applicationTerminated(app) }
        }
        let center = NotificationCenter.default
        center.addObserver(forName: NSApplication.didBecomeActiveNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.didBecomeActive() }
        }
        center.addObserver(forName: NSWindow.didBecomeKeyNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.windowBecameKey() }
        }
        center.addObserver(forName: NSApplication.didResignActiveNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.didResignActive() }
        }
        center.addObserver(forName: NSApplication.willTerminateNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.stopAll() }
        }
        observeSetting()
    }

    /// URL delivery can precede creation of the SwiftUI app's connection manager.
    func openLauncher(url: URL) {
        guard let key = AppLaunchTarget.key(from: url) else { return }
        openLauncher(key: key)
    }

    private func openLauncher(key: UUID) {
        guard let manager, hasCommands else {
            if !pendingLaunchKeys.contains(key) { pendingLaunchKeys.append(key) }
            // The main view may have been closed since it installed these actions. Reopen it,
            // but leave the launch queued until its new view has appeared.
            if self.manager != nil { commands.showServers() }
            return
        }
        // Existing lists stay behind the remote app. Only the not-ready branch above opens a list.
        manager.launchSavedApp(key: key)
    }

    func mainViewDidDisappear() { hasCommands = false }

    private func flushLaunchRequests() {
        guard manager != nil, hasCommands else { return }
        let keys = pendingLaunchKeys
        pendingLaunchKeys.removeAll()
        for key in keys { openLauncher(key: key) }
    }

    // MARK: Windows

    func register(_ controller: RemoteWindowController, hostKey: String, hostName: String) {
        var id = RemoteAppID(hostKey: hostKey, window: controller.remoteWindow)
        if let parentID = controller.parentStreamID,
           let parent = groups.values.flatMap(\.windows).first(where: { $0.streamID == parentID && groupOfWindow[ObjectIdentifier($0)]?.hostKey == hostKey }),
           let parentGroup = groupOfWindow[ObjectIdentifier(parent)] {
            id = parentGroup
        }
        let group = groups[id] ?? Group(id: id, window: controller.remoteWindow, hostName: hostName, serverPlatform: controller.serverPlatform)
        groups[id] = group
        if let bundleID = group.bundleID {
            group.launchKey = manager?.launchers.register(serverID: hostKey, bundleID: bundleID, name: group.appName)?.id
        }
        group.windows.append(controller)
        groupOfWindow[ObjectIdentifier(controller)] = id
        launchIfNeeded(group)
        requestAttentionIfAway(for: controller, in: group)
    }

    /// A dialog the remote app opened while the user is in another app bounces the app's Dock icon once (M-23). Child
    /// streams carry no kind, but menus and input-method candidates open while the user works in DeskMelt, which is then
    /// the active app.
    private func requestAttentionIfAway(for controller: RemoteWindowController, in group: Group) {
        guard Self.requestsAttention(isDialog: controller.parentStreamID != nil, isDeskMeltActive: NSApp.isActive) else { return }
        guard let channel = group.channel else {
            // The proxy is still starting (its icon can take 1.5 s): asked for when it connects (review 2b84075..88e8c73,
            // Codex R7).
            group.isAttentionPending = true
            return
        }
        Self.logger.notice("dialog of \(group.displayName, privacy: .public) opened while DeskMelt is in the background: bouncing its Dock icon")
        channel.send(.requestAttention)
    }

    /// A request kept while the proxy was starting goes now, if a dialog is still open and DeskMelt still in the background.
    private func sendPendingAttention(of group: Group, to channel: ProxyChannel) {
        guard group.isAttentionPending else { return }
        group.isAttentionPending = false
        let hasDialog = group.windows.contains { $0.parentStreamID != nil }
        guard Self.requestsAttention(isDialog: hasDialog, isDeskMeltActive: NSApp.isActive) else { return }
        Self.logger.notice("dialog of \(group.displayName, privacy: .public) opened before its proxy connected: bouncing its Dock icon")
        channel.send(.requestAttention)
    }

    /// Whether a newly registered window bounces its app's Dock icon: a dialog (a child stream) while DeskMelt is not the
    /// active app.
    static func requestsAttention(isDialog: Bool, isDeskMeltActive: Bool) -> Bool {
        isDialog && !isDeskMeltActive
    }

    func unregister(_ controller: RemoteWindowController) {
        guard let id = groupOfWindow.removeValue(forKey: ObjectIdentifier(controller)), let group = groups[id] else { return }
        group.windows.removeAll { $0 === controller }
        if group.menus != nil, group.windows.allSatisfy({ $0.streamID != group.menus?.streamID }) { group.menus = nil }
        guard group.windows.isEmpty else { return }
        groups[id] = nil
        quitProxy(of: group)
        updatePolicy()
    }

    func appIconReceived(_ png: Data?, bundleID: String, hostKey: String) {
        icons["\(hostKey)|\(bundleID)"] = .some(png)
        // A proxy started from an earlier bundle shows the generic icon until then; its bundle is made again next time.
        for group in groups.values where group.id.hostKey == hostKey && group.bundleID == bundleID {
            sendIcon(to: group)
        }
        for group in groups.values where group.id.hostKey == hostKey && group.bundleID == bundleID && group.isWaitingForIcon {
            launchIfNeeded(group)
        }
    }

    // MARK: Menus

    /// Shows the menus in the proxy of `owner`'s app. False when there is no proxy to show them (yet).
    func installMenus(_ menus: [RemoteMenuItem], streamID: UInt32, owner: RemoteWindowController,
                      send: @escaping (ControlMessage) -> Void) -> Bool {
        guard isEnabled, let id = groupOfWindow[ObjectIdentifier(owner)], let group = groups[id] else { return false }
        group.menus = (streamID, menus, send)
        guard let channel = group.channel else { return false }
        sendMenus(menus, to: channel, group: group)
        return true
    }

    func updateMenus(streamID: UInt32, path: [MenuPathElement], items: [RemoteMenuItem]) -> Bool {
        guard let group = groups.values.first(where: { $0.menus?.streamID == streamID }), var menus = group.menus else { return false }
        menus.items = RemoteMenuModel.replacingChildren(in: menus.items, at: path[...], with: items)
        group.menus = menus
        guard let channel = group.channel else { return false }
        channel.send(.updateMenu(source: .remote, path: path, items: items))
        return true
    }

    private func sendMenus(_ menus: [RemoteMenuItem], to channel: ProxyChannel, group: Group) {
        let (id, snapshot) = deskMeltMenu(for: group)
        channel.send(.setMenus(remote: menus, deskMelt: snapshot.items, hasApplicationMenu: group.serverPlatform == .macOS,
                               loadingTitle: L10n.text("Loading…"), applicationMenu: applicationMenu(for: group), clientMenuID: id))
    }

    /// What `applicationMenu(for:)` offers; the raw values are the items' indices.
    private enum ApplicationCommand: Int {
        case about = 0
        case closeWindow = 2
        case quitApp = 3
    }

    /// The first menu of an app whose server has no application menu (Windows), which would otherwise be empty. Only
    /// what concerns this app: DeskMelt's own commands (Show Servers, Stop Viewing Window ⌃⌥⌘W) are in the
    /// DeskMelt menu. No key equivalents besides: ⌘W and ⌘Q go to the remote app like every other key.
    private func applicationMenu(for group: Group) -> [RemoteMenuItem] {
        guard group.serverPlatform != .macOS else { return [] }
        return [
            RemoteMenuItem(index: ApplicationCommand.about.rawValue, title: L10n.text("About \(group.appName)")),
            RemoteMenuItem(index: 1, title: "", isSeparator: true),
            RemoteMenuItem(index: ApplicationCommand.closeWindow.rawValue, title: L10n.text("Close Window on Remote Machine")),
            RemoteMenuItem(index: ApplicationCommand.quitApp.rawValue, title: L10n.text("Quit \(group.appName) on Remote Machine"),
                           isEnabled: group.bundleID != nil),
        ]
    }

    private func performApplicationCommand(_ path: [MenuPathElement], in group: Group) {
        guard path.count == 1, let command = ApplicationCommand(rawValue: path[0].index) else { return }
        switch command {
        case .about:
            showAbout(of: group)
        case .closeWindow:
            guard let key = NSApp.keyWindow, let controller = remoteController(of: key),
                  groupOfWindow[ObjectIdentifier(controller)] == group.id else { return }
            controller.closeRemote()
        case .quitApp:
            guard let bundleID = group.bundleID else { return }
            manager?.connections.first { $0.hostKey == group.id.hostKey }?.quit(bundleID: bundleID)
        }
    }

    private func showAbout(of group: Group) {
        let paragraph = NSMutableParagraphStyle()
        paragraph.alignment = .center
        var options: [NSApplication.AboutPanelOptionKey: Any] = [
            .applicationName: group.appName,
            // Empty: the proxy's own version says nothing about the remote app.
            .applicationVersion: "",
            .version: "",
            .credits: NSAttributedString(string: L10n.text("Running on \(group.hostName), shown by DeskMelt"), attributes: [
                .font: NSFont.systemFont(ofSize: NSFont.smallSystemFontSize),
                .foregroundColor: NSColor.secondaryLabelColor,
                .paragraphStyle: paragraph,
            ]),
        ]
        if let icon = group.proxy?.icon { options[.applicationIcon] = icon }
        NSApp.activate(ignoringOtherApps: true)
        NSApp.orderFrontStandardAboutPanel(options: options)
    }

    func deskMeltMenu(for group: Group) -> (UUID, ClientMenuController.Snapshot) {
        let target = group.windows.first { $0.streamID == group.menus?.streamID && $0.isOpen }
        let snapshot = ClientMenuController.shared.makeSnapshot(target: target)
        let id = UUID()
        group.clientMenus[id] = snapshot
        return (id, snapshot)
    }

    func handle(_ message: ProxyMessage, from channel: ProxyChannel) {
        switch message {
        case .hello(let key):
            guard let group = groups.values.first(where: { $0.key == key }) else { return channel.close() }
            Self.logger.debug("proxy \(group.displayName, privacy: .public) connected; menus: \(group.menus?.items.count ?? 0)")
            if group.channel !== channel { group.clientMenus.removeAll() }
            group.channel = channel
            sendMenus(group.menus?.items ?? [], to: channel, group: group)
            sendIcon(to: group)
            sendPendingAttention(of: group, to: channel)
            updatePolicy()
            // Also moves a new proxy from the end of the app switcher to the front.
            syncProxy()
        case .refreshMenu(.remote, let path, _):
            guard let menus = groups.values.first(where: { $0.channel === channel })?.menus else { return }
            menus.send(.refreshMenu(streamID: menus.streamID, path: path))
        case .refreshMenu(.deskMelt, let path, let id):
            guard path.isEmpty, let id,
                  let group = groups.values.first(where: { $0.channel === channel }),
                  let original = group.clientMenus[id] else { return }
            // Refresh the captured target, even if another stream became key while this menu was opening.
            let snapshot = ClientMenuController.shared.makeSnapshot(target: original.target)
            let refreshedID = UUID()
            group.clientMenus[refreshedID] = snapshot
            channel.send(.updateMenu(source: .deskMelt, path: [], items: snapshot.items, clientMenuID: refreshedID,
                                     replacesClientMenuID: id))
        case .refreshMenu(.application, let path, _):
            guard path.isEmpty, let group = groups.values.first(where: { $0.channel === channel }) else { return }
            channel.send(.updateMenu(source: .application, path: path, items: applicationMenu(for: group)))
        case .choose(.remote, let path, _):
            guard let menus = groups.values.first(where: { $0.channel === channel })?.menus else { return }
            menus.send(.pressMenuItem(streamID: menus.streamID, path: path))
        case .choose(.deskMelt, let path, let id):
            guard let group = groups.values.first(where: { $0.channel === channel }) else { return }
            let snapshot: ClientMenuController.Snapshot?
            if let id {
                snapshot = group.clientMenus[id]
            } else if path.count == 1, path.first?.title == "" {
                // Reserved local shortcuts run against the current window, without retaining a menu generation.
                let target = group.windows.first { $0.streamID == group.menus?.streamID && $0.isOpen }
                snapshot = ClientMenuController.shared.makeSnapshot(target: target)
            } else {
                return
            }
            ClientMenuController.shared.perform(path, snapshot: snapshot)
        case .choose(.application, let path, _):
            guard let group = groups.values.first(where: { $0.channel === channel }) else { return }
            performApplicationCommand(path, in: group)
        case .launchApp:
            guard let group = groups.values.first(where: { $0.channel === channel }), let key = group.launchKey else { return }
            openLauncher(key: key)
        case .releaseClientMenus(let ids):
            guard let group = groups.values.first(where: { $0.channel === channel }) else { return }
            for id in ids { group.clientMenus[id] = nil }
        case .setMenus, .updateMenu, .setIcon, .holdActivation, .requestAttention:
            break
        }
    }

    // MARK: Proxies

    private func launchIfNeeded(_ group: Group) {
        guard isEnabled, group.proxy == nil, !group.isLaunching else { return }
        startListener()
        // Without the icon yet, a bundle from an earlier launch is good enough; otherwise wait a little for it.
        if icon(for: group) == nil, group.bundleID != nil, !ProxyBundleBuilder.exists(key: group.key, displayName: group.displayName) {
            guard !group.isWaitingForIcon else { return }
            group.isWaitingForIcon = true
            Task { [weak self, weak group] in
                try? await Task.sleep(for: Self.iconWait)
                guard let self, let group, group.isWaitingForIcon else { return }
                group.isWaitingForIcon = false
                self.launch(group, iconPNG: nil)
            }
            return
        }
        group.isWaitingForIcon = false
        launch(group, iconPNG: icon(for: group) ?? nil)
    }

    /// Nil while the server has not answered; `.some(nil)` when it has no icon for the app.
    private func icon(for group: Group) -> Data?? {
        group.bundleID.flatMap { icons["\(group.id.hostKey)|\($0)"] }
    }

    private func launch(_ group: Group, iconPNG: Data?) {
        guard groups[group.id] === group, let listener else { return }
        group.isLaunching = true
        let request = ProxyBundleBuilder.Request(key: group.key, displayName: group.displayName, iconPNG: iconPNG,
                                                 launchKey: group.launchKey, clientURL: Bundle.main.bundleURL)
        let arguments = ["--parent-pid", String(ProcessInfo.processInfo.processIdentifier), "--socket", listener.path, "--key", group.key,
                         "--handoff-delay", String(Self.handoffDelay)]
        Task { [weak self, weak group] in
            let url = await Task.detached { ProxyBundleBuilder.build(request) }.value
            guard let self, let group, let url, self.groups[group.id] === group, self.isEnabled else {
                group?.isLaunching = false
                return
            }
            let configuration = NSWorkspace.OpenConfiguration()
            configuration.activates = false
            // A bootstrap of this same bundle may still be exiting after delivering its URL.
            configuration.createsNewApplicationInstance = true
            configuration.addsToRecentItems = false
            configuration.arguments = arguments
            do {
                let app = try await NSWorkspace.shared.openApplication(at: url, configuration: configuration)
                group.isLaunching = false
                guard self.groups[group.id] === group else {
                    // The app's windows closed while the proxy was starting.
                    self.expectedTerminations.insert(app.processIdentifier)
                    app.terminate()
                    return
                }
                group.proxy = app
                self.updatePolicy()
            } catch {
                group.isLaunching = false
                Self.logger.error("launching the proxy of \(group.displayName, privacy: .public): \(error.localizedDescription, privacy: .public)")
            }
        }
    }

    private func sendIcon(to group: Group) {
        guard let channel = group.channel, let icon = icon(for: group), let png = ProxyIconRenderer.badgedPNG(appIconPNG: icon) else { return }
        channel.send(.setIcon(png: png))
    }

    private func quitProxy(of group: Group) {
        group.isLaunching = false
        group.isWaitingForIcon = false
        group.channel?.close()
        group.channel = nil
        group.clientMenus.removeAll()
        if let proxy = group.proxy {
            expectedTerminations.insert(proxy.processIdentifier)
            proxy.terminate()
        }
        group.proxy = nil
    }

    private func startListener() {
        guard listener == nil else { return }
        let listener = ProxyListener(path: ProxySocket.path(processID: ProcessInfo.processInfo.processIdentifier))
        do {
            try listener.start { [weak self] channel in
                self?.channels.append(channel)
                channel.start { [weak self, weak channel] event in
                    guard let self, let channel else { return }
                    switch event {
                    case .ready: break
                    case .message(let message): self.handle(message, from: channel)
                    case .closed:
                        self.channels.removeAll { $0 === channel }
                        for group in self.groups.values where group.channel === channel {
                            group.channel = nil
                            group.clientMenus.removeAll()
                        }
                    }
                }
            }
            self.listener = listener
        } catch {
            Self.logger.error("proxy socket: \(error.localizedDescription, privacy: .public)")
        }
    }

    private func stopAll() {
        pointerTimer?.invalidate()
        pointerTimer = nil
        heldGroup = nil
        groups.values.forEach(quitProxy)
        let open = channels
        open.forEach { $0.close() }
        listener?.stop()
        listener = nil
    }

    private func isProxyBundleID(_ bundleID: String?) -> Bool {
        guard let bundleID else { return false }
        return bundleID.hasPrefix(ProxyBundleBuilder.bundleIDPrefix)
    }

    private func group(ofProxy app: NSRunningApplication?) -> Group? {
        guard let app else { return nil }
        return groups.values.first { $0.proxy?.processIdentifier == app.processIdentifier }
    }

    // MARK: Activation

    private func applicationActivated(_ app: NSRunningApplication?) {
        guard let app, let group = group(ofProxy: app) else { return }
        // The proxy hands activation to DeskMelt from its applicationDidBecomeActive.
        isActivatedByProxy = true
        if bouncingProxy == app.processIdentifier {
            bouncingProxy = nil
            return
        }
        // The user clicked the proxy's menu bar while using its windows (the click activates the proxy): leave the
        // windows alone while the menu is open.
        if let resigned = lastResignTime, Date().timeIntervalSince(resigned) < 0.5, let key = NSApp.keyWindow,
           let controller = remoteController(of: key), groupOfWindow[ObjectIdentifier(controller)] == group.id {
            return
        }
        raise(group)
    }

    private func applicationTerminated(_ app: NSRunningApplication?) {
        guard let app, expectedTerminations.remove(app.processIdentifier) == nil, let group = group(ofProxy: app) else { return }
        // Quit from the Dock or the app switcher: stop viewing the app (the remote app keeps running).
        group.proxy = nil
        group.channel = nil
        group.clientMenus.removeAll()
        group.windows.forEach { $0.close() }
        updatePolicy()
    }

    private func didBecomeActive() {
        startPointerTimer()
        // The round trip is over (or the proxy never became active).
        bouncingProxy = nil
        if isActivatedByProxy {
            isActivatedByProxy = false
        } else {
            // A click on a window: make its app's proxy the one that owns the menu bar and leads in ⌘Tab.
            DispatchQueue.main.async { self.syncProxy() }
        }
        checkMenuBarLater()
    }

    /// The menu bar should be the key window's proxy's; if it is not (the round trip did not take), try again.
    private func checkMenuBarLater() {
        DispatchQueue.main.asyncAfter(deadline: .now() + Self.menuBarCheckDelay) { [weak self] in
            guard let self, NSApp.isActive, NSApp.activationPolicy() == .accessory, let proxy = self.keyWindowProxy() else { return }
            let owner = NSWorkspace.shared.menuBarOwningApplication
            guard owner?.processIdentifier != proxy.processIdentifier else {
                self.menuBarRetries = 0
                return
            }
            guard self.menuBarRetries < Self.maxMenuBarRetries else {
                Self.logger.error("menu bar stays with \(owner?.localizedName ?? "none", privacy: .public), not \(proxy.localizedName ?? "?", privacy: .public)")
                self.menuBarRetries = 0
                return
            }
            self.menuBarRetries += 1
            Self.logger.notice("menu bar is \(owner?.localizedName ?? "none", privacy: .public); handing it to \(proxy.localizedName ?? "?", privacy: .public) again")
            self.bouncingProxy = nil
            self.bounce(through: proxy)
        }
    }

    /// The running, connected proxy of the key window's app.
    private func keyWindowProxy() -> NSRunningApplication? {
        guard let key = NSApp.keyWindow, let controller = remoteController(of: key),
              let id = groupOfWindow[ObjectIdentifier(controller)], let group = groups[id], group.channel != nil else { return nil }
        return group.proxy
    }

    /// Decided after the event: activating DeskMelt by a click can make the previous key window key for a moment
    /// before the clicked one.
    private func windowBecameKey() {
        DispatchQueue.main.async { [weak self] in
            guard let self, let window = NSApp.keyWindow else { return }
            if self.remoteController(of: window) != nil {
                self.isOwnWindowKey = false
                self.updatePolicy()
                self.syncProxy()
            } else if window.canBecomeMain {
                self.isOwnWindowKey = true
                self.takeMenuBar()
            }
        }
    }

    private func remoteController(of window: NSWindow) -> RemoteWindowController? {
        let window = window.sheetParent ?? window
        return (window.windowController as? RemoteWindowController).flatMap { groupOfWindow[ObjectIdentifier($0)] != nil ? $0 : nil }
    }

    /// Brings the app's windows to the front in their current order; the frontmost becomes key.
    private func raise(_ group: Group) {
        let ordered = NSApp.orderedWindows
        let windows = group.windows.filter { $0.parentStreamID == nil }.compactMap(\.window)
            .filter { $0.isVisible || $0.isMiniaturized }
            .sorted { (ordered.firstIndex(of: $0) ?? .max) < (ordered.firstIndex(of: $1) ?? .max) }
        guard let front = windows.first else { return }
        if windows.allSatisfy(\.isMiniaturized) { front.deminiaturize(nil) }
        for window in windows.reversed() where !window.isMiniaturized {
            window.orderFront(nil)
        }
        front.makeKeyAndOrderFront(nil)
    }

    /// Activates the proxy of the key window's app unless it already owns the menu bar; it hands activation back.
    private func syncProxy() {
        guard bouncingProxy == nil, NSApp.activationPolicy() == .accessory, NSApp.isActive, let proxy = keyWindowProxy(),
              NSWorkspace.shared.menuBarOwningApplication?.processIdentifier != proxy.processIdentifier else { return }
        bounce(through: proxy)
    }

    /// One of DeskMelt's own windows is key: DeskMelt becomes a regular app and takes the menu bar back from the
    /// proxy that has it (an app cannot take it by itself).
    private func takeMenuBar() {
        let wasAccessory = NSApp.activationPolicy() == .accessory
        updatePolicy()
        guard wasAccessory, NSApp.activationPolicy() == .regular, NSApp.isActive,
              let owner = group(ofProxy: NSWorkspace.shared.menuBarOwningApplication)?.proxy else { return }
        bounce(through: owner)
    }

    private func bounce(through proxy: NSRunningApplication) {
        bouncingProxy = proxy.processIdentifier
        if !proxy.activate(from: .current, options: []) {
            Self.logger.error("could not activate \(proxy.localizedName ?? "?", privacy: .public)")
            bouncingProxy = nil
            if switchesToAccessoryOnResign {
                switchesToAccessoryOnResign = false
                setPolicy(.accessory)
            }
        }
    }

    private var wantedPolicy: NSApplication.ActivationPolicy {
        let hasProxies = groups.values.contains { $0.proxy != nil }
        return isEnabled && hasProxies && !isOwnWindowKey ? .accessory : .regular
    }

    private func updatePolicy() {
        let policy = wantedPolicy
        guard NSApp.activationPolicy() != policy, !switchesToAccessoryOnResign else { return }
        if policy == .accessory, NSApp.isActive, let key = NSApp.keyWindow, remoteController(of: key) != nil {
            // The key window's proxy takes activation first; DeskMelt switches while it is inactive.
            guard let proxy = keyWindowProxy() else { return }  // Not connected yet: `hello` comes back here.
            switchesToAccessoryOnResign = true
            bounce(through: proxy)
            return
        }
        setPolicy(policy)
        if policy == .accessory { DispatchQueue.main.async { self.syncProxy() } }
    }

    private func setPolicy(_ policy: NSApplication.ActivationPolicy) {
        NSApp.setActivationPolicy(policy)
    }

    private func didResignActive() {
        lastResignTime = Date()
        guard switchesToAccessoryOnResign else { return }
        switchesToAccessoryOnResign = false
        if wantedPolicy == .accessory { setPolicy(.accessory) }
    }

    // MARK: Menu bar pointer

    private func startPointerTimer() {
        guard pointerTimer == nil, isEnabled else { return }
        let timer = Timer(timeInterval: Self.pointerInterval, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.checkPointer() }
        }
        RunLoop.main.add(timer, forMode: .common)
        pointerTimer = timer
    }

    private func checkPointer() {
        let isOverMenuBar = Self.isPointerOverMenuBar()
        if let id = heldGroup {
            // Handing activation back closes a menu bar extra's menu, which the pointer leaves the strip to use (F-05).
            guard !isOverMenuBar, !isOtherAppMenuOpen() else { return }
            heldGroup = nil
            groups[id]?.channel?.send(.holdActivation(false))
            return
        }
        guard NSApp.isActive else {
            pointerTimer?.invalidate()
            pointerTimer = nil
            return
        }
        guard isOverMenuBar, NSApp.activationPolicy() == .accessory, let key = NSApp.keyWindow,
              let controller = remoteController(of: key), let id = groupOfWindow[ObjectIdentifier(controller)],
              let group = groups[id], let channel = group.channel, let proxy = group.proxy,
              NSWorkspace.shared.menuBarOwningApplication?.processIdentifier == proxy.processIdentifier else { return }
        heldGroup = id
        channel.send(.holdActivation(true))
        bounce(through: proxy)
    }

    /// Whether a menu or panel of an app other than DeskMelt and its proxies is on screen (menus are pop-up menu level
    /// windows; the layer and owner are readable without Screen Recording). Notification Center's pull-down is no menu:
    /// it is one screen-sized window at layer 23 (M-41, measured 2026-11-04), while the always-present widget windows
    /// it keeps hidden sit at negative layers.
    private func isOtherAppMenuOpen() -> Bool {
        guard let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] else {
            return false
        }
        let ownPIDs = Set(groups.values.compactMap { $0.proxy?.processIdentifier } + [ProcessInfo.processInfo.processIdentifier])
        let menuLevel = Int(CGWindowLevelForKey(.popUpMenuWindow))
        return windows.contains { window in
            guard let layer = window[kCGWindowLayer as String] as? Int,
                  let pid = window[kCGWindowOwnerPID as String] as? pid_t, !ownPIDs.contains(pid) else { return false }
            if layer == menuLevel { return true }
            return layer > 0 && NSRunningApplication(processIdentifier: pid)?.bundleIdentifier == Self.notificationCenterID
        }
    }

    private static let notificationCenterID = "com.apple.notificationcenterui"

    /// The menu bar strip of the screen the pointer is on (also over a full-screen app's hidden menu bar).
    private static func isPointerOverMenuBar() -> Bool {
        let location = NSEvent.mouseLocation
        guard let screen = NSScreen.screens.first(where: { NSMouseInRect(location, $0.frame, false) }) else { return false }
        let height = max(screen.frame.maxY - screen.visibleFrame.maxY, NSStatusBar.system.thickness)
        return location.y >= screen.frame.maxY - height
    }

    // MARK: Setting

    private func observeSetting() {
        withObservationTracking {
            _ = manager?.settings.showsRemoteAppsInDock
        } onChange: { [weak self] in
            DispatchQueue.main.async { self?.settingChanged() }
        }
    }

    private func settingChanged() {
        observeSetting()
        if isEnabled {
            groups.values.forEach(launchIfNeeded)
            return
        }
        stopAll()
        updatePolicy()
        // Generated bundles and launcher records survive this display preference (including pinned icons).
        // The proxy showed the key window's menus; DeskMelt's menu bar shows them again.
        if let key = NSApp.keyWindow, let controller = remoteController(of: key),
           let id = groupOfWindow[ObjectIdentifier(controller)], let menus = groups[id]?.menus {
            RemoteMenuBuilder.shared.install(menus.items, streamID: menus.streamID, owner: controller,
                                             opensOnDemand: controller.serverPlatform == .windows, send: menus.send)
        }
    }
}

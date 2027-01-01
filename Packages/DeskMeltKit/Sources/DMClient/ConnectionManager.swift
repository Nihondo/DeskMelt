import DMLocalization
import DMProtocol
import Foundation
import Observation

/// All servers this client is connected to, with the settings and saved servers they share.
@MainActor @Observable
public final class ConnectionManager {
    public private(set) var connections: [HostConnection] = []
    public let settings: ClientSettings
    public let windowListHistory: WindowListHistoryStore
    public let appListHistory: AppListHistoryStore
    public let servers: SavedServerStore
    public let launchers: AppLaunchStore
    /// The app icons kept between launches (G-46); nil keeps none, as in tests that must not write to the user's caches.
    public let iconCache: AppIconCache?
    /// Main views follow this request even when the same server is selected repeatedly.
    public private(set) var launchRequestID: UUID?
    public private(set) var launchServerID: String?
    public var launchError: String?
    @ObservationIgnored private let platform: any ClientPlatform

    public init(platform: any ClientPlatform, settings: ClientSettings = .shared, servers: SavedServerStore = .shared,
                launchers: AppLaunchStore? = nil, iconCache: AppIconCache? = nil) {
        self.platform = platform
        self.iconCache = iconCache
        self.settings = settings
        windowListHistory = settings.windowListHistory
        appListHistory = settings.appListHistory
        self.servers = servers
        self.launchers = launchers ?? servers.makeLaunchStore()
    }

    /// Connects, or returns the existing connection to the same host and port.
    /// An empty `pairingCode` uses the one saved for this host.
    @discardableResult
    public func connect(host: String, port: UInt16, pairingCode: String = "") -> HostConnection {
        if let existing = connection(host: host, port: port) {
            switch existing.state {
            case .connecting, .connected, .reconnecting:
                if pairingCode.isEmpty { return existing }
            case .failed, .closed:
                break
            }
            remove(existing)
        }
        let connection = HostConnection(host: host, port: port, pairingCode: pairingCode, platform: platform,
                                        settings: settings, servers: servers, iconCache: iconCache)
        connections.append(connection)
        connection.connect()
        return connection
    }

    public func connection(host: String, port: UInt16) -> HostConnection? {
        connections.first { $0.host == host && $0.port == port }
    }

    /// The connection to the server with this `host:port`.
    public func connection(hostKey: String) -> HostConnection? {
        connections.first { $0.hostKey == hostKey }
    }

    /// Reconnects at once the connections that are waiting to (after the app was in the background).
    public func reconnectNow() {
        connections.forEach { $0.reconnectNow() }
    }

    /// iOS stops the app's audio in the background; nothing may be played there (`AudioOutput`). Picture in Picture keeps it
    /// running: with a window watched there the app does not count as in the background (I-76).
    public func setAppInBackground(_ isInBackground: Bool) {
        AudioOutput.shared.setInBackground(isInBackground)
    }

    public func remove(_ connection: HostConnection) {
        connection.disconnect()
        connections.removeAll { $0.id == connection.id }
    }

    /// Disconnects (if connected) and forgets the saved server and its pairing code.
    public func forget(_ server: SavedServer) {
        if let connection = connection(host: server.host, port: server.port) { remove(connection) }
        windowListHistory.forget(hostKey: server.id)
        appListHistory.forget(hostKey: server.id)
        settings.widgetSelection.forget(hostKey: server.id)
        iconCache?.forget(hostKey: server.id)
        launchers.forget(serverID: server.id)
        servers.forget(server)
    }

    /// A pinned proxy may start this client; only a currently saved server can be launched.
    public func launchSavedApp(key: UUID) {
        launchError = nil
        launchServerID = nil
        defer { launchRequestID = UUID() }
        guard let target = launchers.target(key: key) else {
            launchError = L10n.text("This app shortcut is no longer available. Open the remote app and pin it again.")
            return
        }
        launchServerID = target.serverID
        guard let server = servers.servers.first(where: { $0.id == target.serverID }) else {
            launchError = L10n.text("This shortcut's server is no longer saved. Add the server and pin the app again.")
            return
        }
        let existing = connection(hostKey: server.id)
        let canReuse = existing.map { !Self.isDown($0.state) } ?? false
        guard canReuse || servers.hasPairingCode(host: server.host, port: server.port) else {
            launchError = L10n.text("Enter this server's pairing code in Add Server, then open the app again.")
            return
        }
        let connection = connect(host: server.host, port: server.port)
        connection.requestLaunch(bundleID: target.bundleID)
        connection.reconnectNow()
    }

    public func setAudioMode(_ mode: AudioMode) {
        settings.audioMode = mode
        connections.forEach { $0.applyAudioMode() }
    }

    public func setShowsRemoteNotifications(_ isShown: Bool) {
        settings.showsRemoteNotifications = isShown
        connections.forEach { $0.applyNotificationForwarding() }
    }

    /// The user clicked the local copy of a notification of the server `hostKey`. The click may have launched the app,
    /// or the connection may have given up since: the saved server is connected again (a server that was forgotten
    /// is not), and the click is sent once the connection is up.
    public func openNotification(hostKey: String, id: UInt32, appID: String?) {
        var target = connection(hostKey: hostKey)
        if target.map({ Self.isDown($0.state) }) ?? true {
            guard let server = servers.servers.first(where: { $0.id == hostKey }) else { return }
            target = connect(host: server.host, port: server.port)
        }
        guard let target else { return }
        target.openNotification(id: id, appID: appID)
        if target.state != .connected { reconnectNow() }
    }

    /// A connection that has failed or been closed: it is not there any more, whatever the list still shows (G-58).
    public static func isDown(_ state: HostConnection.State) -> Bool {
        switch state {
        case .failed, .closed: true
        case .connecting, .connected, .reconnecting: false
        }
    }

    public func setPriority(_ priority: StreamPriority) {
        settings.priority = priority
        connections.forEach { $0.applySettings() }
    }

    public func setStatisticsVisible(_ isVisible: Bool) {
        settings.showsStatistics = isVisible
        connections.forEach { $0.applySettings() }
    }

    public func setDiagnosticsVisible(_ isVisible: Bool) {
        settings.showsDiagnostics = isVisible
        connections.forEach { $0.applySettings() }
    }

    public func setStatisticsStyle(_ style: StatisticsStyle) {
        settings.statisticsStyle = style
        connections.forEach { $0.applySettings() }
    }

    public func setStatisticsCorner(_ corner: OverlayCorner) {
        settings.statisticsCorner = corner
        connections.forEach { $0.applySettings() }
    }

    public func setWindowBorder(_ border: WindowBorder) {
        settings.windowBorder = border
        connections.forEach { $0.applySettings() }
    }
}

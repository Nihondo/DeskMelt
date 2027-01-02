import CoreGraphics
import DMFileTransfer
import DMInput
import DMLocalization
import DMProtocol
import DMTransport
import Foundation
import ImageIO
import Observation
import os

/// Connection to one DeskMelt server: window list, thumbnails and the remote windows opened from it.
@MainActor @Observable
public final class HostConnection: Identifiable {
    public enum State: Equatable, Sendable {
        case connecting
        case connected
        /// The connection dropped after it had worked; windows stay open and are reattached when it is back.
        case reconnecting(attempt: Int)
        case failed(String)
        case closed
    }

    private static let thumbnailPixelSize = 320
    /// Windows not reattached this long after reconnecting are gone on the server (`ReconnectPolicy`).
    private static let reattachTimeout: Duration = .seconds(ReconnectPolicy.reattachTimeout)
    private static let windowListRefreshDelay: Duration = .milliseconds(400)
    static let defaultSilenceLimit: UInt64 = 10_000_000_000

    public let id = UUID()
    public let host: String
    public let port: UInt16
    /// Replaced by the pairing code a server sends in `helloAck` when this client came in with the six-digit code
    /// shown on the server (G-94): that one works only once, so it is never saved or sent again.
    @ObservationIgnored private var pairingCode: String
    public private(set) var state: State = .connecting
    public private(set) var serverName: String?
    public private(set) var defaultEncoding: EncodingProfile?
    /// What the server runs on and can do (protocol 15); a Mac with every feature until `helloAck` says otherwise.
    public private(set) var serverPlatform: ServerPlatform = .macOS
    @ObservationIgnored private var serverCapabilities: [ServerCapability]?
    /// The server process the open windows came from: after it restarts, their window IDs may name other windows.
    @ObservationIgnored private var serverInstanceID: UUID?
    public private(set) var windows: [WindowInfo] = []
    /// Whether the server's list of windows has come on this connection. Until it has, an empty `windows` is not "no
    /// windows": the server may still be making the list (a Mac with many apps takes seconds).
    public private(set) var hasWindowList = false
    /// Connected, and still waiting for the first list of windows (and no error to explain why it does not come).
    public var isLoadingWindows: Bool { state == .connected && !hasWindowList && lastError == nil }
    @ObservationIgnored private var historyWindowInfo: [UInt32: WindowInfo] = [:]

    /// A display-only copy: protocol/catalog order remains unchanged.
    public func sortedWindows(_ windows: [WindowInfo]) -> [WindowInfo] {
        settings.windowListHistory.sorted(windows, by: settings.windowListSortOrder, hostKey: hostKey, instanceID: serverInstanceID)
    }

    /// A display-only copy: server/dock order remains unchanged.
    public func sortedApps(_ apps: [LaunchableApp]) -> [LaunchableApp] {
        settings.appListHistory.sorted(apps, by: settings.appListSortOrder, hostKey: hostKey)
    }

    private func recordPresentedWindow(_ window: WindowInfo) {
        settings.windowListHistory.record(window, hostKey: hostKey, instanceID: serverInstanceID)
        if let bundleID = window.bundleID {
            recordPresentedApp(bundleID)
        }
    }

    private func recordPresentedApp(_ bundleID: String) {
        settings.appListHistory.record(bundleID: bundleID, hostKey: hostKey)
    }
    public private(set) var thumbnails: [UInt32: CGImage] = [:]
    /// The server's desktop widgets (G-102): the last list on this connection, nil before one came.
    public private(set) var widgetList: WidgetList?
    /// The latest picture of each widget of `widgetList`, kept apart from the window thumbnails.
    public private(set) var widgetPictures: [UInt32: WidgetPictureImage] = [:]
    @ObservationIgnored private var widgetRefresh = WidgetRefresh()
    /// Whether the widgets on screen are the picker's (all of them) rather than the overlay's (the chosen ones).
    @ObservationIgnored private var widgetsForPicker = false
    @ObservationIgnored private var widgetTicker: Task<Void, Never>?
    @ObservationIgnored private var widgetPictureCount: UInt64 = 0
    public private(set) var apps: [LaunchableApp] = []
    public private(set) var appIcons: [String: CGImage] = [:]
    public private(set) var launchingApps: Set<String> = []
    public private(set) var lastError: String?
    /// Whether the server's screen is locked; input does not reach its apps meanwhile.
    public private(set) var sessionState: RemoteSessionState?
    /// The user agreed to control administrator windows and User Account Control prompts of this PC (W-136). For one
    /// connection only: asked again after a reconnect, and when the PC took its permission back in between.
    private var hasElevatedConsent = false
    /// Remote window IDs that are open here (for marking them in the window list).
    public private(set) var openWindowIDs: Set<UInt32> = []
    /// "Headless Mode" (G-118): this client works the server and shows no picture. What its input goes to; nil while the
    /// mode is off.
    public private(set) var controls: ControlFollow?
    @ObservationIgnored private var onControlsOnlyEnd: (() -> Void)?
    /// The server tells what the other clients show and takes `setControlsOnly` (one that does not would close the
    /// connection at the unknown message).
    @ObservationIgnored private var supportsControlsOnly = false

    @ObservationIgnored private let platform: any ClientPlatform
    @ObservationIgnored private let settings: ClientSettings
    @ObservationIgnored private let servers: SavedServerStore
    @ObservationIgnored private var connection: MessageConnection {
        didSet { connectionBox.set(connection) }
    }
    /// The current connection for the file transfers, which send from their own queue.
    @ObservationIgnored private let connectionBox = ConnectionBox()
    @ObservationIgnored private var fileEndpoint: FileTransferEndpoint?
    /// Game controllers sent as controllers (protocol 19), from the controllers' queue straight to the connection.
    @ObservationIgnored private let gamepadChannel = GamepadChannel()
    /// Bytes done of each running file transfer, for the statistics log (spike S18).
    @ObservationIgnored private var transferProgress: [UInt32: UInt64] = [:]
    private static let statisticsLogger = Logger(subsystem: "com.dmng.deskmelt", category: "statistics")
    /// Drags with files leaving a window (dragID → stream), readable from the file endpoint's queue.
    @ObservationIgnored private let dragOuts = DragOutRegistry()
    /// Window pictures asked for and not yet received (requestID), readable from the file endpoint's queue.
    @ObservationIgnored private let screenshotRequests = ScreenshotRegistry()
    @ObservationIgnored private var screenshotCompletions: [UInt32: (Result<URL, ScreenshotError>) -> Void] = [:]
    @ObservationIgnored private var nextScreenshotID: UInt32 = 1
    @ObservationIgnored private let router = VideoRouter()
    @ObservationIgnored private let audioPlayer = HostAudioPlayer()
    @ObservationIgnored private var windowSessions: [UInt32: any RemoteWindowSession] = [:] {
        didSet { openWindowIDs = Set(windowSessions.values.map(\.windowID)) }
    }
    /// Windows the server cannot send input to (`WindowInfo.isInputBlocked`, W-45), and those whose message about it the
    /// user dismissed, by window ID: kept while the window is open, across reconnects.
    @ObservationIgnored private var inputBlockedWindows: Set<UInt32> = []
    @ObservationIgnored private var dismissedInputNotices: Set<UInt32> = []
    /// Windows whose question for the consent (W-136) got Not Now: until the connection ends, as the consent itself.
    @ObservationIgnored private var postponedConsents: Set<UInt32> = []
    /// Open windows that are entire screens: a system dialog (M-21) is not announced over them.
    @ObservationIgnored private var displayWindows: Set<UInt32> = []
    /// Encoding of each stream, for the overlay.
    @ObservationIgnored private var encodings: [UInt32: EncodingProfile] = [:]
    /// What the client last measured of each stream (`show(_:for:)`), for the idle values (G-78).
    @ObservationIgnored private var clientStats: [UInt32: StreamStats] = [:]
    @ObservationIgnored private var overlays: [UInt32: OverlayContent] = [:]
    @ObservationIgnored private var audioLine: OverlayContent.Line?
    @ObservationIgnored private var lastAudioStats: HostAudioPlayer.Stats?
    @ObservationIgnored private var clock = ClockOffsetEstimator()
    @ObservationIgnored private var pingTask: Task<Void, Never>?
    @ObservationIgnored private var lastHeard: UInt64 = 0
    /// What the server was told about the keyboard type: the hello's, then what keys said (protocol 26).
    @ObservationIgnored private var keyboardTypeSync = KeyboardTypeSync()
    @ObservationIgnored var silenceLimit: UInt64 = HostConnection.defaultSilenceLimit
    @ObservationIgnored var pingInterval: Duration = .seconds(1)
    /// Change count of the local pasteboard last sent to (or received from) this server. Starts unknown,
    /// so whatever was copied before connecting is available on the server after the first focus.
    @ObservationIgnored private var lastClipboardChangeCount: Int?
    /// The server only sends its cursor when the shape changes; windows opened later start with the last one.
    @ObservationIgnored private var remoteCursor: CursorImage?
    @ObservationIgnored private var hasConnected = false
    @ObservationIgnored private var isDisconnecting = false
    @ObservationIgnored private var reconnectTask: Task<Void, Never>?
    @ObservationIgnored private var windowListRefreshTask: Task<Void, Never>?
    /// Windows waiting for their stream after a reconnect, by remote window ID.
    @ObservationIgnored private var pendingReattach: [UInt32: any RemoteWindowSession] = [:]
    /// Gives up on `pendingReattach` after `reattachTimeout`. Belongs to one connection: cancelled when it drops, so
    /// that a timer from the earlier one cannot close the windows waiting on the next.
    @ObservationIgnored private var reattachTask: Task<Void, Never>?
    /// Counts the connections that were answered with `helloAck`. A window's callbacks belong to the connection they
    /// were bound on: stream IDs are numbered per connection, so an old ID may name another window's stream on a new one.
    @ObservationIgnored private var connectionGeneration = 0
    /// Apps whose icon has been asked for, by bundle ID.
    @ObservationIgnored private var requestedIcons: Set<String> = []
    /// Apps whose icon the server has answered for, on this connection or an earlier one of this object. A request
    /// still open when the connection ended is asked again after the next app list.
    @ObservationIgnored private var answeredIcons: Set<String> = []
    /// The icons kept from earlier connections (G-46): shown until the server answers, then kept up to date.
    @ObservationIgnored private let iconCache: AppIconCache?
    /// Apps with a kept icon, which is only checked again: the requests wait until the window thumbnails are here and
    /// then go a few at a time. The server answers requests one after the other (Windows) or from the main thread (Mac),
    /// and replies share the one connection with the thumbnails and the video, so a burst of icons would hold back
    /// the windows the user came for.
    @ObservationIgnored private var deferredIconChecks: [String] = []
    @ObservationIgnored private var iconChecksInFlight: Set<String> = []
    /// The windows whose thumbnail was asked for and has not come.
    @ObservationIgnored private var pendingThumbnailIDs: Set<UInt32> = []
    /// Set when the thumbnails are here, or `iconCheckFallbackDelay` has passed; reset when the connection ends.
    @ObservationIgnored private var canCheckIcons = false
    @ObservationIgnored private var iconCheckFallbackTask: Task<Void, Never>?
    /// The `LaunchableApp.modifiedAt` each kept icon was made for (from the cache, or what the server last said): an
    /// app listed with that date has the icon already, so it is not asked for at all.
    @ObservationIgnored private var iconModifiedDates: [String: Int64] = [:]
    static let maximumIconChecksInFlight = 4
    /// A thumbnail that never comes (it failed) must not hold the checks back for good.
    @ObservationIgnored var iconCheckFallbackDelay: Duration = .seconds(2)
    /// The PNG icons the server sent, and the apps it has none for, to put on notifications.
    @ObservationIgnored private var iconPNGs: [String: Data] = [:]
    @ObservationIgnored private var appsWithoutIcon: Set<String> = []
    /// Notifications held back until the icon of their app arrives (or `notificationIconWait` is over).
    @ObservationIgnored private var notificationsAwaitingIcon: [String: [RemoteNotification]] = [:]
    static let notificationIconWait: Duration = .milliseconds(700)
    /// The windows whose stream was asked for, also after a reconnect, and has not come: none is asked for twice.
    @ObservationIgnored private var pendingOpenWindowIDs: Set<UInt32> = []
    /// Those of them only "Headless Mode" asked for: nobody wants them once the mode is over.
    @ObservationIgnored private var controlsOpenWindowIDs: Set<UInt32> = []
    /// Those nobody wants any more: the stream is closed when it comes, unless the window is asked for again before.
    @ObservationIgnored private var abandonedOpenWindowIDs: Set<UInt32> = []
    /// The windows the user opened while they waited for their stream after a reconnect: that goes into the history.
    @ObservationIgnored private var openedWhileWaiting: Set<UInt32> = []
    /// The top-level streams closed here on this connection: a child of theirs that was on its way is closed as well.
    @ObservationIgnored private var closedParentStreamIDs: Set<UInt32> = []
    /// App names of the latest notifications, for the message when a click finds the app without a window.
    @ObservationIgnored private var notificationAppNames: [UInt32: String] = [:]
    /// A click on a notification while disconnected, sent when the connection is back.
    @ObservationIgnored private var pendingNotificationOpen: (id: UInt32, appID: String?)?
    /// Only unsent launcher requests; never replay a launch after a transport failure.
    @ObservationIgnored private var pendingAppLaunches: [String] = []
    @ObservationIgnored private var appLaunchWindowIDs: Set<UInt32> = []

    public var displayName: String { serverName ?? host }

    public func supports(_ capability: ServerCapability) -> Bool {
        serverCapabilities?.contains(capability) ?? true
    }
    /// Whether the server offers its desktop widgets (protocol 29): only a Mac server that says so.
    public var supportsWidgets: Bool {
        state == .connected && (serverCapabilities?.contains(.widgets) ?? false)
    }

    /// The widget keys the user chose for this server, in their order.
    public var chosenWidgetKeys: [String] { settings.widgetSelection.keys(hostKey: hostKey) }

    public func setChosenWidgetKeys(_ keys: [String]) {
        settings.widgetSelection.set(keys, hostKey: hostKey)
        if !widgetsForPicker, let list = widgetList { widgetsListed(list) }
    }

    /// The chosen widgets the server has now, in the chosen order.
    public var chosenWidgets: [WidgetInfo] {
        WidgetSelection.resolve(keys: chosenWidgetKeys, in: widgetList?.widgets ?? [])
    }

    /// The widgets come on screen: the overlay's chosen ones, asked for every two seconds, or every widget for the picker,
    /// pictured once (Codex R7), also after a lost connection comes back, until `hideWidgets(token:)` with the token returned here.
    @discardableResult
    public func showWidgets(forPicker: Bool) -> UInt64 {
        widgetsForPicker = forPicker
        perform(widgetRefresh.show(now: Self.widgetNow(), mode: forPicker ? .picker : .overlay))
        startWidgetTicker()
        return widgetRefresh.token
    }

    /// The widgets of the show `token` leave the screen (closed, or the app went to the background). A view that leaves
    /// after another came (a sheet's dismissal after the overlay appeared) names an older token and changes nothing.
    public func hideWidgets(token: UInt64) {
        guard widgetRefresh.hide(token: token) else { return }
        widgetTicker?.cancel()
        widgetTicker = nil
    }

    private func startWidgetTicker() {
        widgetTicker?.cancel()
        widgetTicker = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(500))
                guard let self, !Task.isCancelled else { return }
                self.perform(self.widgetRefresh.tick(now: Self.widgetNow()))
            }
        }
    }

    private static func widgetNow() -> Double { Double(HostClock.now()) / 1_000_000_000 }

    private func perform(_ request: WidgetRefresh.Request?) {
        switch request {
        case .list: send(.listWidgets)
        case .pictures(let generation, let windowIDs):
            // The client's own display scale: a tile is drawn at most at the widget's size.
            let scale = max(1, platform.mainDisplayScale)
            send(.requestWidgetPictures(WidgetPictureRequest(generation: generation, windowIDs: windowIDs, scale: scale)))
        case nil: break
        }
    }

    private func widgetsListed(_ list: WidgetList) {
        let wanted = widgetsForPicker ? list.widgets.map(\.windowID) : chosenWidgets.map(\.windowID)
        perform(widgetRefresh.listed(generation: list.generation, wanted: wanted, now: Self.widgetNow()))
    }

    /// Whether the server reproduces game controllers with a virtual one (protocol 19). Unlike the older features, a
    /// server that names no capabilities has none: it depends on a driver the server's user installs.
    private var hasVirtualGamepad: Bool {
        serverCapabilities?.contains(.virtualGamepad) ?? false
    }
    /// Identifies the server across reconnects and launches.
    public var hostKey: String { "\(host):\(port)" }

    /// An empty `pairingCode` uses the one saved after the last successful connection to this host.
    init(host: String, port: UInt16, pairingCode: String, platform: any ClientPlatform, settings: ClientSettings,
         servers: SavedServerStore, iconCache: AppIconCache? = nil) {
        self.host = host
        self.port = port
        self.platform = platform
        self.settings = settings
        self.servers = servers
        self.iconCache = iconCache
        self.pairingCode = pairingCode.isEmpty ? servers.pairingCode(host: host, port: port) ?? "" : pairingCode
        connection = MessageConnection(host: host, port: port)
        connectionBox.set(connection)
        fileEndpoint = makeFileEndpoint()
        showCachedIcons()
    }

    /// Puts the icons kept from earlier connections where the server's own would go. An icon the server has already
    /// answered for is newer than the copy, so it stays.
    private func showCachedIcons() {
        guard let iconCache else { return }
        let hostKey = hostKey
        Task { [weak self] in
            let icons = await iconCache.load(hostKey: hostKey)
            guard let self else { return }
            for (bundleID, icon) in icons where iconPNGs[bundleID] == nil && !appsWithoutIcon.contains(bundleID) {
                guard let image = Self.image(icon.png) else { continue }
                iconPNGs[bundleID] = icon.png
                iconModifiedDates[bundleID] = icon.modifiedAt
                appIcons[bundleID] = image
                platform.appIconReceived(icon.png, bundleID: bundleID, hostKey: hostKey)
                postNotifications(awaitingIconOf: bundleID)
            }
        }
    }

    /// Files travel on their own queue, beside video: control replies and chunks go straight to the connection.
    private func makeFileEndpoint() -> FileTransferEndpoint {
        let box = connectionBox
        let root = (FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first ?? FileManager.default.temporaryDirectory)
            .appending(path: "DeskMelt/Incoming", directoryHint: .isDirectory)
        DispatchQueue.global(qos: .utility).async { FileStaging.removeStale(in: root) }
        return FileTransferEndpoint(
            configuration: .init(ids: FileOffer.clientIDs, stagingRoot: root, quarantinesReceivedFiles: false,
                                 refusal: { [dragOuts, screenshotRequests] offer in
                                     // Only the files of a drag the user is making are taken from the server.
                                     if case .dragOut(let dragID) = offer.purpose, dragOuts.streamID(of: dragID) != nil { return nil }
                                     if case .screenshot(let requestID) = offer.purpose, screenshotRequests.contains(requestID) { return nil }
                                     return "Not supported"
                                 }),
            send: { box.send(.control($0)) },
            sendPacket: { box.send(.file($0)) },
            onUpdate: { [weak self] update in
                DispatchQueue.main.async { self?.fileTransferUpdated(update) }
            },
            onReceived: { [weak self] offer, urls in
                DispatchQueue.main.async { self?.fileReceived(offer, urls: urls) }
            })
    }

    func connect() {
        let connection = connection
        let fileEndpoint = fileEndpoint
        connection.start { [weak self, router, audioPlayer] event in
            if case .message(.file(let packet)) = event {
                fileEndpoint?.receive(packet)
                return
            }
            // Transfer messages are handled on the endpoint's queue; acknowledgements pace the sender.
            if case .message(.control(let message)) = event, fileEndpoint?.handle(message) == true {
                return
            }
            // Video and audio stay off the main actor; everything else is handled there.
            if case .message(.video(let packet)) = event {
                router.handle(packet) { connection.send(.control($0)) }
                return
            }
            if case .message(.audio(let packet)) = event {
                audioPlayer.handle(packet)
                return
            }
            // Started from here so that it reaches the player before the packets that follow it.
            if case .message(.control(.audioStarted(let format))) = event {
                audioPlayer.start(format)
                return
            }
            // A plain main-queue block rather than a Task: handling can open, close or minimize windows, which may
            // run nested event loops, and those should not run inside a Swift task (see §13, client crash).
            DispatchQueue.main.async {
                // Events of a connection that has been replaced by a reconnect are stale.
                guard let self, self.connection === connection else { return }
                self.handle(event)
            }
        }
    }

    func disconnect() {
        isDisconnecting = true
        pendingAppLaunches.removeAll()
        appLaunchWindowIDs.removeAll()
        gamepadChannel.deactivate()
        reconnectTask?.cancel()
        windowListRefreshTask?.cancel()
        guard case .reconnecting = state else {
            // Closing the connection brings `.closed`, which closes the windows.
            connection.cancel()
            return
        }
        // While it waits to reconnect the lost connection is closed already and says nothing more, and an attempt may be
        // opening: the attempt is cancelled and forgotten (its events are stale) and the close is done here (G-90; the
        // Rust driver does the same when there is no socket to close).
        let attempt = connection
        connection = MessageConnection(host: host, port: port)
        attempt.cancel()
        handle(MessageConnection.Event.closed(reason: nil))
    }

    /// Hides the last error (the user dismissed it). The next action clears it as well.
    public func clearError() {
        lastError = nil
    }

    public func refreshWindows() {
        send(.listWindows)
        send(.listApps)
    }

    public func open(_ window: WindowInfo) {
        open(windowID: window.windowID, isMinimized: window.isMinimized == true)
    }

    private func open(windowID: UInt32, isMinimized: Bool = false) {
        guard state == .connected else { return }
        if controls != nil {
            // Asked for by name (Open Entire Screen in a message): that is what the controls work on now.
            follow { $0.choose(.window(topLevelID(of: windowID))) }
            return
        }
        openWindow(windowID: windowID, isMinimized: isMinimized)
    }

    private func openWindow(windowID: UInt32, isMinimized: Bool = false, isForControls: Bool = false) {
        // One that is on its way already is the user's from now on; one that was given up serves the controls as well.
        let wasAbandoned = abandonedOpenWindowIDs.remove(windowID) != nil
        if !isForControls { controlsOpenWindowIDs.remove(windowID) }
        if let waiting = pendingReattach[windowID] {
            // It waits for the stream that was asked for after the reconnect.
            if !isForControls { openedWhileWaiting.insert(windowID) }
            waiting.present()
            return
        }
        if let session = windowSessions.values.first(where: { $0.windowID == windowID }) {
            let isAppLaunch = appLaunchWindowIDs.remove(windowID) != nil
            if isMinimized || windows.first(where: { $0.windowID == windowID })?.isMinimized == true {
                guard sessionState?.acceptsInput != false else { return }
                send(.setWindowMinimized(streamID: session.streamID, isMinimized: false))
            }
            session.present()
            if isAppLaunch { platform.didPresentAppLaunch(session) }
            if session.parentStreamID == nil, let info = historyWindowInfo[session.streamID] { recordPresentedWindow(info) }
            return
        }
        let isNew = pendingOpenWindowIDs.insert(windowID).inserted
        if isForControls, isNew || wasAbandoned { controlsOpenWindowIDs.insert(windowID) }
        guard isNew else { return }
        lastError = nil
        // The window opens on the main screen; it reports a different scale if it ends up elsewhere.
        send(.openStream(OpenStream(windowID: windowID, clientScale: platform.mainDisplayScale,
                                    priority: settings.priority)))
    }

    /// Launches or reopens an offered remote app, then shows the window reported by the server.
    public func launch(_ app: LaunchableApp) {
        launch(bundleID: app.bundleID)
    }

    /// Opens a saved launcher when authentication finishes, coalescing repeated local requests.
    public func requestLaunch(bundleID: String) {
        guard !bundleID.isEmpty, !isDisconnecting else { return }
        switch state {
        case .connected:
            launch(bundleID: bundleID)
        case .connecting, .reconnecting:
            if !pendingAppLaunches.contains(bundleID) { pendingAppLaunches.append(bundleID) }
        case .closed, .failed:
            break
        }
    }

    private func launch(bundleID: String) {
        guard state == .connected, !launchingApps.contains(bundleID) else { return }
        guard supports(.appLaunch) else {
            lastError = L10n.text("This server does not support opening apps.")
            return
        }
        launchingApps.insert(bundleID)
        lastError = nil
        recordPresentedApp(bundleID)
        send(.launchApp(bundleID: bundleID))
    }

    /// Presses the remote window's close button, allowing the app to ask to save.
    public func closeRemote(_ window: WindowInfo) {
        guard !window.isDisplay else { return }
        send(.closeRemoteWindow(windowID: window.windowID))
    }

    /// Requests normal termination of an app on the remote Mac.
    public func quit(bundleID: String) {
        send(.quitApp(bundleID: bundleID))
    }

    /// Closes this client's session while leaving the remote window open. A child window the list has too (a settings window)
    /// is closed by itself: its parent stays.
    public func stopViewing(windowID: UInt32) {
        let sessions = windowSessions.values.filter { $0.windowID == windowID }
        // One of `pendingReattach` waits for its stream after a reconnect, which is closed when it comes (`windowClosed`).
        (sessions.first { $0.parentStreamID == nil } ?? pendingReattach[windowID] ?? sessions.first)?.close()
    }

    /// Something the user pasted on purpose makes the server's clipboard: where reading the pasteboard shows a
    /// permission alert (iOS), nothing is sent when a window comes to the front, only this.
    public func sendClipboard(_ content: ClipboardContent) {
        guard settings.sharesClipboard else { return }
        lastClipboardChangeCount = platform.clipboard?.changeCount
        send(.clipboard(content))
    }

    /// Tries again at once while waiting to reconnect, e.g. when the app comes back from the background.
    public func reconnectNow() {
        guard case .reconnecting(let attempt) = state, let step = ReconnectPolicy.reconnectNow(attempt: attempt) else { return }
        reconnectTask?.cancel()
        perform(step, reason: nil)
    }

    /// Whether files can be dropped on this server's windows: the setting is on and the server takes them.
    public var acceptsFileDrops: Bool { settings.transfersFiles && supports(.fileDrop) }

    /// Sends files dropped on the window of `streamID`; the server drops them where `position` is, or saves them.
    public func sendFiles(_ urls: [URL], to streamID: UInt32, at position: NormalizedPoint,
                          onFinished: (@MainActor @Sendable () -> Void)? = nil) {
        guard acceptsFileDrops else {
            let reason = settings.transfersFiles ? L10n.text("This server does not accept files.")
                : L10n.text("File transfer is turned off in Settings.")
            fileTransferUpdated(FileTransferUpdate(
                transferID: 0, direction: .sending, purpose: .drop(streamID: streamID, position: position),
                name: urls.first?.lastPathComponent ?? "", itemCount: urls.count, totalBytes: 0, doneBytes: 0,
                phase: .failed(reason)))
            onFinished?()
            return
        }
        guard let fileEndpoint else {
            fileTransferUpdated(FileTransferUpdate(
                transferID: 0, direction: .sending, purpose: .drop(streamID: streamID, position: position),
                name: urls.first?.lastPathComponent ?? "", itemCount: urls.count, totalBytes: 0, doneBytes: 0,
                phase: .failed(L10n.text("Not connected."))))
            onFinished?()
            return
        }
        fileEndpoint.offer(urls: urls, purpose: .drop(streamID: streamID, position: position)) {
            guard let onFinished else { return }
            DispatchQueue.main.async { onFinished() }
        }
    }

    /// Whether the server lets the user pull files out of its windows and the setting allows it.
    public var acceptsFileDragOut: Bool { settings.transfersFiles && supports(.fileDragOut) }

    private var nextDragID: UInt32 = 1

    /// The pointer left the window of `streamID` during a forwarded drag: asks the server whether it carries files.
    private func probeDragOut(streamID: UInt32, at position: NormalizedPoint) {
        guard acceptsFileDragOut else {
            windowSessions[streamID]?.dragOutOffered(dragID: 0, items: nil)
            return
        }
        let dragID = nextDragID
        nextDragID = nextDragID == .max ? 1 : nextDragID + 1
        dragOuts.set(streamID: streamID, for: dragID)
        send(.probeDragOut(streamID: streamID, dragID: dragID, position: position))
    }

    private func dragOutOffered(dragID: UInt32, items: [FileItem]?) {
        guard let streamID = dragOuts.streamID(of: dragID) else { return }
        if items == nil { dragOuts.remove(dragID) }
        windowSessions[streamID]?.dragOutOffered(dragID: dragID, items: items)
    }

    private func fileReceived(_ offer: FileOffer, urls: [URL]) {
        switch offer.purpose {
        case .dragOut: dragOutReceived(offer, urls: urls)
        case .screenshot(let requestID):
            // The file stays in the staging folder for the caller to move; leftovers go with the stale ones.
            if let url = urls.first { finishScreenshot(requestID, .success(url)) }
            else { finishScreenshot(requestID, .failure(.failed(L10n.text("The picture did not arrive.")))) }
            fileEndpoint?.finishReceiving(transferID: offer.transferID, outcome: .received)
        case .drop, .save: break
        }
    }

    /// Asks the server for a lossless PNG of the window or display of `streamID`, at the server's own resolution
    /// (protocol 17). `completion` gets the file in a folder that stays for the caller to move it from.
    public func requestScreenshot(streamID: UInt32, completion: @escaping (Result<URL, ScreenshotError>) -> Void) {
        guard state == .connected, supports(.screenshot) else { return completion(.failure(.unsupported)) }
        let requestID = nextScreenshotID
        nextScreenshotID = nextScreenshotID == .max ? 1 : nextScreenshotID + 1
        screenshotRequests.insert(requestID)
        screenshotCompletions[requestID] = completion
        send(.requestScreenshot(streamID: streamID, requestID: requestID))
        DispatchQueue.main.asyncAfter(deadline: .now() + 60) { [weak self] in
            MainActor.assumeIsolated { self?.finishScreenshot(requestID, .failure(.timedOut)) }
        }
    }

    private func finishScreenshot(_ requestID: UInt32, _ result: Result<URL, ScreenshotError>) {
        screenshotRequests.remove(requestID)
        screenshotCompletions.removeValue(forKey: requestID)?(result)
    }

    private func dragOutReceived(_ offer: FileOffer, urls: [URL]) {
        guard case .dragOut(let dragID) = offer.purpose else { return }
        if let streamID = dragOuts.streamID(of: dragID) { windowSessions[streamID]?.dragOutArrived(dragID: dragID, urls: urls) }
        // The entry stays until the transfer's last progress report, which is shown where it belongs.
        fileEndpoint?.finishReceiving(transferID: offer.transferID, outcome: .received)
    }

    /// Progress of a transfer, shown over the window it belongs to (or the key window).
    private func fileTransferUpdated(_ report: FileTransferUpdate) {
        // Transfer IDs are only unique within this connection; the windows that show them may show other servers' too.
        // Pictures have their own completion instead of a progress row; failures still complete the request.
        if case .screenshot(let requestID) = report.purpose {
            switch report.phase {
            case .failed(let reason), .finished(.failed(let reason)):
                finishScreenshot(requestID, .failure(.failed(reason)))
            case .finished(.cancelled):
                finishScreenshot(requestID, .failure(.failed(L10n.text("Cancelled"))))
            default: break
            }
            return
        }
        var update = report
        update.connection = ObjectIdentifier(self)
        var session: (any RemoteWindowSession)?
        if case .drop(let streamID, _) = update.purpose { session = windowSessions[streamID] }
        if case .dragOut(let dragID) = update.purpose, let streamID = dragOuts.streamID(of: dragID) { session = windowSessions[streamID] }
        session = session ?? windowSessions.values.first { $0.isKey } ?? windowSessions.values.first
        session?.showTransfer(update)
        // Those still in the queue are not transferring anything yet.
        if update.isFinal || update.phase == .queued {
            transferProgress[update.transferID] = nil
        } else {
            transferProgress[update.transferID] = update.doneBytes
        }
        if update.isFinal, case .dragOut(let dragID) = update.purpose { dragOuts.remove(dragID) }
    }

    /// Types the password into the server's lock screen. The password is not kept.
    public func unlock(password: String) {
        lastError = nil
        send(.unlockScreen(password: password))
    }

    private func send(_ message: ControlMessage) {
        connection.send(.control(message))
    }

    /// Input for a stream, from the window that owns it on the connection it was bound on. A key's release also goes
    /// when the stream is gone (a window that closes lets go of the keys it holds after `streamEnded` took it out): the
    /// server lets go of the keys it knows are down, and ignores the rest. Not from an earlier connection, whose keys the
    /// server let go of when it dropped.
    private func sendInput(_ event: InputEvent, streamID: UInt32, from session: any RemoteWindowSession, generation: Int) {
        guard generation == connectionGeneration, state == .connected else { return }
        let owner = windowSessions[streamID]
        guard owner === session || (owner == nil && Self.isKeyRelease(event)) else { return }
        // A keyboard type that was learned after the hello (the platform's `keyboardType` follows what the keys showed) goes to
        // the server before the key it applies to; the connection keeps the order.
        if Self.isKey(event),
           let message = keyboardTypeSync.message(wanted: platform.keyboardType, isMacServer: serverPlatform == .macOS) {
            send(message)
        }
        send(.input(streamID: streamID, event: event))
    }

    private static func isKey(_ event: InputEvent) -> Bool {
        switch event {
        case .key, .flagsChanged: true
        default: false
        }
    }

    private static func isKeyRelease(_ event: InputEvent) -> Bool {
        switch event {
        case .key(_, false, _, _), .flagsChanged: true
        default: false
        }
    }

    func handle(_ event: MessageConnection.Event) {
        switch event {
        case .ready:
            keyboardTypeSync.helloSent(platform.keyboardType)
            send(.hello(Hello(appVersion: Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "?",
                              deviceName: platform.deviceName, pairingCode: pairingCode, keyboardType: platform.keyboardType,
                              rightCommandIsWindowsKey: settings.sendsRightCommandAsWindowsKey ? true : nil,
                              acceptsVideoCanvas: platform.acceptsVideoCanvas ? true : nil,
                              drawsRemotePointer: platform.drawsRemotePointer ? true : nil)))
        case .message(.control(let message)):
            lastHeard = HostClock.now()
            handle(message)
        case .message(.video), .message(.audio), .message(.file), .message(.gamepad):
            break
        case .closed(let reason):
            lastHeard = 0
            hasWindowList = false
            requestedIcons.formIntersection(answeredIcons)
            iconChecksInFlight.removeAll()
            pendingThumbnailIDs.removeAll()
            // The server numbers its lists from 1 again on the next connection: the old list and pictures go, so that a
            // picture is never shown for another widget with the same window ID. Whether the widgets are shown stays.
            widgetRefresh.disconnected()
            widgetTicker?.cancel()
            widgetTicker = nil
            widgetList = nil
            widgetPictures = [:]
            canCheckIcons = false
            iconCheckFallbackTask?.cancel()
            iconCheckFallbackTask = nil
            pendingAppLaunches.removeAll()
            appLaunchWindowIDs.removeAll()
            gamepadChannel.deactivate()
            fileEndpoint?.cancelAll()
            launchingApps.removeAll()
            pendingOpenWindowIDs.removeAll()
            controlsOpenWindowIDs.removeAll()
            abandonedOpenWindowIDs.removeAll()
            openedWhileWaiting.removeAll()
            closedParentStreamIDs.removeAll()
            pingTask?.cancel()
            reattachTask?.cancel()
            reattachTask = nil
            // Windows still waiting for their stream are as disconnected as the others.
            pendingReattach.values.forEach { $0.showStatus(.reconnecting) }
            controls?.disconnected()
            router.detachAll()
            audioPlayer.stop()
            let attempt: Int? = if case .reconnecting(let attempt) = state { attempt } else { nil }
            let step = ReconnectPolicy.afterClose(isDisconnecting: isDisconnecting, hasConnected: hasConnected, attempt: attempt)
            if attempt == nil, case .retry = step { closeDialogsForReconnect() }
            perform(step, reason: reason)
            // Clear requests even if the server had not offered their files before the connection ended.
            for requestID in Array(screenshotCompletions.keys) {
                finishScreenshot(requestID, .failure(.failed(reason ?? L10n.text("The picture did not arrive."))))
            }
        }
    }

    /// The connection was up and is lost: keeps the user's windows (dialogs close; the server reopens none of them) while
    /// it tries to come back.
    private func closeDialogsForReconnect() {
        for (streamID, session) in windowSessions where session.parentStreamID != nil {
            windowSessions.removeValue(forKey: streamID)
            forgetStream(streamID)
            forgetStatusFacts(of: session.windowID)
            session.close()
        }
        windowSessions.values.forEach { $0.showStatus(.reconnecting) }
    }

    /// Does what `ReconnectPolicy` decided.
    private func perform(_ step: ReconnectPolicy.Step, reason: String?) {
        switch step {
        case .close:
            state = .closed
            closeAllWindows()
            controlsOnlyEnded()
        case .fail:
            state = reason.map(State.failed) ?? .closed
            closeAllWindows()
            controlsOnlyEnded()
        case .giveUp:
            state = .failed(L10n.text("Could not reconnect."))
            closeAllWindows()
            controlsOnlyEnded()
        case .retry(let attempt, let delay):
            scheduleReconnect(attempt: attempt, delay: delay)
        }
    }

    private func scheduleReconnect(attempt: Int, delay: Double) {
        state = .reconnecting(attempt: attempt)
        // The last attempt's timeout goes with it: left running, it would cancel this attempt's connection.
        reconnectTask?.cancel()
        reconnectTask = Task { [weak self] in
            try? await Task.sleep(for: .seconds(delay))
            guard let self, !Task.isCancelled, case .reconnecting = self.state else { return }
            let attemptConnection = MessageConnection(host: self.host, port: self.port)
            self.connection = attemptConnection
            self.connect()
            // If this attempt fails too, `.closed` arrives and the next attempt is scheduled from there.
            self.reconnectTask = Task { [weak self] in
                try? await Task.sleep(for: .seconds(ReconnectPolicy.attemptTimeout))
                guard let self, !Task.isCancelled, case .reconnecting = self.state, self.connection === attemptConnection else { return }
                attemptConnection.cancel()
            }
        }
    }

    /// A stream ended because its window closed (or the user stopped viewing it): asks the server for the list again,
    /// which is the truth either way. Waits a little because the server's list may still show a window that is closing,
    /// and merges several windows closed in a row into one request.
    private func scheduleWindowListRefresh() {
        windowListRefreshTask?.cancel()
        windowListRefreshTask = Task { [weak self] in
            try? await Task.sleep(for: Self.windowListRefreshDelay)
            guard let self, !Task.isCancelled, self.state == .connected else { return }
            self.send(.listWindows)
        }
    }

    /// Closes every window of this server, including those still waiting for their stream after a reconnect.
    private func closeAllWindows() {
        reattachTask?.cancel()
        reattachTask = nil
        historyWindowInfo.removeAll()
        forgetAllStreams()
        inputBlockedWindows.removeAll()
        dismissedInputNotices.removeAll()
        postponedConsents.removeAll()
        displayWindows.removeAll()
        let sessions = Array(windowSessions.values) + Array(pendingReattach.values)
        pendingReattach.removeAll()
        windowSessions.removeAll()
        sessions.forEach { $0.close() }
    }

    /// After a reconnect, asks for the windows that were open again and gives up on those that do not come back.
    /// Windows that were still waiting when the connection dropped again are asked for once more.
    private func reattachWindows() {
        historyWindowInfo.removeAll()
        // The streams are numbered again by the new connection: what was kept per stream belongs to no window now.
        forgetAllStreams()
        let sessions = Array(windowSessions.values) + Array(pendingReattach.values)
        windowSessions.removeAll()
        pendingReattach.removeAll()
        for session in sessions {
            pendingReattach[session.windowID] = session
            pendingOpenWindowIDs.insert(session.windowID)
            send(.openStream(OpenStream(windowID: session.windowID, clientScale: session.displayScale, priority: settings.priority)))
        }
        reattachTask?.cancel()
        reattachTask = Task { [weak self] in
            try? await Task.sleep(for: Self.reattachTimeout)
            guard let self, !Task.isCancelled else { return }
            let gone = self.pendingReattach.values
            self.pendingReattach.removeAll()
            gone.forEach { session in
                // From here on the controls alone may still want it.
                if self.controls != nil { self.controlsOpenWindowIDs.insert(session.windowID) }
                self.forgetStatusFacts(of: session.windowID)
                session.close()
                if session.parentStreamID == nil { self.follow { $0.ended(session.windowID) } }
            }
        }
    }

    func handle(_ message: ControlMessage) {
        switch message {
        case .helloAck(let ack):
            let isReconnect = hasConnected
            connectionGeneration += 1
            state = .connected
            hasConnected = true
            // Every connection asks anew, and only where its own first session state says that the PC allows it.
            hasElevatedConsent = false
            postponedConsents.removeAll()
            sessionState?.isElevatedInputAllowed = nil
            reconnectTask?.cancel()
            let isRestarted = serverInstanceID != nil && ack.serverInstanceID != nil && serverInstanceID != ack.serverInstanceID
            serverPlatform = ack.platform
            serverCapabilities = ack.capabilities
            serverInstanceID = ack.serverInstanceID
            settings.windowListHistory.begin(hostKey: hostKey, instanceID: serverInstanceID)
            lastError = nil
            // Before the windows are bound again: their outputs are made for this generation.
            if hasVirtualGamepad {
                let connection = connection
                gamepadChannel.activate(generation: connectionGeneration) { connection.send(.gamepad($0)) }
            } else {
                gamepadChannel.deactivate()
            }
            supportsControlsOnly = ack.supportsControlsOnly == true
            if controls != nil {
                // Before its windows' streams: the server must not take them for a display's.
                if supportsControlsOnly { send(.setControlsOnly(isEnabled: true)) }
                controls?.connected(followsOthers: supportsControlsOnly, keepsWindows: !isRestarted)
            }
            if isReconnect {
                if isRestarted { closeAllWindows() } else { reattachWindows() }
            }
            if let code = ack.pairingCode, !code.isEmpty { pairingCode = code }
            servers.record(host: host, port: port, pairingCode: pairingCode, name: ack.serverName, serverID: ack.serverID, serverPlatform: ack.platform)
            serverName = ack.serverName
            defaultEncoding = ack.defaultEncoding
            refreshWindows()
            send(.setAudio(mode: audioMode))
            applyNotificationForwarding()
            if let pending = pendingNotificationOpen {
                pendingNotificationOpen = nil
                send(.openNotification(id: pending.id, appID: pending.appID))
            }
            let launches = pendingAppLaunches
            pendingAppLaunches.removeAll()
            for bundleID in launches { launch(bundleID: bundleID) }
            // Widgets still on screen from before a lost connection are listed again (review c31532d..09b174a).
            if supportsWidgets {
                perform(widgetRefresh.connected(now: Self.widgetNow()))
                if widgetRefresh.isShown { startWidgetTicker() }
            }
            lastHeard = HostClock.now()
            startPinging()
        case .error(let text, let windowID?):
            // This window could not be opened; what else was asked for still comes.
            lastError = text
            appLaunchWindowIDs.remove(windowID)
            pendingOpenWindowIDs.remove(windowID)
            controlsOpenWindowIDs.remove(windowID)
            abandonedOpenWindowIDs.remove(windowID)
            if let session = pendingReattach.removeValue(forKey: windowID) {
                // It does not come back after the reconnect: no need to wait for the timer.
                forgetStatusFacts(of: windowID)
                session.close()
                follow { $0.ended(windowID) }
            } else {
                follow { $0.failed(windowID) }
            }
        case .error(let text, nil):
            lastError = text
            pendingAppLaunches.removeAll()
            launchingApps.removeAll()
            if !supportsControlsOnly {
                // It may be about any window. A server that knows the controls names the window it could not open.
                appLaunchWindowIDs.removeAll()
                pendingOpenWindowIDs.removeAll()
            }
            follow { $0.failed(nil) }
        case .appList(let list):
            apps = list
            for app in list {
                let bundleID = app.bundleID
                if iconPNGs[bundleID] != nil, let date = app.modifiedAt, iconModifiedDates[bundleID] == date {
                    // The copy is of this very version of the app: nothing to ask the server.
                    continue
                }
                if iconPNGs[bundleID] == nil || app.modifiedAt != nil {
                    // No copy, or the app changed since it was made: the tile lacks the right icon, so ask at once.
                    if requestedIcons.insert(bundleID).inserted { send(.requestAppIcon(bundleID: bundleID)) }
                } else if !requestedIcons.contains(bundleID), !deferredIconChecks.contains(bundleID) {
                    // The server gives no date: only comparing the icons tells, which can wait for the windows
                    // (`checkKeptIcons`).
                    deferredIconChecks.append(bundleID)
                }
            }
            checkKeptIcons()
        case .appLaunched(let bundleID, let windowID):
            let wasLaunching = launchingApps.remove(bundleID) != nil
            recordPresentedApp(bundleID)
            refreshWindows()
            if let windowID {
                if wasLaunching { appLaunchWindowIDs.insert(windowID) }
                open(windowID: windowID)
            } else {
                let name = apps.first { $0.bundleID == bundleID }?.name ?? bundleID
                lastError = L10n.text("\(name) has no window to show.")
            }
        case .windowList(let list):
            windows = list
            hasWindowList = true
            thumbnails = thumbnails.filter { id, _ in list.contains { $0.windowID == id && $0.isMinimized != true } }
            pendingThumbnailIDs = Set(list.filter { $0.isMinimized != true }.map(\.windowID))
            // In the order the cards are shown, so that the first cards get their pictures first (the server's list order
            // is the app-name order only).
            for window in sortedWindows(list) where window.isMinimized != true {
                send(.requestThumbnail(windowID: window.windowID, maxPixelSize: Self.thumbnailPixelSize))
            }
            if pendingThumbnailIDs.isEmpty { thumbnailsArrived() }
            // Open Entire Screen follows the screens the list offers (M-20): a message shown already is shown again
            // (review 2026-12-08: a lock that came before the list kept the guess made without it).
            windowSessions.values.filter { status(for: $0) != nil }.forEach { showStatus(of: $0) }
            follow { $0.listed(displays: list.filter(\.isDisplay).map(\.windowID), frontmost: list.first { $0.isFrontmost == true }.map { topLevelID(of: $0.windowID) }) }
        case .thumbnail(let windowID, let jpeg):
            if windows.first(where: { $0.windowID == windowID })?.isMinimized != true {
                thumbnails[windowID] = Self.image(jpeg)
            }
            pendingThumbnailIDs.remove(windowID)
            if pendingThumbnailIDs.isEmpty { thumbnailsArrived() }
        case .streamStarted(let started):
            if let parentID = started.parentStreamID, closedParentStreamIDs.contains(parentID) {
                // It was on its way when its parent was closed here.
                closeArrivedStream(started.streamID)
                return
            }
            let isWaiting = pendingReattach[started.window.windowID] != nil
            let wasOpenedMeanwhile = openedWhileWaiting.remove(started.window.windowID) != nil
            let wasRequested = pendingOpenWindowIDs.remove(started.window.windowID) != nil && (!isWaiting || wasOpenedMeanwhile)
            if started.parentStreamID == nil {
                controlsOpenWindowIDs.remove(started.window.windowID)
                if abandonedOpenWindowIDs.remove(started.window.windowID) != nil {
                    appLaunchWindowIDs.remove(started.window.windowID)
                    closeArrivedStream(started.streamID)
                    return
                }
            }
            historyWindowInfo[started.streamID] = started.window
            updateListedWindow(started.window, isMinimized: false)
            encodings[started.streamID] = started.encoding
            if let session = pendingReattach.removeValue(forKey: started.window.windowID) {
                reattach(session, to: started)
                if appLaunchWindowIDs.contains(started.window.windowID) { session.present() }
            } else {
                openWindow(for: started)
                if started.parentStreamID == nil { follow { $0.opened(started.window.windowID) } }
            }
            if appLaunchWindowIDs.remove(started.window.windowID) != nil, let session = windowSessions[started.streamID] {
                platform.didPresentAppLaunch(session)
            }
            if wasRequested && started.parentStreamID == nil, controls == nil, windowSessions[started.streamID]?.isOpen == true {
                recordPresentedWindow(started.window)
            }
        case .streamEnded(let streamID, let reason):
            // A dialog closing is routine; only report windows the user opened.
            let isTopLevel = windowSessions[streamID]?.parentStreamID == nil
            if isTopLevel { lastError = reason }
            router.detach(streamID)
            forgetStream(streamID)
            // `close()` finds the session gone and does not forget its window: a window numbered again must not inherit
            // that notice's dismissal (review R9, 2026-12-03).
            if let session = windowSessions.removeValue(forKey: streamID) {
                forgetStatusFacts(of: session.windowID)
                session.close()
                if isTopLevel { follow { $0.ended(session.windowID) } }
            }
            if isTopLevel { scheduleWindowListRefresh() }
        case .windowChanged(let change):
            let old = windowSessions[change.streamID]?.windowID
            if let old, old != change.window.windowID {
                renameListedWindow(old, to: change.window, isMinimized: change.isMinimized)
                historyWindowInfo[change.streamID] = change.window
                if windowSessions[change.streamID]?.parentStreamID == nil { controls?.renamed(old, to: change.window.windowID) }
            }
            updateListedWindow(change.window, isMinimized: change.isMinimized)
            windowSessions[change.streamID]?.apply(change)
            if let old, old != change.window.windowID { openWindowIDs = Set(windowSessions.values.map(\.windowID)) }
        case .beginWindowDrag(let streamID):
            windowSessions[streamID]?.beginWindowDrag()
        case .textCaret(let streamID, let rect, let fontSize):
            windowSessions[streamID]?.showCaret(rect, fontSize: fontSize)
        case .serverStats(let stats):
            let lines = OverlayContent.serverLines(stats)
            // A stream that went still shows its idle values in the same change as the server's lines: one overlay, not two.
            let idle = IdleStreamStats.stats(previous: clientStats[stats.streamID], serverSentFrames: stats.sentFrames)
                .flatMap { keep($0, for: stats.streamID) }
            updateOverlay(stats.streamID) {
                $0.server = lines.server
                $0.network = lines.network
                $0.diagnostics = lines.diagnostics
                if let idle {
                    $0.client = idle.client
                    $0.summary = idle.summary
                }
            }
        case .menuBar(let streamID, let menus):
            // Only the key window's app owns the menu bar; the answer may arrive after focus moved on.
            guard let session = windowSessions[streamID], session.isKey else { return }
            platform.installMenus(menus, streamID: streamID, owner: session) { [weak self] in self?.send($0) }
        case .menuUpdated(let streamID, let path, let items):
            platform.updateMenus(streamID: streamID, path: path, items: items)
        case .appIcon(let bundleID, let png):
            answeredIcons.insert(bundleID)
            iconChecksInFlight.remove(bundleID)
            defer { checkKeptIcons() }
            let date = apps.first { $0.bundleID == bundleID }?.modifiedAt
            if let png, png == iconPNGs[bundleID] {
                // The copy kept from before is still right: nothing to show again. Only the date of the app it belongs
                // to may have moved on (an update that kept the icon).
                if let date, iconModifiedDates[bundleID] != date {
                    iconModifiedDates[bundleID] = date
                    iconCache?.store(png, bundleID: bundleID, hostKey: hostKey, modifiedAt: date)
                }
                postNotifications(awaitingIconOf: bundleID)
            } else {
                receiveAppIcon(png, bundleID: bundleID, modifiedAt: date)
            }
        case .cursor(let cursor):
            remoteCursor = cursor
            windowSessions.values.forEach { $0.setCursor(cursor) }
        case .sessionState(let state):
            if sessionState?.acceptsInput == false, state.acceptsInput { lastError = nil }
            sessionState = state
            if state.isElevatedInputAllowed != true { hasElevatedConsent = false }
            windowSessions.values.forEach { showStatus(of: $0) }
        case .audioEnded(let reason):
            audioPlayer.stop()
            lastError = reason
        case .clipboard(let content):
            guard settings.sharesClipboard, let clipboard = platform.clipboard else { return }
            lastClipboardChangeCount = clipboard.write(content)
        case .pong(let clientTime, let serverTime):
            clock.add(clientSent: clientTime, serverTime: serverTime, clientReceived: HostClock.now())
            router.setClockOffset(clock.offset)
            audioPlayer.setClockOffset(clock.offset)
            gamepadChannel.setClockOffset(clock.offset)
        case .dragOutOffer(let dragID, let items):
            dragOutOffered(dragID: dragID, items: items)
        case .screenshotFailed(let requestID, let reason):
            finishScreenshot(requestID, .failure(.failed(reason)))
        case .remoteNotification(let notification):
            // DeskMelt's own notifications are what this client shows: passing them on again would loop for ever (the
            // Rust clients skip them too, `dm_core::notification::is_own_app`).
            guard settings.showsRemoteNotifications, !(notification.appID.map { OwnApp.isOwn(appID: $0) } ?? false) else { return }
            if notificationAppNames.count >= 50 { notificationAppNames.removeAll() }
            notificationAppNames[notification.id] = notification.appName
            showNotification(notification)
        case .notificationOpened(let id, let windowID):
            let appName = notificationAppNames.removeValue(forKey: id)
            refreshWindows()
            if let windowID {
                open(windowID: windowID)
            } else {
                lastError = L10n.text("\(appName ?? displayName) has no window to show.")
            }
        case .widgetList(let list):
            widgetList = list
            widgetPictures = widgetPictures.filter { id, _ in list.widgets.contains { $0.windowID == id } }
            widgetsListed(list)
        case .widgetPictures(let answer):
            if widgetRefresh.accepts(generation: answer.generation) {
                for picture in answer.pictures {
                    guard let jpeg = picture.jpeg, let image = Self.image(jpeg) else { continue }
                    widgetPictureCount += 1
                    widgetPictures[picture.windowID] = WidgetPictureImage(image: image, revision: widgetPictureCount)
                }
            }
            let allSucceeded = answer.pictures.allSatisfy { $0.jpeg != nil }
            perform(widgetRefresh.pictured(
                generation: answer.generation, windowIDs: answer.pictures.map(\.windowID),
                allSucceeded: allSucceeded, now: Self.widgetNow()))
        case .windowOpenedByInput(let window):
            // A window of its own the user's operation brought up on the server (G-100), such as a new Finder window.
            refreshWindows()
            if controls != nil { follow { $0.openedByInput(topLevelID(of: window.windowID)) } } else { open(windowID: window.windowID) }
        case .controlTarget(let window):
            // A window that is new here is not in the list the user chooses from yet.
            if let window, !windows.contains(where: { $0.windowID == window.windowID }) { refreshWindows() }
            follow { $0.told(target: window.map { topLevelID(of: $0.windowID) }) }
        case .remotePointer(let streamID, let position):
            windowSessions[streamID]?.setRemotePointer(position)
        case .hello, .listWindows, .requestThumbnail, .openStream, .closeStream, .requestKeyFrame, .ping, .focusWindow, .input,
             .resizeWindow, .setWindowMinimized, .closeWindow, .setStreamPreferences, .setStreamActivity, .setKeyboardType, .requestMenuBar, .refreshMenu, .pressMenuItem, .frameAck, .setAudio, .audioStarted, .unlockScreen,
             .requestAppIcon, .setCaretTracking, .listApps, .launchApp, .closeRemoteWindow, .quitApp,
             .offerFiles, .fileOfferAnswer, .fileAck, .fileTransferEnded, .cancelFileTransfer, .probeDragOut,
             .requestDragOut, .endDragOut, .requestScreenshot, .setNotificationForwarding, .openNotification,
             .requestElements, .elementTree, .elementsFailed, .performElementAction, .elementActionResult,
             .requestLogs, .logs, .logsFailed, .listWidgets, .requestWidgetPictures, .setElevatedInput, .setControlsOnly:
            // The transfer messages are taken by `fileEndpoint` before they get here.
            break
        }
    }

    /// The window thumbnails are here: the kept icons may be checked now.
    private func thumbnailsArrived() {
        canCheckIcons = true
        iconCheckFallbackTask?.cancel()
        iconCheckFallbackTask = nil
        checkKeptIcons()
    }

    /// Asks the server again for kept icons, as many as may be on their way at once; before the thumbnails are here,
    /// waits for them (but not longer than `iconCheckFallbackDelay`).
    private func checkKeptIcons() {
        guard !deferredIconChecks.isEmpty else { return }
        guard canCheckIcons else {
            if iconCheckFallbackTask == nil {
                iconCheckFallbackTask = Task { [weak self] in
                    guard let delay = self?.iconCheckFallbackDelay else { return }
                    try? await Task.sleep(for: delay)
                    guard let self, !Task.isCancelled else { return }
                    iconCheckFallbackTask = nil
                    canCheckIcons = true
                    checkKeptIcons()
                }
            }
            return
        }
        while iconChecksInFlight.count < Self.maximumIconChecksInFlight, !deferredIconChecks.isEmpty {
            let bundleID = deferredIconChecks.removeFirst()
            // It may have been asked for meanwhile (a window of the app was opened).
            guard requestedIcons.insert(bundleID).inserted else { continue }
            iconChecksInFlight.insert(bundleID)
            send(.requestAppIcon(bundleID: bundleID))
        }
    }

    /// An icon the server sent that is not what was shown: shows it, and keeps it (or drops the copy of one the server
    /// no longer has).
    private func receiveAppIcon(_ png: Data?, bundleID: String, modifiedAt: Int64?) {
        platform.appIconReceived(png, bundleID: bundleID, hostKey: hostKey)
        appIcons[bundleID] = png.flatMap(Self.image)
        iconModifiedDates[bundleID] = modifiedAt
        if let png {
            iconPNGs[bundleID] = png
            iconCache?.store(png, bundleID: bundleID, hostKey: hostKey, modifiedAt: modifiedAt)
        } else {
            iconPNGs[bundleID] = nil
            appsWithoutIcon.insert(bundleID)
            iconCache?.remove(bundleID: bundleID, hostKey: hostKey)
        }
        postNotifications(awaitingIconOf: bundleID)
    }

    private static func image(_ jpeg: Data) -> CGImage? {
        guard let source = CGImageSourceCreateWithData(jpeg as CFData, nil) else { return nil }
        return CGImageSourceCreateImageAtIndex(source, 0, nil)
    }

    private func openWindow(for started: StreamStarted) {
        let session = platform.makeWindow(for: started, hostName: displayName, hostKey: hostKey, serverPlatform: serverPlatform)
        noteStatusFacts(of: started.window)
        // Dialogs belong to their parent's app (an Open panel's service has a bundle ID of its own).
        if started.parentStreamID == nil, let bundleID = started.window.bundleID, requestedIcons.insert(bundleID).inserted {
            send(.requestAppIcon(bundleID: bundleID))
        }
        session.setStatisticsVisible(showsStatistics(on: session))
        session.setStatisticsCorner(settings.statisticsCorner)
        session.setBorder(borderColor)
        if let remoteCursor { session.setCursor(remoteCursor) }
        if let parentID = started.parentStreamID, let parent = windowSessions[parentID] {
            session.attach(to: parent)
        }
        bind(session, to: started.streamID)
        session.present()
        if status(for: session) != nil { showStatus(of: session) }
        // The scale sent with openStream was the main screen's; report the screen the window actually landed on.
        if started.parentStreamID == nil, session.displayScale != platform.mainDisplayScale {
            send(.setStreamPreferences(streamID: started.streamID, clientScale: session.displayScale, priority: settings.priority))
        }
    }

    /// Ends a stream nobody wants here, before a window is made for it.
    private func closeArrivedStream(_ streamID: UInt32) {
        closedParentStreamIDs.insert(streamID)
        send(.closeStream(streamID: streamID))
    }

    /// A native tab took the place of a listed window: the entry becomes the new window's, which the server lists instead.
    private func renameListedWindow(_ old: UInt32, to window: WindowInfo, isMinimized: Bool) {
        guard !windows.contains(where: { $0.windowID == window.windowID }), let index = windows.firstIndex(where: { $0.windowID == old }) else { return }
        windows[index].windowID = window.windowID
        thumbnails[old] = nil
        if !isMinimized { send(.requestThumbnail(windowID: window.windowID, maxPixelSize: Self.thumbnailPixelSize)) }
    }

    /// Keeps the catalog's minimized badge in sync without waiting for a list refresh.
    private func updateListedWindow(_ window: WindowInfo, isMinimized: Bool) {
        guard let index = windows.firstIndex(where: { $0.windowID == window.windowID }) else { return }
        var info = window
        info.isMinimized = isMinimized ? true : nil
        // Only windowList owns this field; stream metadata does not report foreground changes.
        info.isFrontmost = windows[index].isFrontmost
        windows[index] = info
        if isMinimized { thumbnails[window.windowID] = nil }
    }

    /// A window that survived a reconnect gets the new stream for the same remote window.
    private func reattach(_ session: any RemoteWindowSession, to started: StreamStarted) {
        guard session.isOpen else {
            // Closed by the user while reconnecting.
            send(.closeStream(streamID: started.streamID))
            return
        }
        session.videoRenderer.flush()
        session.rebind(to: started)
        bind(session, to: started.streamID)
        noteStatusFacts(of: started.window)
        showStatus(of: session)
        if session.takesFocusAfterReconnect { send(.focusWindow(streamID: started.streamID)) }
    }

    /// Connects a window to its stream: callbacks that address the stream, and the renderer for its video.
    private func bind(_ session: any RemoteWindowSession, to streamID: UInt32) {
        windowSessions[streamID] = session
        let generation = connectionGeneration
        // Whether the callbacks of this binding still address their own window's stream: on the connection they were bound
        // on, which is up, and the stream still is this window's (not another's that got the same number on a new connection).
        let isLive: () -> Bool = { [weak self, weak session] in
            guard let self, let session else { return false }
            return self.connectionGeneration == generation && self.state == .connected && self.windowSessions[streamID] === session
        }
        session.onClose = { [weak self, weak session] in
            guard let self, let session else { return }
            self.windowClosed(session, streamID: streamID)
        }
        session.onFocus = { [weak self] in
            if isLive() { self?.send(.focusWindow(streamID: streamID)) }
            // Reading the pasteboard can show a permission alert; keep it out of the key-window change.
            DispatchQueue.main.async { self?.sendClipboardIfChanged() }
        }
        session.onInput = { [weak self, weak session] event in
            guard let self, let session else { return }
            self.sendInput(event, streamID: streamID, from: session, generation: generation)
        }
        session.onResize = { [weak self] size in
            if isLive() { self?.send(.resizeWindow(streamID: streamID, size: size)) }
        }
        session.onDisplayScaleChange = { [weak self] scale in
            guard let self, isLive() else { return }
            self.send(.setStreamPreferences(streamID: streamID, clientScale: scale, priority: self.settings.priority))
        }
        session.onMinimize = { [weak self] isMinimized in
            if isLive() { self?.send(.setWindowMinimized(streamID: streamID, isMinimized: isMinimized)) }
        }
        session.onUnlock = { [weak self] password in self?.unlock(password: password) }
        session.onStatusAction = { [weak self, weak session] in
            guard let self, let session else { return }
            self.statusAction(of: session)
        }
        session.onElevatedConsent = { [weak self] in self?.setElevatedInput(true) }
        let stagingOwner: (any RemoteWindowSession)? = session.parentStreamID.flatMap { windowSessions[$0] }
        // A server without the capability gets no closure, so a client can tell that dropping or sending files cannot work here.
        session.onFileDrop = !supports(.fileDrop) ? nil : { [weak self, weak session, weak stagingOwner] urls, position in
            let owner = stagingOwner ?? session
            guard let self, isLive() else {
                owner?.finishFileDrop(urls)
                return
            }
            self.sendFiles(urls, to: streamID, at: position) {
                owner?.finishFileDrop(urls)
            }
        }
        session.onCancelTransfer = { [weak self] id in self?.fileEndpoint?.cancel(transferID: id) }
        session.onDragOutProbe = { [weak self] position in
            if isLive() { self?.probeDragOut(streamID: streamID, at: position) }
        }
        session.onScreenshotRequest = !supports(.screenshot) ? nil : { [weak self] completion in
            guard isLive(), let self else { return completion(.failure(.unsupported)) }
            self.requestScreenshot(streamID: streamID, completion: completion)
        }
        session.onDragOutRequest = { [weak self] dragID in self?.send(.requestDragOut(dragID: dragID)) }
        session.onDragOutEnd = { [weak self] dragID in
            self?.dragOuts.remove(dragID)
            self?.send(.endDragOut(dragID: dragID))
        }
        // Also a window the server cannot send input to: the close it posts reaches an elevated window, unlike injected
        // keys and clicks (checked on windows-pc 2026-12-04, which undid review R10).
        session.onCloseRemote = { [weak self] in
            if isLive() { self?.send(.closeWindow(streamID: streamID)) }
        }
        session.onCaretTracking = { [weak self] isEnabled in
            if isLive() { self?.send(.setCaretTracking(streamID: streamID, isEnabled: isEnabled)) }
        }
        session.onActivityChange = { [weak self] activity in
            // Only a server that knows the message gets it (an unknown message closes the connection).
            guard let self, isLive(), self.supports(.streamActivity) else { return }
            self.send(.setStreamActivity(streamID: streamID, activity: activity))
        }
        session.gamepadOutput = hasVirtualGamepad
            ? GamepadOutput(channel: gamepadChannel, streamID: streamID, generation: generation) : nil
        let connection = connection
        let renderer = StreamRenderer(
            streamID: streamID, renderer: session.videoRenderer, showsOnMainQueue: session.showsVideoAfterWindowChanges,
            requestKeyFrame: { connection.send(.control(.requestKeyFrame(streamID: streamID))) },
            publishStats: { [weak self] stats in DispatchQueue.main.async { self?.show(stats, for: streamID) } })
        router.attach(renderer)
        // Frames that arrived before the renderer existed were dropped; start again from a key frame.
        send(.requestKeyFrame(streamID: streamID))
    }

    /// The user closed (or the platform closed) `session`'s window. Only the window that owns the stream ends it; one that
    /// waits for its stream after a reconnect gives it up.
    private func windowClosed(_ session: any RemoteWindowSession, streamID: UInt32) {
        if let windowID = pendingReattach.first(where: { $0.value === session })?.key {
            pendingReattach.removeValue(forKey: windowID)
            if state == .connected { abandonedOpenWindowIDs.insert(windowID) }
            forgetStatusFacts(of: windowID)
            follow { $0.ended(windowID) }
            return
        }
        guard windowSessions[streamID] === session else { return }
        windowSessions.removeValue(forKey: streamID)
        router.detach(streamID)
        forgetStream(streamID)
        forgetStatusFacts(of: session.windowID)
        if state == .connected, session.parentStreamID == nil { closedParentStreamIDs.insert(streamID) }
        send(.closeStream(streamID: streamID))
        // The server stops the dialogs of a closed window; close their local windows too.
        for (childID, child) in windowSessions where child.parentStreamID == streamID {
            windowSessions.removeValue(forKey: childID)
            router.detach(childID)
            forgetStream(childID)
            forgetStatusFacts(of: child.windowID)
            child.close()
        }
        if session.parentStreamID == nil { follow { $0.ended(session.windowID) } }
    }

    private func forgetAllStreams() {
        encodings.removeAll()
        clientStats.removeAll()
        overlays.removeAll()
    }

    private func forgetStream(_ streamID: UInt32) {
        historyWindowInfo.removeValue(forKey: streamID)
        encodings.removeValue(forKey: streamID)
        clientStats.removeValue(forKey: streamID)
        overlays.removeValue(forKey: streamID)
    }

    /// Something copied locally becomes available on the server once one of its windows is in front.
    private func sendClipboardIfChanged() {
        guard settings.sharesClipboard, let clipboard = platform.clipboard else { return }
        let changeCount = clipboard.changeCount
        guard changeCount != lastClipboardChangeCount else { return }
        lastClipboardChangeCount = changeCount
        if let content = clipboard.read() { send(.clipboard(content)) }
    }

    /// Dialogs and the IME's candidates are too small for the overlay, which would hide them.
    private func showsStatistics(on session: any RemoteWindowSession) -> Bool {
        settings.showsStatistics && session.showsOwnStatistics
    }

    /// Applies the current settings to this connection's windows and to the server.
    func applySettings() {
        windowSessions.values.forEach {
            $0.setStatisticsVisible(showsStatistics(on: $0))
            $0.setStatisticsCorner(settings.statisticsCorner)
            $0.setBorder(borderColor)
        }
        for streamID in overlays.keys { pushOverlay(streamID) }
        guard state == .connected else { return }
        // The priority (and each window's display scale) for windows the user opened; the server applies it to their
        // dialogs too.
        for session in windowSessions.values where session.parentStreamID == nil {
            send(.setStreamPreferences(streamID: session.streamID, clientScale: session.displayScale, priority: settings.priority))
        }
    }

    /// Posts a notification with its app's icon. The icon is asked for the first time an app is seen, and the
    /// notification waits a moment for it; without one (the server has none, or it is late) it goes without.
    private func showNotification(_ notification: RemoteNotification) {
        guard let appID = notification.appID, iconPNGs[appID] == nil, !appsWithoutIcon.contains(appID) else {
            platform.showRemoteNotification(notification, icon: notification.appID.flatMap { iconPNGs[$0] },
                                            hostKey: hostKey, serverName: displayName)
            return
        }
        if requestedIcons.insert(appID).inserted { send(.requestAppIcon(bundleID: appID)) }
        notificationsAwaitingIcon[appID, default: []].append(notification)
        Task { [weak self] in
            try? await Task.sleep(for: Self.notificationIconWait)
            self?.postNotifications(awaitingIconOf: appID)
        }
    }

    private func postNotifications(awaitingIconOf appID: String) {
        for notification in notificationsAwaitingIcon.removeValue(forKey: appID) ?? [] {
            platform.showRemoteNotification(notification, icon: iconPNGs[appID], hostKey: hostKey, serverName: displayName)
        }
    }

    /// Tells the server whether to send its notifications: the setting is on and the server can.
    func applyNotificationForwarding() {
        guard state == .connected, supports(.notifications) else { return }
        send(.setNotificationForwarding(isEnabled: settings.showsRemoteNotifications))
    }

    /// The user clicked the local copy of notification `id`: the server presses it or brings the app forward, and
    /// answers with the window to show. While the connection is down the click waits for it.
    func openNotification(id: UInt32, appID: String?) {
        guard state == .connected else {
            pendingNotificationOpen = (id, appID)
            return
        }
        lastError = nil
        send(.openNotification(id: id, appID: appID))
    }

    func applyAudioMode() {
        guard state == .connected else { return }
        if audioMode == .off { audioPlayer.stop() }
        send(.setAudio(mode: audioMode))
    }

    /// What the server sends sound of. A client that only controls it is silent: the one that shows the picture plays it, and
    /// the setting stays as it is.
    private var audioMode: AudioMode { controls == nil ? settings.audioMode : .off }

    // MARK: Headless Mode (G-118)

    /// This client's keyboard, trackpad and game pad work the server from now on, without a picture. `windowID` is the window
    /// they work on already, if any. `onEnd` is called when the mode is over: `endControlsOnly()`, or the connection is gone.
    public func startControlsOnly(showing windowID: UInt32?, onEnd: @escaping () -> Void) {
        guard state == .connected, controls == nil else { return onEnd() }
        // Also the windows that wait for their stream after a reconnect: they are open here, and come back without `opened`.
        let open = (Array(windowSessions.values) + Array(pendingReattach.values)).filter { $0.parentStreamID == nil }.map(\.windowID)
        controls = ControlFollow(open: open.sorted(), shown: windowID, followsOthers: supportsControlsOnly)
        onControlsOnlyEnd = onEnd
        if supportsControlsOnly { send(.setControlsOnly(isEnabled: true)) }
        applyAudioMode()
        refreshWindows()
    }

    public func endControlsOnly() {
        guard var follow = controls else { return }
        // Nothing takes the place of the windows that close now, and `onEnd` comes after them: none comes up as a picture.
        controls = nil
        perform(follow.finish())
        // What is still on its way for them comes for nobody.
        abandonedOpenWindowIDs.formUnion(controlsOpenWindowIDs)
        controlsOpenWindowIDs.removeAll()
        if state == .connected {
            if supportsControlsOnly { send(.setControlsOnly(isEnabled: false)) }
            applyAudioMode()
        }
        controlsOnlyEnded()
    }

    /// The user chose what the controls work on.
    public func chooseControlled(_ choice: ControlFollow.Choice) {
        guard state == .connected else { return }
        lastError = nil
        let choice: ControlFollow.Choice = if case .window(let id) = choice { .window(topLevelID(of: id)) } else { choice }
        follow { $0.choose(choice) }
    }

    /// The windows shown here as children of another one (a dialog, a settings window): the controls reach them through their
    /// parent, so they are none to choose.
    public var childWindowIDs: Set<UInt32> { Set(windowSessions.values.filter { $0.parentStreamID != nil }.map(\.windowID)) }

    /// The window whose stream the input for `windowID` goes through: its parent for a child shown here, or itself.
    private func topLevelID(of windowID: UInt32) -> UInt32 {
        guard let child = windowSessions.values.first(where: { $0.windowID == windowID }), let parentID = child.parentStreamID else { return windowID }
        return windowSessions[parentID]?.windowID ?? windowID
    }

    /// The other entire screens of the server as shares of the one with this window ID; none beside a window.
    public func displaysBeside(windowID: UInt32) -> [CGRect] {
        let displays = windows.filter(\.isDisplay)
        guard let display = displays.first(where: { $0.windowID == windowID }) else { return [] }
        return ControlFollow.neighbors(of: display.frame, among: displays.map(\.frame))
    }

    private func controlsOnlyEnded() {
        controls = nil
        let onEnd = onControlsOnlyEnd
        onControlsOnlyEnd = nil
        onEnd?()
    }

    private func follow(_ change: (inout ControlFollow) -> [ControlFollow.Action]) {
        guard var follow = controls else { return }
        let actions = change(&follow)
        if follow != controls { controls = follow }
        if state == .connected { perform(actions) }
    }

    private func perform(_ actions: [ControlFollow.Action]) {
        for action in actions {
            switch action {
            case .open(let id): openWindow(windowID: id, isForControls: true)
            case .show(let id): (windowSessions.values.first { $0.windowID == id && $0.parentStreamID == nil } ?? pendingReattach[id])?.present()
            case .close(let id): stopViewing(windowID: id)
            }
        }
    }

    private var borderColor: WindowBorderColor? {
        switch settings.windowBorder {
        case .off: nil
        case .accent: .accent
        case .server: .server(index: ServerColor.index(for: hostKey))
        }
    }

    /// What one window shows over its video (P-window-status).
    private func status(for session: any RemoteWindowSession) -> WindowStatus? {
        WindowStatusRule.status(connection: sessionStatus(displayWindowID: displayWindows.contains(session.windowID) ? session.windowID : nil), isInputBlocked: inputBlockedWindows.contains(session.windowID),
                                isNoticeDismissed: dismissedInputNotices.contains(session.windowID),
                                isConsentPostponed: postponedConsents.contains(session.windowID),
                                elevated: elevatedInput)
    }

    /// Keeps what decides an open window's status: whether the server can send it input and whether it is an entire screen.
    private func noteStatusFacts(of window: WindowInfo) {
        if window.isInputBlocked == true {
            inputBlockedWindows.insert(window.windowID)
        } else {
            inputBlockedWindows.remove(window.windowID)
        }
        if window.isDisplay {
            displayWindows.insert(window.windowID)
        } else {
            displayWindows.remove(window.windowID)
        }
    }

    private func forgetStatusFacts(of windowID: UInt32) {
        inputBlockedWindows.remove(windowID)
        dismissedInputNotices.remove(windowID)
        postponedConsents.remove(windowID)
        displayWindows.remove(windowID)
    }

    /// Shows a window's status, with Open Entire Screen when its button opens a screen (M-20, M-21).
    private func showStatus(of session: any RemoteWindowSession) {
        let status = status(for: session)
        session.showStatus(status, canOpenDisplay: displayToOpen(status: status) != nil)
    }

    /// The entire screen the button of a status opens (P-session-status): the screen with a system dialog (M-21), the
    /// main display with the lock screen (M-20).
    /// Before the first window list a Mac server's main display counts as offered: the server lists its displays always.
    private func displayToOpen(status: WindowStatus?) -> UInt32? {
        let offered = hasWindowList ? Set(windows.lazy.filter(\.isDisplay).map(\.windowID)) : [WindowInfo.displayWindowID(index: 0)]
        return SessionStatusRule.displayToOpen(status: status, state: sessionState, offeredWindowIDs: offered)
    }

    /// The user pressed the button of the message over a window. OK: the message that the server cannot send the window
    /// input stays away while the window is open. Not Now: the question for the consent (W-136) stays away until the
    /// connection ends. Open Entire Screen: the entire screen that shows a system dialog (M-21) or the lock screen (M-20)
    /// opens, or comes forward when it is open. Unlock… has its own path (`unlock(password:)`).
    func statusAction(of session: any RemoteWindowSession) {
        let status = status(for: session)
        switch status {
        case .systemDialog, .locked, .elevatedPromptOnDisplay:
            if let displayWindowID = displayToOpen(status: status) { open(windowID: displayWindowID) }
        case .inputBlocked:
            dismissedInputNotices.insert(session.windowID)
            showStatus(of: session)
        case .elevatedWindowConsent:
            postponedConsents.insert(session.windowID)
            showStatus(of: session)
        default:
            break
        }
    }

    /// What the server's session state shows over a window, an entire screen or not (P-session-status).
    private func sessionStatus(displayWindowID: UInt32?) -> WindowStatus? {
        SessionStatusRule.status(state: sessionState, supportsUnlock: supports(.screenUnlock), displayWindowID: displayWindowID,
                                 hasConsent: hasElevatedConsent)
    }

    // MARK: Administrator windows and prompts (W-136)

    private var elevatedInput: ElevatedInput { ElevatedInput(state: sessionState, hasConsent: hasElevatedConsent) }

    /// Whether the server's menu offers to control administrator windows, and whether that is on; nil where the PC does not
    /// allow it.
    public var controlsElevatedWindows: Bool? {
        state == .connected && elevatedInput != .unavailable ? elevatedInput == .allowed : nil
    }

    /// The user agrees to control administrator windows and User Account Control prompts of this PC until the connection
    /// ends, or takes it back.
    public func setElevatedInput(_ isEnabled: Bool) {
        guard let isOn = controlsElevatedWindows, isOn != isEnabled else { return }
        hasElevatedConsent = isEnabled
        send(.setElevatedInput(isEnabled: isEnabled))
        windowSessions.values.forEach { showStatus(of: $0) }
    }

    // MARK: Overlay

    func show(_ stats: StreamStats, for streamID: UInt32) {
        guard let lines = keep(stats, for: streamID) else { return }
        updateOverlay(streamID) {
            $0.client = lines.client
            $0.summary = lines.summary
        }
    }

    /// Keeps a stream's measured statistics and gives the overlay's lines for them; nil while its encoding is unknown.
    private func keep(_ stats: StreamStats, for streamID: UInt32) -> (client: OverlayContent.Line, summary: OverlayContent.Line)? {
        guard let encoding = encodings[streamID] else { return nil }
        clientStats[streamID] = stats
        let roundTrip = clock.lastRoundTrip.map { Double($0) / 1_000_000 }
        let line = OverlayContent.clientLine(stats, encoding: encoding, roundTripMilliseconds: roundTrip)
        if UserDefaults.standard.bool(forKey: "DMLogStatistics") {
            // Spike S18: video and round trip against file transfers on the same connection. One line per report;
            // the transferred bytes of two lines give the speed.
            let fps = String(format: "%.1f", stats.framesPerSecond)
            let mbps = String(format: "%.2f", stats.megabitsPerSecond)
            let latency = stats.latencyMilliseconds.map { String(format: "%.1f", $0) } ?? "-"
            let rtt = roundTrip.map { String(format: "%.1f", $0) } ?? "-"
            let done = transferProgress.values.reduce(0, +)
            let transfers = transferProgress.count
            // notice, not info: info lines are not kept on disk and are gone from `log show` within minutes.
            Self.statisticsLogger.notice("host=\(self.hostKey, privacy: .public) stream=\(streamID) fps=\(fps, privacy: .public) mbps=\(mbps, privacy: .public) latency=\(latency, privacy: .public) rtt=\(rtt, privacy: .public) transfers=\(transfers) doneBytes=\(done)")
        }
        return (line, OverlayContent.summaryLine(stats))
    }

    private func updateOverlay(_ streamID: UInt32, _ change: (inout OverlayContent) -> Void) {
        guard windowSessions[streamID] != nil else { return }
        change(&overlays[streamID, default: OverlayContent()])
        pushOverlay(streamID)
    }

    private func pushOverlay(_ streamID: UInt32) {
        guard let session = windowSessions[streamID], var content = overlays[streamID] else { return }
        if !settings.showsDiagnostics { content.diagnostics = nil }
        content.isCompact = settings.statisticsStyle == .compact
        content.audio = content.isCompact ? nil : audioLine
        session.show(content)
    }

    /// The audio line is the same in every window of this server.
    private func refreshAudioLine() {
        let stats = audioPlayer.stats
        let line = stats.map { OverlayContent.audioLine($0, previous: lastAudioStats) }
        lastAudioStats = stats
        guard line != audioLine else { return }
        audioLine = line
        for streamID in overlays.keys { pushOverlay(streamID) }
    }

    private func startPinging() {
        pingTask?.cancel()
        pingTask = Task { [weak self] in
            while !Task.isCancelled {
                let interval: Duration? = {
                    guard let self else { return nil }
                    let now = HostClock.now()
                    if self.state == .connected, self.lastHeard > 0, now >= self.lastHeard,
                       now - self.lastHeard > self.silenceLimit {
                        self.connection.cancel()
                        return nil
                    }
                    self.send(.ping(clientTime: now))
                    self.refreshAudioLine()
                    return self.pingInterval
                }()
                guard let interval else { return }
                try? await Task.sleep(for: interval)
            }
        }
    }
}

/// The connection of a `HostConnection`, readable from any thread (the main actor replaces it on a reconnect).
/// Which keyboard type the server knows (protocol 26): the hello's, then the ones sent by `setKeyboardType`. The type that
/// applies can change after the hello (the first keys show what the keyboard is, or the user identified it), and a Mac server
/// types with the last one it was told. A Windows server has no use for it and is sent nothing.
struct KeyboardTypeSync {
    private(set) var told: UInt32?

    /// The hello went out with this type (nil: none, the server types with its own keyboard).
    mutating func helloSent(_ keyboardType: UInt32?) {
        told = keyboardType
    }

    /// The message to send before the next key: when a type applies (`wanted`) that is not the one the server has and the
    /// server is a Mac.
    mutating func message(wanted: UInt32?, isMacServer: Bool) -> ControlMessage? {
        guard let wanted, wanted != told else { return nil }
        told = wanted
        return isMacServer ? .setKeyboardType(keyboardType: wanted) : nil
    }
}

final class ConnectionBox: @unchecked Sendable {
    private let lock = NSLock()
    private var connection: MessageConnection?

    func set(_ connection: MessageConnection) { lock.withLock { self.connection = connection } }

    func send(_ message: WireMessage) {
        let connection = lock.withLock { self.connection }
        connection?.send(message)
    }
}

/// Drags with files leaving a window (dragID → stream). Read by the file endpoint's queue when the server offers the files.
final class DragOutRegistry: @unchecked Sendable {
    private let lock = NSLock()
    private var streams: [UInt32: UInt32] = [:]

    func set(streamID: UInt32, for dragID: UInt32) { lock.withLock { streams[dragID] = streamID } }
    func streamID(of dragID: UInt32) -> UInt32? { lock.withLock { streams[dragID] } }
    func remove(_ dragID: UInt32) { lock.withLock { _ = streams.removeValue(forKey: dragID) } }
}

/// Why a window picture could not be taken (`HostConnection.requestScreenshot`).
public enum ScreenshotError: Error, Equatable, Sendable {
    /// The server is not connected or does not take window pictures.
    case unsupported
    case timedOut
    /// The server's reason.
    case failed(String)

    public var message: String {
        switch self {
        case .unsupported: L10n.text("This server cannot take window pictures.")
        case .timedOut: L10n.text("The server did not send the picture.")
        case .failed(let reason): reason
        }
    }
}

/// Window pictures that were asked for (requestID). Read by the file endpoint's queue when the server offers one.
final class ScreenshotRegistry: @unchecked Sendable {
    private let lock = NSLock()
    private var requests: Set<UInt32> = []

    func insert(_ requestID: UInt32) { lock.withLock { _ = requests.insert(requestID) } }
    func contains(_ requestID: UInt32) -> Bool { lock.withLock { requests.contains(requestID) } }
    func remove(_ requestID: UInt32) { lock.withLock { _ = requests.remove(requestID) } }
}

/// A widget's picture and a number that grows with every new picture (G-102).
public struct WidgetPictureImage: @unchecked Sendable {
    public let image: CGImage
    public let revision: UInt64
}

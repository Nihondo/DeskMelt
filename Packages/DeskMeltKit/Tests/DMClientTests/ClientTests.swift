@preconcurrency import AVFoundation
import CoreGraphics
import DMInput
import DMProtocol
import DMTransport
import Foundation
import ImageIO
import Network
import Synchronization
import Testing
@testable import DMClient

@MainActor
private final class FakeWindow: RemoteWindowSession {
    var streamID: UInt32
    var windowID: UInt32
    var parentStreamID: UInt32?
    var displayScale = 2.0
    var isOpen = true
    var isKey = false
    var isHeldBack = false
    var takesFocusAfterReconnect: Bool { isKey && !isHeldBack }
    let videoRenderer = AVSampleBufferDisplayLayer().sampleBufferRenderer
    var onClose: (() -> Void)?
    var onFocus: (() -> Void)?
    var onInput: ((InputEvent) -> Void)?
    var onResize: ((CGSize) -> Void)?
    var onMinimize: ((Bool) -> Void)?
    var onCloseRemote: (() -> Void)?
    var onDisplayScaleChange: ((Double) -> Void)?
    var onUnlock: ((String) -> Void)?
    var onStatusAction: (() -> Void)?
    var onElevatedConsent: (() -> Void)?
    var status: WindowStatus?
    var canOpenDisplay = false
    var overlay: OverlayContent?
    var overlayCount = 0
    var isPresented = false
    var presentationCount = 0
    var isClosed = false
    var showsStatistics: Bool?
    var statisticsCorner: OverlayCorner?
    var border: WindowBorderColor?
    var windowDragCount = 0
    var remotePointers: [NormalizedPoint?] = []

    init(started: StreamStarted) {
        streamID = started.streamID
        windowID = started.window.windowID
        parentStreamID = started.parentStreamID
    }

    func present() {
        isPresented = true
        presentationCount += 1
    }
    func close() {
        isClosed = true
        onClose?()
    }
    func attach(to parent: any RemoteWindowSession) {}
    func rebind(to started: StreamStarted) { streamID = started.streamID }
    func apply(_ change: WindowChanged) { windowID = change.window.windowID }
    func beginWindowDrag() { windowDragCount += 1 }
    func showStatus(_ status: WindowStatus?) { showStatus(status, canOpenDisplay: false) }
    func showStatus(_ status: WindowStatus?, canOpenDisplay: Bool) {
        self.status = status
        self.canOpenDisplay = canOpenDisplay
    }
    func show(_ overlay: OverlayContent) {
        self.overlay = overlay
        overlayCount += 1
    }
    func setCursor(_ cursor: CursorImage) {}
    func setStatisticsVisible(_ isVisible: Bool) { showsStatistics = isVisible }
    func setStatisticsCorner(_ corner: OverlayCorner) { statisticsCorner = corner }
    func setBorder(_ border: WindowBorderColor?) { self.border = border }
    func setRemotePointer(_ position: NormalizedPoint?) { remotePointers.append(position) }
}

@MainActor
private final class FakePlatform: ClientPlatform {
    var windows: [FakeWindow] = []
    var hostKeys: [String] = []
    var serverPlatforms: [ServerPlatform] = []
    var icons: [String: Data?] = [:]
    var notifications: [RemoteNotification] = []
    var notificationIcons: [Data?] = []
    var presentedAppLaunches: [UInt32] = []
    var deviceName: String { "Test" }
    var keyboardType: UInt32? { 40 }
    var mainDisplayScale: Double { 2 }
    var clipboard: (any ClipboardAccess)? { nil }

    func makeWindow(for started: StreamStarted, hostName: String, hostKey: String,
                    serverPlatform: ServerPlatform) -> any RemoteWindowSession {
        hostKeys.append(hostKey)
        serverPlatforms.append(serverPlatform)
        let window = FakeWindow(started: started)
        windows.append(window)
        return window
    }

    func didPresentAppLaunch(_ session: any RemoteWindowSession) {
        #expect((session as? FakeWindow)?.isPresented == true)
        presentedAppLaunches.append(session.windowID)
    }

    func installMenus(_ menus: [RemoteMenuItem], streamID: UInt32, owner: any RemoteWindowSession,
                      send: @escaping (ControlMessage) -> Void) {}
    func updateMenus(streamID: UInt32, path: [MenuPathElement], items: [RemoteMenuItem]) {}
    var iconReceivedCount = 0
    func appIconReceived(_ png: Data?, bundleID: String, hostKey: String) {
        icons["\(hostKey) \(bundleID)"] = png
        iconReceivedCount += 1
    }
    func showRemoteNotification(_ notification: RemoteNotification, icon: Data?, hostKey: String, serverName: String) {
        notificationIcons.append(icon)
        notifications.append(notification)
    }
}

private func temporaryDefaults() -> UserDefaults {
    let name = "DMClientTests.\(UUID().uuidString)"
    let defaults = UserDefaults(suiteName: name)!
    defaults.removePersistentDomain(forName: name)
    return defaults
}

private func started(streamID: UInt32, windowID: UInt32, parent: UInt32? = nil, bundleID: String? = nil) -> StreamStarted {
    StreamStarted(streamID: streamID,
                  window: WindowInfo(windowID: windowID, processID: 1, bundleID: bundleID, appName: "App", title: "", frame: .zero),
                  encoding: EncodingProfile(codec: .hevc, lowLatency: true, scale: .native, maxFrameRate: 60), parentStreamID: parent)
}

@MainActor
@Suite struct ClientTests {
    @Test func theKeyboardIsAskedAboutUntilARecordIsKept() {
        let defaults = temporaryDefaults()
        let settings = ClientSettings(defaults: defaults)
        #expect(settings.identifiedKeyboard == nil)         // never asked about: not "skipped"
        settings.identifiedKeyboard = .jis
        #expect(ClientSettings(defaults: defaults).identifiedKeyboard == .jis)   // kept over a restart
        settings.identifiedKeyboard = .skipped
        #expect(ClientSettings(defaults: defaults).identifiedKeyboard == .skipped)
        settings.identifiedKeyboard = nil
        #expect(ClientSettings(defaults: defaults).identifiedKeyboard == nil)
        defaults.removeObject(forKey: "identifiedKeyboard")
        // A value that is not understood is nothing, not a skipped keyboard.
        defaults.set("dvorak", forKey: "identifiedKeyboard")
        #expect(ClientSettings(defaults: defaults).identifiedKeyboard == nil)
    }

    @Test func aChangedRecordIsPosted() {
        let settings = ClientSettings(defaults: temporaryDefaults())
        var posts = 0
        let observer = NotificationCenter.default.addObserver(forName: ClientSettings.identifiedKeyboardDidChange, object: settings, queue: nil) { _ in
            posts += 1
        }
        settings.identifiedKeyboard = .ansi
        settings.identifiedKeyboard = nil
        NotificationCenter.default.removeObserver(observer)
        #expect(posts == 2)
    }

    @Test func theKeyboardTypeFollowsWhatTheKeysShowAndTheServerIsToldOnlyWhenItChanges() {
        var sync = KeyboardTypeSync()
        sync.helloSent(nil)                                             // nothing known at the hello
        #expect(sync.message(wanted: nil, isMacServer: true) == nil)    // still nothing
        #expect(sync.message(wanted: 42, isMacServer: true) == .setKeyboardType(keyboardType: 42))
        #expect(sync.message(wanted: 42, isMacServer: true) == nil)     // the same again says nothing
        #expect(sync.message(wanted: nil, isMacServer: true) == nil)    // no type goes back to nothing, not to a message
        #expect(sync.message(wanted: 40, isMacServer: true) == .setKeyboardType(keyboardType: 40))
    }

    @Test func aServerThatHasTheTypeFromTheHelloIsNotToldAgain() {
        var sync = KeyboardTypeSync()
        sync.helloSent(42)
        #expect(sync.message(wanted: 42, isMacServer: true) == nil)
        #expect(sync.message(wanted: 41, isMacServer: true) == .setKeyboardType(keyboardType: 41))
    }

    @Test func aWindowsServerIsNeverToldTheKeyboardType() {
        var sync = KeyboardTypeSync()
        sync.helloSent(nil)
        #expect(sync.message(wanted: 42, isMacServer: false) == nil)    // an unknown message would close the connection
        #expect(sync.told == 42)
        #expect(sync.message(wanted: 42, isMacServer: false) == nil)
    }

    @Test func settingsPersistAndKeepTheirDefaults() {
        let defaults = temporaryDefaults()
        let settings = ClientSettings(defaults: defaults)
        #expect(settings.audioMode == .viewedApps)
        #expect(settings.priority == .smoothness)
        #expect(settings.sharesClipboard)
        #expect(settings.showsStatistics)
        #expect(!settings.showsDiagnostics)
        #expect(settings.statisticsStyle == .compact)
        #expect(settings.statisticsCorner == .bottomLeading)
        #expect(settings.windowBorder == .off)
        #expect(settings.showsRemoteAppsInDock)
        #expect(settings.closeButtonAction == .stopViewing)
        settings.audioMode = .entireMac
        settings.showsDiagnostics = true
        settings.statisticsStyle = .detailed
        settings.statisticsCorner = .topTrailing
        settings.windowBorder = .server
        settings.closeButtonAction = .closeRemote
        // Keys from earlier versions are kept.
        #expect(defaults.string(forKey: "audioMode") == "entireMac")
        let reloaded = ClientSettings(defaults: defaults)
        #expect(reloaded.audioMode == .entireMac)
        #expect(reloaded.showsDiagnostics)
        #expect(reloaded.statisticsStyle == .detailed)
        #expect(reloaded.statisticsCorner == .topTrailing)
        #expect(reloaded.windowBorder == .server)
        #expect(reloaded.closeButtonAction == .closeRemote)
    }

    @Test func fadedWindowOpacityKeepsItsRangeAndTellsOpenWindows() {
        let defaults = temporaryDefaults()
        let settings = ClientSettings(defaults: defaults)
        #expect(settings.ghostedWindowOpacity == 0.4)
        var notifications = 0
        let observer = NotificationCenter.default.addObserver(forName: ClientSettings.ghostedWindowOpacityDidChange,
                                                              object: settings, queue: nil) { _ in notifications += 1 }
        defer { NotificationCenter.default.removeObserver(observer) }
        settings.ghostedWindowOpacity = 0.7
        #expect(notifications == 1)
        #expect(ClientSettings(defaults: defaults).ghostedWindowOpacity == 0.7)
        // Out-of-range values (from a hand-edited file, or a slider that overshoots) are brought into range.
        settings.ghostedWindowOpacity = 5
        #expect(settings.ghostedWindowOpacity == ClientSettings.ghostedWindowOpacityRange.upperBound)
        settings.ghostedWindowOpacity = -1
        #expect(settings.ghostedWindowOpacity == ClientSettings.ghostedWindowOpacityRange.lowerBound)
        defaults.set(0.01, forKey: "ghostedWindowOpacity")
        #expect(ClientSettings(defaults: defaults).ghostedWindowOpacity == ClientSettings.ghostedWindowOpacityRange.lowerBound)
        defaults.set(Double.nan, forKey: "ghostedWindowOpacity")
        #expect(ClientSettings(defaults: defaults).ghostedWindowOpacity == ClientSettings.defaultGhostedWindowOpacity)
    }

    @Test func keyShortcutsDefaultToTheInputSourceOnly() {
        let defaults = temporaryDefaults()
        let settings = ClientSettings(defaults: defaults)
        #expect(settings.windowShortcutsSentToRemote == [.inputSource])
        #expect(settings.displayShortcutsSentToRemote == [.inputSource])
        #expect(settings.keyForwardingPolicy(isDisplay: false).sentShortcuts == [.inputSource])

        settings.displayShortcutsSentToRemote = [.inputSource, .appSwitcher, .screenshot]
        settings.windowShortcutsSentToRemote = []
        let reloaded = ClientSettings(defaults: defaults)
        #expect(reloaded.displayShortcutsSentToRemote == [.inputSource, .appSwitcher, .screenshot])
        #expect(reloaded.windowShortcutsSentToRemote.isEmpty)
        #expect(reloaded.keyForwardingPolicy(isDisplay: true).sentShortcuts == [.inputSource, .appSwitcher, .screenshot])
        #expect(reloaded.keyForwardingPolicy(isDisplay: false).sentShortcuts.isEmpty)
    }

    /// The four states the two old switches could make: the settings screen shows three, and what it shows is what the
    /// policy does. A shortcut sent from a window only is sent from a display too after reading.
    @Test func everyStoredPairOfShortcutSwitchesReadsAsOneScopeThatTheKeysFollow() {
        let cases: [(window: [String], display: [String], scope: ShortcutScope)] = [
            ([], [], .local), ([], ["appSwitcher"], .entireScreen), (["appSwitcher"], [], .always), (["appSwitcher"], ["appSwitcher"], .always),
        ]
        for (window, display, scope) in cases {
            let defaults = temporaryDefaults()
            defaults.set(window, forKey: "windowShortcutsSentToRemote")
            defaults.set(display, forKey: "displayShortcutsSentToRemote")
            let settings = ClientSettings(defaults: defaults)
            #expect(settings.scope(of: .appSwitcher) == scope)
            #expect(settings.keyForwardingPolicy(isDisplay: false).sentShortcuts.contains(.appSwitcher) == (scope == .always))
            #expect(settings.keyForwardingPolicy(isDisplay: true).sentShortcuts.contains(.appSwitcher) == (scope != .local))
        }
    }

    @Test func aScopeWritesBothSetsAndLeavesTheOtherShortcutsAlone() {
        let defaults = temporaryDefaults()
        let settings = ClientSettings(defaults: defaults)
        #expect(settings.scope(of: .inputSource) == .always)
        #expect(settings.scope(of: .spotlight) == .local)

        for scope in ShortcutScope.allCases {
            settings.setScope(scope, for: .spotlight)
            #expect(settings.scope(of: .spotlight) == scope)
            #expect(ClientSettings(defaults: defaults).scope(of: .spotlight) == scope)
            #expect(settings.scope(of: .inputSource) == .always)
        }
        settings.setScope(.entireScreen, for: .spotlight)
        #expect(!settings.windowShortcutsSentToRemote.contains(.spotlight))
        #expect(settings.displayShortcutsSentToRemote.contains(.spotlight))
    }

    @Test func rightCommandWindowsKeyIsOffUntilChosen() {
        let defaults = temporaryDefaults()
        let settings = ClientSettings(defaults: defaults)
        #expect(!settings.rightCommandIsWindowsKey)
        settings.rightCommandIsWindowsKey = true
        #expect(defaults.bool(forKey: "rightCommandIsWindowsKey"))
        #expect(ClientSettings(defaults: defaults).rightCommandIsWindowsKey)
    }

    @Test func unknownKeyShortcutsAreIgnored() {
        let defaults = temporaryDefaults()
        defaults.set(["appSwitcher", "bogus"], forKey: "windowShortcutsSentToRemote")
        #expect(ClientSettings(defaults: defaults).windowShortcutsSentToRemote == [.appSwitcher])
    }

    @Test func deviceDefaultsGiveWayToChoices() {
        let defaults = temporaryDefaults()
        #expect(ClientSettings(defaults: defaults).windowSizeMode == .fit)
        ClientSettings.registerDefaults(windowSizeMode: .keep, defaults: defaults)
        let settings = ClientSettings(defaults: defaults)
        #expect(settings.windowSizeMode == .keep)
        #expect(settings.touchMode == .oneFingerScroll)
        settings.windowSizeMode = .fit
        settings.touchMode = .trackpad
        let reloaded = ClientSettings(defaults: defaults)
        #expect(reloaded.windowSizeMode == .fit)
        #expect(reloaded.touchMode == .trackpad)
    }

    @Test func edgeScrollInTrackpadModeIsOnByDefaultAndKept() {
        let defaults = temporaryDefaults()
        let settings = ClientSettings(defaults: defaults)
        #expect(settings.scrollsAtEdgesInTrackpadMode)
        settings.scrollsAtEdgesInTrackpadMode = false
        #expect(!ClientSettings(defaults: defaults).scrollsAtEdgesInTrackpadMode)
        settings.scrollsAtEdgesInTrackpadMode = true
        #expect(ClientSettings(defaults: defaults).scrollsAtEdgesInTrackpadMode)
    }

    @Test func theLongPressTimeIsHalfASecondByDefaultKeptAndBounded() {
        let defaults = temporaryDefaults()
        let settings = ClientSettings(defaults: defaults)
        #expect(settings.longPressDuration == 0.5)
        settings.longPressDuration = 0.8
        #expect(ClientSettings(defaults: defaults).longPressDuration == 0.8)
        settings.longPressDuration = 5
        #expect(settings.longPressDuration == 1.2)
        settings.longPressDuration = 0.01
        #expect(settings.longPressDuration == 0.3)
        #expect(ClientSettings(defaults: defaults).longPressDuration == 0.3)
        // A stored value from outside the range, or not a number, is brought back into it.
        defaults.set(9.0, forKey: "longPressDuration")
        #expect(ClientSettings(defaults: defaults).longPressDuration == 1.2)
        defaults.set(Double.nan, forKey: "longPressDuration")
        #expect(ClientSettings(defaults: defaults).longPressDuration == 0.5)
        defaults.set("slow", forKey: "longPressDuration")
        #expect(ClientSettings(defaults: defaults).longPressDuration == 0.5)
        #expect(ClientSettings.clampedLongPressDuration(0.74) == 0.7)
    }

    @Test func theTouchModeIsKeptAndTheRemovedDirectModeBecomesTouch() {
        let defaults = temporaryDefaults()
        defaults.set("direct", forKey: "touchMode")
        let settings = ClientSettings(defaults: defaults)
        #expect(settings.touchMode == .oneFingerScroll, "the removed direct mode is now the touch mode")
        settings.touchMode = .trackpad
        #expect(ClientSettings(defaults: defaults).touchMode == .trackpad)
        defaults.set("swipe", forKey: "touchMode")
        #expect(ClientSettings(defaults: defaults).touchMode == .oneFingerScroll, "an unknown value is the default")
    }

    @Test func theKeyPaletteLibraryIsKeptAndWhatCannotBeReadIsEmpty() throws {
        let defaults = temporaryDefaults()
        let settings = ClientSettings(defaults: defaults)
        #expect(settings.keyPaletteLibrary == KeyPaletteLibrary())
        var library = settings.keyPaletteLibrary
        let duplicated = library.duplicate(KeyPalettePreset.terminalID, name: "Mine")
        let copy = try #require(duplicated)
        library.assign(copy.id, toApp: "com.apple.Terminal", appName: "Terminal")
        library.setTouchMode(.trackpad, forApp: "com.apple.Terminal", appName: "Terminal")
        settings.keyPaletteLibrary = library
        let reloaded = ClientSettings(defaults: defaults)
        #expect(reloaded.keyPaletteLibrary == library)
        #expect(reloaded.keyPaletteLibrary.preset(forApp: "com.apple.Terminal").name == "Mine")
        reloaded.touchMode = .oneFingerScroll
        #expect(reloaded.keyPaletteLibrary.touchMode(forApp: "com.apple.Terminal", default: reloaded.touchMode) == .trackpad)
        reloaded.keyPaletteLibrary.setTouchMode(nil, forApp: "com.apple.Terminal", appName: "Terminal")
        let reset = ClientSettings(defaults: defaults)
        #expect(reset.keyPaletteLibrary.touchMode(forApp: "com.apple.Terminal", default: reset.touchMode) == .oneFingerScroll)
        #expect(reset.keyPaletteLibrary.preset(forApp: "com.apple.Terminal").name == "Mine")
        defaults.set(Data("not json".utf8), forKey: "keyBarLibrary")
        #expect(ClientSettings(defaults: defaults).keyPaletteLibrary == KeyPaletteLibrary())
    }

    @Test func theFloatingKeyPaletteKeepsItsPlaceAndFold() {
        let defaults = temporaryDefaults()
        let settings = ClientSettings(defaults: defaults)
        #expect(settings.floatingKeyPalettePosition == FloatingKeyPalettePlacement.defaultPosition)
        #expect(!settings.isFloatingKeyPaletteCollapsed)
        settings.floatingKeyPalettePosition = CGPoint(x: 0.25, y: 0.5)
        settings.isFloatingKeyPaletteCollapsed = true
        let reloaded = ClientSettings(defaults: defaults)
        #expect(reloaded.floatingKeyPalettePosition == CGPoint(x: 0.25, y: 0.5))
        #expect(reloaded.isFloatingKeyPaletteCollapsed)
        defaults.set([2.0, -1.0], forKey: "floatingKeyBarPosition")
        #expect(ClientSettings(defaults: defaults).floatingKeyPalettePosition == FloatingKeyPalettePlacement.defaultPosition,
                "a place outside the area is the default")
    }

    @Test func savedServersDecodeFromDefaults() throws {
        let defaults = temporaryDefaults()
        let server = SavedServer(host: "imac.tailnet.ts.net", port: 47800, name: "iMac", serverID: UUID(), lastConnected: .now)
        defaults.set(try JSONEncoder().encode([server]), forKey: "savedServers")
        #expect(SavedServerStore(defaults: defaults).servers == [server])
        #expect(server.id == "imac.tailnet.ts.net:47800")
    }

    @Test func isolatedSavedServerStoreKeepsPairingCodesOutOfKeychain() throws {
        let defaults = temporaryDefaults()
        let host = "keychain-isolation-\(UUID().uuidString).test"
        let port: UInt16 = 1
        let store = SavedServerStore(defaults: defaults)
        store.record(host: host, port: port, pairingCode: "ABCD-EFGH", name: "Isolated", serverID: UUID())
        #expect(store.hasPairingCode(host: host, port: port))
        #expect(store.pairingCode(host: host, port: port) == "ABCD-EFGH")
        #expect(KeychainStore.read(service: SavedServerStore.pairingCodeService, account: "\(host):\(port)") == nil,
                "isolated test stores must not write into the login keychain")
        let saved = try #require(store.servers.first)
        store.forget(saved)
        #expect(!store.hasPairingCode(host: host, port: port))
        #expect(store.servers.isEmpty)

        let sharedCodes = MemoryPairingCodeStore()
        let writer = SavedServerStore(defaults: defaults, pairingCodes: sharedCodes)
        writer.record(host: host, port: port, pairingCode: "WXYZ-1234", name: "Shared", serverID: UUID())
        let reader = SavedServerStore(defaults: defaults, pairingCodes: sharedCodes)
        #expect(reader.pairingCode(host: host, port: port) == "WXYZ-1234")
    }

    @Test func overlayLinesFlagHighLatency() {
        let encoding = EncodingProfile(codec: .h264, lowLatency: true, scale: .oneX, maxFrameRate: 60)
        let stats = StreamStats(framesPerSecond: 58, megabitsPerSecond: 3.5, latencyMilliseconds: 120, pixelWidth: 1600, pixelHeight: 1000)
        let line = OverlayContent.clientLine(stats, encoding: encoding, roundTripMilliseconds: 24)
        #expect(line.label == "Client")
        #expect(line.text.hasPrefix("H264 LL 1600x1000"))
        #expect(line.severity == .critical)
        let content = OverlayContent(client: line, audio: OverlayContent.Line(label: "Audio", text: "opus"))
        #expect(content.lines.map(\.label) == ["Client", "Audio"])
    }

    @Test func audioLineAddsUpTheDelay() {
        var stats = HostAudioPlayer.Stats(codec: .opus, kilobitsPerSecond: 80, bufferMilliseconds: 40, outputMilliseconds: 12,
                                          serverMilliseconds: 70, networkMilliseconds: 8, maxSendGapMilliseconds: 41,
                                          maxArrivalGapMilliseconds: 95, marginMilliseconds: 20, droppedPackets: 0, underruns: 0)
        #expect(OverlayContent.audioLine(stats, previous: nil).text
            == "opus 80 kbps  delay 130 ms (server 70 + network 8 + buffer 40 + output 12)  max gap sent 41 / arrived 95 ms  margin 20 ms  dropped 0  underruns 0")
        stats.networkMilliseconds = nil
        #expect(OverlayContent.audioLine(stats, previous: nil).text
            == "opus 80 kbps  server 70 ms  buffer 40 ms  output 12 ms  max gap sent 41 / arrived 95 ms  margin 20 ms  dropped 0  underruns 0")
    }

    @Test func summaryLineShowsFrameRateAndLatency() {
        var stats = StreamStats(framesPerSecond: 58, megabitsPerSecond: 3.5, latencyMilliseconds: 120, pixelWidth: 1600, pixelHeight: 1000)
        let summary = OverlayContent.summaryLine(stats)
        #expect(summary.text == "58 fps  120 ms")
        #expect(summary.severity == .critical)
        stats.latencyMilliseconds = 50
        #expect(OverlayContent.summaryLine(stats).severity == .warning)
        stats.latencyMilliseconds = nil
        #expect(OverlayContent.summaryLine(stats).text == "58 fps  – ms")
        #expect(OverlayContent.summaryLine(stats).severity == .normal)
    }

    @Test func unlockSnapshotClearsTheListAndEveryWindowIncludingNewDialogs() {
        let platform = FakePlatform()
        let connection = HostConnection(host: "localhost", port: 1, pairingCode: "X", platform: platform,
                                        settings: ClientSettings(defaults: temporaryDefaults()),
                                        servers: SavedServerStore(defaults: temporaryDefaults()))
        connection.handle(.streamStarted(started(streamID: 1, windowID: 10)))
        connection.handle(.streamStarted(started(streamID: 2, windowID: 11)))
        connection.handle(.sessionState(RemoteSessionState(isScreenLocked: true, isOnConsole: true)))
        connection.handle(.streamStarted(started(streamID: 3, windowID: 12, parent: 1)))
        #expect(platform.windows.count == 3)
        #expect(platform.windows.allSatisfy { $0.status == .locked })
        #expect(connection.sessionState?.isScreenLocked == true)
        let unlocked = RemoteSessionState(isScreenLocked: false, isOnConsole: true)
        connection.handle(.sessionState(unlocked))
        #expect(connection.sessionState == unlocked)
        #expect(platform.windows.allSatisfy { $0.status == nil })
        connection.handle(.sessionState(RemoteSessionState(isScreenLocked: false, isOnConsole: false)))
        #expect(platform.windows.allSatisfy { $0.status == .sessionInactive })
        connection.handle(.sessionState(unlocked))
        #expect(platform.windows.allSatisfy { $0.status == nil })
    }

    @Test func aWindowTheServerCannotSendInputToSaysSoUntilDismissed() throws {
        let platform = FakePlatform()
        let connection = HostConnection(host: "localhost", port: 1, pairingCode: "X", platform: platform,
                                        settings: ClientSettings(defaults: temporaryDefaults()),
                                        servers: SavedServerStore(defaults: temporaryDefaults()))
        var blocked = started(streamID: 1, windowID: 10)
        blocked.window.isInputBlocked = true
        connection.handle(.streamStarted(blocked))
        connection.handle(.streamStarted(started(streamID: 2, windowID: 11)))
        let window = try #require(platform.windows.first { $0.windowID == 10 })
        let other = try #require(platform.windows.first { $0.windowID == 11 })
        #expect(window.status == .inputBlocked)
        #expect(other.status == nil)

        // The lock comes first; when it lifts, the message is back.
        let locked = RemoteSessionState(isScreenLocked: true, isOnConsole: true)
        let unlocked = RemoteSessionState(isScreenLocked: false, isOnConsole: true)
        connection.handle(.sessionState(locked))
        #expect(window.status == .locked)
        connection.handle(.sessionState(unlocked))
        #expect(window.status == .inputBlocked)
        #expect(other.status == nil)

        // Dismissed, it stays away; the lock still shows.
        window.onStatusAction?()
        #expect(window.status == nil)
        connection.handle(.sessionState(unlocked))
        #expect(window.status == nil)
        connection.handle(.sessionState(locked))
        #expect(window.status == .locked)
        window.onStatusAction?()
        #expect(window.status == .locked)
    }

    /// The close the server posts reaches an elevated window, unlike injected input: closing it on the remote side asks the
    /// server and keeps viewing it until the server reports it gone, as for any window (W-45; checked on windows-pc 2026-12-04,
    /// which undid review R10; the Rust twin is `closing_on_the_remote_side_a_window_the_server_cannot_send_input_to_closes_it`).
    @Test func closingOnTheRemoteSideAWindowTheServerCannotSendInputToClosesIt() throws {
        let platform = FakePlatform()
        let connection = HostConnection(host: "localhost", port: 1, pairingCode: "X", platform: platform,
                                        settings: ClientSettings(defaults: temporaryDefaults()),
                                        servers: SavedServerStore(defaults: temporaryDefaults()))
        var blocked = started(streamID: 1, windowID: 10)
        blocked.window.isInputBlocked = true
        connection.handle(.streamStarted(blocked))
        connection.handle(.streamStarted(started(streamID: 2, windowID: 11)))
        let window = try #require(platform.windows.first { $0.windowID == 10 })
        let other = try #require(platform.windows.first { $0.windowID == 11 })
        window.onStatusAction?()
        window.onCloseRemote?()
        #expect(!window.isClosed)
        #expect(connection.openWindowIDs.contains(10))
        other.onCloseRemote?()
        #expect(!other.isClosed)
    }

    /// A window that ended and comes back with the same number is a new one: the dismissed notice is not inherited
    /// (review R9, 2026-12-03).
    @Test func aWindowOpenedAgainAfterItsStreamEndedShowsTheNoticeAgain() throws {
        let platform = FakePlatform()
        let connection = HostConnection(host: "localhost", port: 1, pairingCode: "X", platform: platform,
                                        settings: ClientSettings(defaults: temporaryDefaults()),
                                        servers: SavedServerStore(defaults: temporaryDefaults()))
        var first = started(streamID: 1, windowID: 10)
        first.window.isInputBlocked = true
        connection.handle(.streamStarted(first))
        let window = try #require(platform.windows.first)
        window.onStatusAction?()
        #expect(window.status == nil)
        connection.handle(.streamEnded(streamID: 1, reason: "capture ended"))
        #expect(window.isClosed)

        var reopened = started(streamID: 2, windowID: 10)
        reopened.window.isInputBlocked = true
        connection.handle(.streamStarted(reopened))
        #expect(platform.windows.count == 2)
        #expect(platform.windows.last?.status == .inputBlocked)
    }

    /// The button opens the entire screen through `open(windowID:)`, which the Rust twin's test drives
    /// (`a_system_dialog_shows_over_windows_but_not_entire_screens_and_its_button_opens_the_screen`).
    @Test func aSystemDialogShowsOverWindowsButNotOverEntireScreens() throws {
        let platform = FakePlatform()
        let connection = HostConnection(host: "localhost", port: 1, pairingCode: "X", platform: platform,
                                        settings: ClientSettings(defaults: temporaryDefaults()),
                                        servers: SavedServerStore(defaults: temporaryDefaults()))
        connection.handle(.streamStarted(started(streamID: 1, windowID: 10)))
        var display = started(streamID: 2, windowID: WindowInfo.displayWindowID(index: 0))
        display.window.displayID = 1
        connection.handle(.streamStarted(display))
        let window = try #require(platform.windows.first { $0.windowID == 10 })
        let screen = try #require(platform.windows.first { $0.windowID == WindowInfo.displayWindowID(index: 0) })

        let dialog = RemoteSystemDialog(bundleID: "com.apple.SecurityAgent", appName: "SecurityAgent",
                                        displayWindowID: WindowInfo.displayWindowID(index: 0))
        let withDialog = RemoteSessionState(isScreenLocked: false, isOnConsole: true, systemDialog: dialog)
        connection.handle(.sessionState(withDialog))
        #expect(window.status == .systemDialog)
        #expect(window.canOpenDisplay)
        #expect(screen.status == nil)

        // The button keeps the message (it only opens the entire screen); a lock comes first; it goes with the dialog.
        window.onStatusAction?()
        #expect(window.status == .systemDialog)
        connection.handle(.sessionState(RemoteSessionState(isScreenLocked: true, isOnConsole: true, systemDialog: dialog)))
        #expect(window.status == .locked)
        #expect(screen.status == nil)
        connection.handle(.sessionState(RemoteSessionState(isScreenLocked: false, isOnConsole: true)))
        #expect(window.status == nil)
    }

    /// W-136: the consent to control administrator windows and User Account Control prompts, for one connection (the Rust twin
    /// `administrator_windows_and_prompts_ask_for_the_users_consent_which_ends_with_the_connection` checks what is sent).
    @Test func administratorWindowsAndPromptsAskForConsentWhichEndsWithTheConnection() throws {
        let platform = FakePlatform()
        let connection = HostConnection(host: "localhost", port: 1, pairingCode: "X", platform: platform,
                                        settings: ClientSettings(defaults: temporaryDefaults()),
                                        servers: SavedServerStore(defaults: temporaryDefaults()))
        defer { connection.disconnect() }
        let instance = UUID()
        let ack = ControlMessage.helloAck(HelloAck(serverID: UUID(), serverName: "PC", defaultEncoding: started(streamID: 1, windowID: 1).encoding,
                                                   supportedCodecs: [.h264], serverPlatform: .windows, capabilities: [], serverInstanceID: instance))
        connection.handle(ack)
        var blocked = started(streamID: 1, windowID: 10)
        blocked.window.isInputBlocked = true
        connection.handle(.streamStarted(blocked))
        var display = started(streamID: 2, windowID: WindowInfo.displayWindowID(index: 0))
        display.window.displayID = 1
        connection.handle(.streamStarted(display))
        let window = try #require(platform.windows.first { $0.windowID == 10 })
        let screen = try #require(platform.windows.first { $0.windowID == WindowInfo.displayWindowID(index: 0) })

        // The PC does not allow it: nothing to agree to.
        #expect(window.status == .inputBlocked)
        #expect(connection.controlsElevatedWindows == nil)
        window.onElevatedConsent?()
        #expect(connection.controlsElevatedWindows == nil)

        let allowed = RemoteSessionState(isScreenLocked: false, isOnConsole: true, isElevatedInputAllowed: true)
        let prompt = RemoteSessionState(isScreenLocked: false, isOnConsole: true, isSecureDesktopActive: true, isElevatedInputAllowed: true)
        connection.handle(.sessionState(allowed))
        #expect(window.status == .elevatedWindowConsent)
        #expect(screen.status == nil)
        connection.handle(.sessionState(prompt))
        #expect(window.status == .elevatedPromptConsent)
        #expect(screen.status == .elevatedPromptConsent)

        window.onElevatedConsent?()
        #expect(connection.controlsElevatedWindows == true)
        #expect(window.status == .elevatedPromptOnDisplay)
        #expect(window.canOpenDisplay)
        #expect(screen.status == nil)
        connection.handle(.sessionState(allowed))
        #expect(window.status == nil)

        // Taken back in the server's menu, it asks again until Not Now.
        connection.setElevatedInput(false)
        #expect(window.status == .elevatedWindowConsent)
        window.onStatusAction?()
        #expect(window.status == nil)

        // Turned off at the PC and on again, and a new connection: agreed to anew each time.
        connection.setElevatedInput(true)
        connection.handle(.sessionState(RemoteSessionState(isScreenLocked: false, isOnConsole: true)))
        #expect(connection.controlsElevatedWindows == nil)
        connection.handle(.sessionState(allowed))
        #expect(connection.controlsElevatedWindows == false)
        connection.setElevatedInput(true)
        #expect(window.status == nil)
        connection.handle(ack)
        // What the last connection's server allowed does not count for this one until it says so.
        #expect(connection.controlsElevatedWindows == nil)
        connection.setElevatedInput(true)
        #expect(connection.controlsElevatedWindows == nil)
        blocked.streamID = 5
        connection.handle(.streamStarted(blocked))
        connection.handle(.sessionState(allowed))
        #expect(connection.controlsElevatedWindows == false)
        // Not Now was for that connection too.
        #expect(platform.windows.count == 2)
        #expect(window.status == .elevatedWindowConsent)
    }

    /// M-20: the lock screen is on the entire screen, so the lock is not shown over it, and the windows' Locked message
    /// offers it (the Rust twin `a_lock_shows_over_windows_with_a_button_that_opens_the_main_display` drives the button).
    @Test func aLockOffersTheEntireScreenWhileTheLockedSessionIsOnTheConsole() throws {
        let platform = FakePlatform()
        let connection = HostConnection(host: "localhost", port: 1, pairingCode: "X", platform: platform,
                                        settings: ClientSettings(defaults: temporaryDefaults()),
                                        servers: SavedServerStore(defaults: temporaryDefaults()))
        connection.handle(.streamStarted(started(streamID: 1, windowID: 10)))
        var display = started(streamID: 2, windowID: WindowInfo.displayWindowID(index: 0))
        display.window.displayID = 1
        connection.handle(.streamStarted(display))
        let window = try #require(platform.windows.first { $0.windowID == 10 })
        let screen = try #require(platform.windows.first { $0.windowID == WindowInfo.displayWindowID(index: 0) })

        connection.handle(.sessionState(RemoteSessionState(isScreenLocked: true, isOnConsole: true)))
        #expect(window.status == .locked)
        #expect(window.canOpenDisplay)
        #expect(screen.status == nil)
        #expect(!screen.canOpenDisplay)

        // Another user's session in front: this session's lock screen is not on the display.
        connection.handle(.sessionState(RemoteSessionState(isScreenLocked: true, isOnConsole: false)))
        #expect(window.status == .locked)
        #expect(!window.canOpenDisplay)
        #expect(screen.status == .locked)

        // A list without the main display: no button.
        connection.handle(.windowList([WindowInfo(windowID: 10, processID: 1, bundleID: "a", appName: "A", title: "T",
                                                  frame: CGRect(x: 0, y: 0, width: 100, height: 100))]))
        connection.handle(.sessionState(RemoteSessionState(isScreenLocked: true, isOnConsole: true)))
        #expect(window.status == .locked)
        #expect(!window.canOpenDisplay)

        connection.handle(.sessionState(RemoteSessionState(isScreenLocked: false, isOnConsole: true)))
        #expect(window.status == nil)
        #expect(!window.canOpenDisplay)
    }

    /// Review 2026-12-08: a lock that came before the first window list counted the main display as offered; the list
    /// that follows updates the button without another session state (the Rust twin
    /// `a_window_list_updates_the_open_entire_screen_of_a_lock_shown_already`).
    @Test func aWindowListUpdatesTheOpenEntireScreenOfALockShownAlready() throws {
        let platform = FakePlatform()
        let connection = HostConnection(host: "localhost", port: 1, pairingCode: "X", platform: platform,
                                        settings: ClientSettings(defaults: temporaryDefaults()),
                                        servers: SavedServerStore(defaults: temporaryDefaults()))
        connection.handle(.streamStarted(started(streamID: 1, windowID: 10)))
        let window = try #require(platform.windows.first { $0.windowID == 10 })
        connection.handle(.sessionState(RemoteSessionState(isScreenLocked: true, isOnConsole: true)))
        #expect(window.status == .locked)
        #expect(window.canOpenDisplay)

        let app = WindowInfo(windowID: 10, processID: 1, bundleID: "a", appName: "A", title: "T",
                             frame: CGRect(x: 0, y: 0, width: 100, height: 100))
        connection.handle(.windowList([app]))
        #expect(window.status == .locked)
        #expect(!window.canOpenDisplay)

        var display = WindowInfo(windowID: WindowInfo.displayWindowID(index: 0), processID: 0, bundleID: nil,
                                 appName: "Display", title: "Display", frame: CGRect(x: 0, y: 0, width: 100, height: 100))
        display.displayID = 1
        connection.handle(.windowList([app, display]))
        #expect(window.status == .locked)
        #expect(window.canOpenDisplay)
    }

    @Test func windowsFollowStreamsAndTheLockState() {
        let platform = FakePlatform()
        let settings = ClientSettings(defaults: temporaryDefaults())
        settings.windowBorder = .server
        let connection = HostConnection(host: "localhost", port: 1, pairingCode: "X", platform: platform, settings: settings,
                                        servers: SavedServerStore(defaults: temporaryDefaults()))
        connection.handle(.streamStarted(started(streamID: 1, windowID: 10)))
        let window = try! #require(platform.windows.first)
        #expect(window.isPresented)
        #expect(window.showsStatistics == true)
        #expect(window.statisticsCorner == .bottomLeading)
        #expect(window.border == .server(index: ServerColor.index(for: "localhost:1")))
        #expect(connection.openWindowIDs == [10])

        connection.handle(.sessionState(RemoteSessionState(isScreenLocked: true, isOnConsole: true)))
        #expect(window.status == .locked)
        connection.handle(.sessionState(RemoteSessionState(isScreenLocked: false, isOnConsole: true)))
        #expect(window.status == nil)

        // The diagnostics line only shows when enabled.
        connection.handle(.serverStats(ServerStreamStats(streamID: 1, interval: 1, capturedFrames: 60, skippedFrames: 0, sentFrames: 60,
                                                         averageEncodeMilliseconds: 4, maxEncodeMilliseconds: 6, changedArea: 0.1,
                                                         pixelWidth: 100, pixelHeight: 100, scale: 1)))
        #expect(window.overlay?.server != nil)
        #expect(window.overlay?.diagnostics == nil)
        connection.show(StreamStats(framesPerSecond: 58, megabitsPerSecond: 3.5, latencyMilliseconds: 19,
                                    pixelWidth: 100, pixelHeight: 100), for: 1)
        #expect(window.overlay?.lines.map(\.label) == ["Summary"])
        #expect(window.overlay?.lines.first?.text == "58 fps  19 ms")
        settings.statisticsStyle = .detailed
        settings.statisticsCorner = .topLeading
        settings.windowBorder = .off
        settings.showsDiagnostics = true
        connection.applySettings()
        #expect(window.overlay?.diagnostics != nil)
        #expect(window.overlay?.lines.map(\.label) == ["Client", "Server", "Network", "Diagnostics"])
        #expect(window.statisticsCorner == .topLeading)
        #expect(window.border == nil)

        connection.handle(.beginWindowDrag(streamID: 1))
        connection.handle(.beginWindowDrag(streamID: 2))
        #expect(window.windowDragCount == 1)

        connection.handle(.streamEnded(streamID: 1, reason: "closed"))
        #expect(window.isClosed)
        #expect(connection.openWindowIDs.isEmpty)
        #expect(connection.lastError == "closed")
    }

    /// G-78: the client measures only when packets arrive; the server's statistics say every second what it sent.
    @Test func aStreamTheServerSendsNothingOfShowsZeroFramesInsteadOfItsLastRate() {
        let platform = FakePlatform()
        let connection = HostConnection(host: "localhost", port: 1, pairingCode: "X", platform: platform,
                                        settings: ClientSettings(defaults: temporaryDefaults()),
                                        servers: SavedServerStore(defaults: temporaryDefaults()))
        connection.handle(.streamStarted(started(streamID: 1, windowID: 10)))
        let window = try! #require(platform.windows.first)
        func serverStats(sent: Int) -> ControlMessage {
            .serverStats(ServerStreamStats(streamID: 1, interval: 1, capturedFrames: sent, skippedFrames: 0, sentFrames: sent,
                                           averageEncodeMilliseconds: 4, maxEncodeMilliseconds: 6, changedArea: 0.1,
                                           pixelWidth: 1280, pixelHeight: 720, scale: 1))
        }
        connection.show(StreamStats(framesPerSecond: 60, megabitsPerSecond: 5, latencyMilliseconds: 10,
                                    pixelWidth: 1280, pixelHeight: 720), for: 1)
        // Frames sent: the measurement stays.
        connection.handle(serverStats(sent: 60))
        #expect(window.overlay?.lines.first?.text == "60 fps  10 ms")
        // Nothing sent during the server's last second: no frames, no latency; it stays so until the next measurement.
        let shown = window.overlayCount
        connection.handle(serverStats(sent: 0))
        #expect(window.overlay?.lines.first?.text == "0 fps  – ms")
        // The server's lines and the idle values go in one change (P3-7).
        #expect(window.overlayCount == shown + 1)
        connection.handle(serverStats(sent: 0))
        #expect(window.overlay?.lines.first?.text == "0 fps  – ms")
        connection.show(StreamStats(framesPerSecond: 30, megabitsPerSecond: 2, latencyMilliseconds: 12,
                                    pixelWidth: 1280, pixelHeight: 720), for: 1)
        #expect(window.overlay?.lines.first?.text == "30 fps  12 ms")
    }

    @Test func helloAckTellsThePlatformAndRestarts() {
        let platform = FakePlatform()
        let connection = HostConnection(host: "localhost", port: 1, pairingCode: "X", platform: platform,
                                        settings: ClientSettings(defaults: temporaryDefaults()),
                                        servers: SavedServerStore(defaults: temporaryDefaults()))
        defer { connection.disconnect() }
        #expect(connection.serverPlatform == .macOS)
        #expect(connection.supports(.screenUnlock))
        func ack(instance: UUID) -> ControlMessage {
            .helloAck(HelloAck(serverID: UUID(), serverName: "PC", defaultEncoding: started(streamID: 1, windowID: 1).encoding,
                               supportedCodecs: [.h264], serverPlatform: .windows, capabilities: [], serverInstanceID: instance))
        }
        let instance = UUID()
        connection.handle(ack(instance: instance))
        #expect(connection.serverPlatform == .windows)
        #expect(!connection.supports(.screenUnlock))
        connection.handle(.streamStarted(started(streamID: 1, windowID: 10)))
        #expect(platform.serverPlatforms == [.windows])
        let window = try! #require(platform.windows.first)

        // Back on the same server process: the window gets a new stream for the same remote window.
        connection.handle(ack(instance: instance))
        #expect(!window.isClosed)
        connection.handle(.streamStarted(started(streamID: 2, windowID: 10)))
        #expect(window.streamID == 2)
        #expect(platform.windows.count == 1)

        // The server restarted: window ID 10 may be another window now.
        connection.handle(ack(instance: UUID()))
        #expect(window.isClosed)
        #expect(connection.openWindowIDs.isEmpty)
    }

    @Test func serversBeforeProtocol15AreMacs() {
        let ack = HelloAck(serverID: UUID(), serverName: "iMac", defaultEncoding: started(streamID: 1, windowID: 1).encoding,
                           supportedCodecs: [.hevc])
        #expect(ack.platform == .macOS)
        #expect(ServerCapability.allCases.allSatisfy(ack.supports))
        #expect(ServerPlatform.macOS.hasMacWindowButtons)
        #expect(!ServerPlatform.windows.hasMacWindowButtons)
    }

    @Test func remoteAppsAreSeparatedByServerAndApp() {
        let safari = WindowInfo(windowID: 1, processID: 1, bundleID: "com.apple.Safari", appName: "Safari", title: "", frame: .zero)
        let otherSafari = WindowInfo(windowID: 2, processID: 1, bundleID: "com.apple.Safari", appName: "Safari", title: "A", frame: .zero)
        let tool = WindowInfo(windowID: 3, processID: 2, bundleID: nil, appName: "tool", title: "", frame: .zero)
        #expect(RemoteAppID(hostKey: "imac:47800", window: safari) == RemoteAppID(hostKey: "imac:47800", window: otherSafari))
        #expect(RemoteAppID(hostKey: "imac:47800", window: safari) != RemoteAppID(hostKey: "m4:47800", window: safari))
        #expect(RemoteAppID(hostKey: "imac:47800", window: tool).app == "tool")
        #expect(RemoteAppID(hostKey: "imac:47800", window: safari).stableKey == "imac:47800|com.apple.Safari")
    }

    /// G-94: a client let in with the six digits a server shows keeps the pairing code from `helloAck`, never the
    /// six digits, which pass only once.
    @Test func pairingCodeFromHelloAckIsSavedInsteadOfTheSixDigits() {
        let servers = SavedServerStore(defaults: temporaryDefaults(), pairingCodes: MemoryPairingCodeStore())
        let encoding = started(streamID: 1, windowID: 1).encoding
        let shortCode = HostConnection(host: "imac", port: 47800, pairingCode: "123456", platform: FakePlatform(),
                                       settings: ClientSettings(defaults: temporaryDefaults()), servers: servers)
        shortCode.handle(.helloAck(HelloAck(serverID: UUID(), serverName: "iMac", defaultEncoding: encoding,
                                            supportedCodecs: [.hevc], pairingCode: "7KQ2-M9XD-4R1F-ZB0C")))
        #expect(servers.pairingCode(host: "imac", port: 47800) == "7KQ2-M9XD-4R1F-ZB0C")

        let saved = HostConnection(host: "mini", port: 47800, pairingCode: "ABCD-EFGH-JKMN-PQRS", platform: FakePlatform(),
                                   settings: ClientSettings(defaults: temporaryDefaults()), servers: servers)
        saved.handle(.helloAck(HelloAck(serverID: UUID(), serverName: "mini", defaultEncoding: encoding, supportedCodecs: [.hevc])))
        #expect(servers.pairingCode(host: "mini", port: 47800) == "ABCD-EFGH-JKMN-PQRS")
    }

    @Test func iconsAreRequestedOncePerAppAndPassedOn() {
        let platform = FakePlatform()
        let connection = HostConnection(host: "imac", port: 47800, pairingCode: "X", platform: platform,
                                        settings: ClientSettings(defaults: temporaryDefaults()),
                                        servers: SavedServerStore(defaults: temporaryDefaults()))
        connection.handle(.streamStarted(started(streamID: 1, windowID: 10, bundleID: "com.apple.Safari")))
        connection.handle(.streamStarted(started(streamID: 2, windowID: 11, bundleID: "com.apple.Safari")))
        #expect(platform.hostKeys == ["imac:47800", "imac:47800"])
        connection.handle(.appIcon(bundleID: "com.apple.Safari", png: Data([1, 2])))
        #expect(platform.icons["imac:47800 com.apple.Safari"] == Data([1, 2]))
    }

    @Test func appsLaunchAndListActionsUseProtocol14() async throws {
        let listener = try NWListener(using: .deskMelt, on: .any)
        let peers = Mutex<[MessageConnection]>([])
        let messages = Mutex<[ControlMessage]>([])
        listener.newConnectionHandler = { incoming in
            let peer = MessageConnection(connection: incoming, label: "test.apps")
            peers.withLock { $0.append(peer) }
            peer.start { event in
                if case .message(.control(let message)) = event { messages.withLock { $0.append(message) } }
            }
        }
        let port = try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<UInt16, Error>) in
            listener.stateUpdateHandler = { state in
                switch state {
                case .ready: continuation.resume(returning: listener.port!.rawValue)
                case .failed(let error): continuation.resume(throwing: error)
                default: break
                }
            }
            listener.start(queue: DispatchQueue(label: "test.apps.listener"))
        }
        defer {
            listener.cancel()
            peers.withLock { $0.forEach { $0.cancel() } }
        }
        let platform = FakePlatform()
        let settings = ClientSettings(defaults: temporaryDefaults())
        settings.closeButtonAction = .closeRemote
        let connection = HostConnection(host: "127.0.0.1", port: port, pairingCode: "X", platform: platform,
                                        settings: settings,
                                        servers: SavedServerStore(defaults: temporaryDefaults()))
        connection.requestLaunch(bundleID: "com.apple.calculator")
        connection.requestLaunch(bundleID: "com.apple.calculator")
        #expect(connection.launchingApps.isEmpty)
        connection.connect()
        defer { connection.disconnect() }
        try await waitUntil { messages.withLock { !$0.isEmpty } }
        connection.handle(.helloAck(HelloAck(serverID: UUID(), serverName: "Test",
                                              defaultEncoding: started(streamID: 1, windowID: 42).encoding, supportedCodecs: [.hevc])))
        let app = LaunchableApp(bundleID: "com.apple.calculator", name: "Calculator", isRunning: false, isInDock: true)
        connection.handle(.appList([app]))
        connection.handle(.appList([app]))
        // The Apps list and an opened window share the same icon-request cache.
        connection.handle(.streamStarted(started(streamID: 2, windowID: 43, bundleID: app.bundleID)))
        try await waitUntil { messages.withLock { $0.contains(.requestAppIcon(bundleID: app.bundleID)) } }
        #expect(messages.withLock { $0.filter { $0 == .requestAppIcon(bundleID: app.bundleID) }.count } == 1)
        #expect(connection.apps == [app])

        let image = try #require(CGContext(data: nil, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4,
                                           space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)?.makeImage())
        let png = NSMutableData()
        let destination = try #require(CGImageDestinationCreateWithData(png, "public.png" as CFString, 1, nil))
        CGImageDestinationAddImage(destination, image, nil)
        #expect(CGImageDestinationFinalize(destination))
        connection.handle(.appIcon(bundleID: app.bundleID, png: png as Data))
        #expect(connection.appIcons[app.bundleID]?.width == 1)
        #expect(platform.icons["127.0.0.1:\(port) \(app.bundleID)"] == png as Data)

        connection.launch(app)
        connection.launch(app)
        #expect(connection.launchingApps == [app.bundleID])
        connection.handle(.appLaunched(bundleID: app.bundleID, windowID: 42))
        #expect(connection.launchingApps.isEmpty)
        connection.handle(.appLaunched(bundleID: app.bundleID, windowID: 42))
        try await waitUntil { messages.withLock { $0.contains(.openStream(OpenStream(windowID: 42, clientScale: 2, priority: .smoothness))) } }
        #expect(messages.withLock { $0.filter { if case .openStream = $0 { true } else { false } }.count } == 1)
        #expect(messages.withLock { $0.filter { $0 == .launchApp(bundleID: app.bundleID) }.count } == 1)

        connection.handle(.streamStarted(started(streamID: 1, windowID: 42, bundleID: app.bundleID)))
        #expect(platform.presentedAppLaunches == [42])
        let window = try #require(platform.windows.last)
        connection.handle(.appLaunched(bundleID: app.bundleID, windowID: 42))
        #expect(window.presentationCount == 2)
        #expect(platform.windows.count == 2)
        #expect(platform.presentedAppLaunches == [42], "duplicate responses must not activate the app")
        connection.requestLaunch(bundleID: app.bundleID)
        connection.handle(.appLaunched(bundleID: app.bundleID, windowID: 42))
        #expect(platform.presentedAppLaunches == [42, 42], "a launch of an existing window must activate that window")
        connection.launch(app)
        connection.handle(.appLaunched(bundleID: app.bundleID, windowID: nil))
        #expect(connection.launchingApps.isEmpty)
        #expect(connection.lastError == "Calculator has no window to show.")
        connection.launch(app)
        connection.handle(.error(message: "Launch failed"))
        #expect(connection.launchingApps.isEmpty)
        #expect(connection.lastError == "Launch failed")

        let info = started(streamID: 1, windowID: 42).window
        connection.closeRemote(info)
        connection.quit(bundleID: app.bundleID)
        connection.stopViewing(windowID: 42)
        #expect(window.isClosed)
        #expect(!connection.openWindowIDs.contains(42))
        // Closing a display on the remote Mac is never sent, even if requested through the API.
        var display = info
        display.displayID = 1
        display.windowID = WindowInfo.displayWindowID(index: 0)
        connection.closeRemote(display)
        try await waitUntil { messages.withLock { $0.contains(.closeStream(streamID: 1)) } }

        // A child window that the list has too, with its × (the review ba6c972..1a6a7df, codex R5): only the child ends.
        connection.handle(.streamStarted(started(streamID: 3, windowID: 50, parent: 2)))
        let child = try #require(platform.windows.last)
        #expect(connection.openWindowIDs.isSuperset(of: [43, 50]))
        connection.stopViewing(windowID: 50)
        #expect(child.isClosed)
        #expect(connection.openWindowIDs.contains(43) && !connection.openWindowIDs.contains(50))
        try await waitUntil { messages.withLock { $0.contains(.closeStream(streamID: 3)) } }
        #expect(!messages.withLock { $0.contains(.closeStream(streamID: 2)) })

        // The list's × always stops viewing, even when the native close button closes remotely.
        let otherWindow = try #require(platform.windows.first)
        connection.stopViewing(windowID: 43)
        try await waitUntil { messages.withLock { $0.contains(.closeStream(streamID: 2)) } }
        #expect(otherWindow.isClosed)
        #expect(!connection.openWindowIDs.contains(43))
        let sent = messages.withLock { $0 }
        #expect(sent.contains(.listWindows))
        #expect(sent.contains(.listApps))
        #expect(sent.contains(.closeRemoteWindow(windowID: 42)))
        #expect(sent.contains(.quitApp(bundleID: app.bundleID)))
        #expect(!sent.contains(.closeRemoteWindow(windowID: display.windowID)))
        #expect(!sent.contains(.closeRemoteWindow(windowID: 43)))
        #expect(!sent.contains(.closeWindow(streamID: 2)))

        connection.launch(app)
        connection.handle(.closed(reason: "Lost connection"))
        #expect(connection.launchingApps.isEmpty)
    }
}

@MainActor
private func waitUntil(_ condition: () -> Bool) async throws {
    let start = ContinuousClock.now
    while !condition(), start.duration(to: .now) < .seconds(3) {
        try await Task.sleep(for: .milliseconds(10))
    }
    #expect(condition())
}

@MainActor @Suite(.timeLimit(.minutes(1))) struct ScreenshotCompletionTests {
    @Test(arguments: ["success", "cancel", "invalid-packet", "disconnect-before-offer", "disconnect-during-transfer"])
    func picturesFinishOnceWithoutWaitingForTimeout(_ scenario: String) async throws {
        try await checkPicture(scenario)
    }

    @Test func aDelayedOfferDoesNotUseUpTheCompletionWait() async throws {
        // Acceptance runs on a utility queue, independently of the main actor. A busy host may delay it beyond the
        // former polling budget without anything being wrong with screenshot completion.
        try await checkPicture("success", offerDelay: 3.2)
    }

    private func checkPicture(_ scenario: String, offerDelay: TimeInterval = 0) async throws {
        let listener = try NWListener(using: .deskMelt, on: .any)
        let peers = Mutex<[MessageConnection]>([])
        let received = AsyncStream<ControlMessage>.makeStream()
        var messages = received.stream.makeAsyncIterator()
        listener.newConnectionHandler = { incoming in
            let peer = MessageConnection(connection: incoming)
            peers.withLock { $0.append(peer) }
            peer.start { event in
                if case .message(.control(let message)) = event { received.continuation.yield(message) }
            }
        }
        let port = try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<UInt16, Error>) in
            listener.stateUpdateHandler = { state in
                switch state {
                case .ready: continuation.resume(returning: listener.port!.rawValue)
                case .failed(let error): continuation.resume(throwing: error)
                default: break
                }
            }
            listener.start(queue: DispatchQueue(label: "test.screenshot.completion"))
        }
        defer {
            listener.cancel()
            peers.withLock { $0.forEach { $0.cancel() } }
            received.continuation.finish()
        }
        let connection = HostConnection(host: "127.0.0.1", port: port, pairingCode: "X", platform: FakePlatform(),
            settings: ClientSettings(defaults: temporaryDefaults()), servers: SavedServerStore(defaults: temporaryDefaults()))
        connection.connect()
        defer { connection.disconnect() }
        // Await handshake/transfer events instead of giving every setup step the same three-second polling budget
        // as completion. The suite limit still bounds a missing event, and a screenshot timeout remains a failure.
        _ = try await message(matching: { if case .hello = $0 { true } else { false } }, from: &messages)
        connection.handle(.helloAck(HelloAck(serverID: UUID(), serverName: "Test",
            defaultEncoding: started(streamID: 1, windowID: 10).encoding, supportedCodecs: [.hevc], capabilities: [.screenshot])))
        var results: [Result<URL, ScreenshotError>] = []
        let completed = AsyncStream<Result<URL, ScreenshotError>>.makeStream()
        defer { completed.continuation.finish() }
        var completions = completed.stream.makeAsyncIterator()
        connection.requestScreenshot(streamID: 1) {
            results.append($0)
            completed.continuation.yield($0)
        }
        let request = try await message(matching: { if case .requestScreenshot = $0 { true } else { false } }, from: &messages)
        guard case .requestScreenshot(_, let requestID) = request else {
            Issue.record("Expected the screenshot request")
            return
        }
        let peer = try #require(peers.withLock { $0.first })
        let transferID: UInt32 = 0x8000_0001
        let bytes = Data([1, 2, 3, 4])
        if scenario != "disconnect-before-offer" {
            let offer = ControlMessage.offerFiles(FileOffer(transferID: transferID,
                items: [FileItem(relativePath: "Screenshot.png", kind: .file, size: UInt64(bytes.count))],
                totalBytes: UInt64(bytes.count), purpose: .screenshot(requestID: requestID)))
            if offerDelay > 0 {
                peer.queue.asyncAfter(deadline: .now() + offerDelay) { peer.send(.control(offer)) }
            } else {
                peer.send(.control(offer))
            }
            _ = try await message(matching: { $0 == .fileOfferAnswer(transferID: transferID, isAccepted: true, reason: nil) },
                                  from: &messages)
            try await Task.sleep(for: .milliseconds(40))
            #expect(results.isEmpty, "A progress update must not finish the picture request")
        }
        switch scenario {
        case "success", "invalid-packet":
            peer.send(.file(FilePacket(transferID: transferID, itemIndex: 0,
                                      offset: scenario == "success" ? 0 : 1, data: bytes)))
        case "cancel": peer.send(.control(.cancelFileTransfer(transferID: transferID)))
        default: peer.cancel()
        }
        let next = await completions.next(isolation: #isolation)
        let result = try #require(next)
        if scenario == "success" {
            let url = try result.get()
            defer { try? FileManager.default.removeItem(at: url.deletingLastPathComponent()) }
            #expect(try Data(contentsOf: url) == bytes)
        } else if case .failure(.failed(let reason)) = result {
            #expect(!reason.isEmpty)
        } else {
            Issue.record("A transfer failure or disconnect must fail immediately, not time out")
        }
        connection.handle(.screenshotFailed(requestID: requestID, reason: "late failure"))
        #expect(results.count == 1, "A late server failure must not complete the same request twice")
    }

    private func message(matching predicate: (ControlMessage) -> Bool,
                         from messages: inout AsyncStream<ControlMessage>.Iterator) async throws -> ControlMessage {
        while let message = await messages.next(isolation: #isolation) {
            if predicate(message) { return message }
        }
        throw CancellationError()
    }
}

@MainActor @Suite struct ForegroundWindowTests {
    @Test func streamMetadataPreservesForegroundUntilANewWindowList() {
        let connection = HostConnection(host: "localhost", port: 1, pairingCode: "X", platform: FakePlatform(),
                                        settings: ClientSettings(defaults: temporaryDefaults()),
                                        servers: SavedServerStore(defaults: temporaryDefaults()))
        let stream = started(streamID: 1, windowID: 10)
        var first = stream.window
        first.isFrontmost = true
        var second = started(streamID: 2, windowID: 11).window
        connection.handle(.windowList([first, second]))
        connection.handle(.streamStarted(stream))
        #expect(connection.windows[0].isFrontmost == true)
        var changed = stream.window
        changed.title = "Edited"
        changed.frame = CGRect(x: 20, y: 30, width: 900, height: 700)
        connection.handle(.windowChanged(WindowChanged(streamID: 1, window: changed, isMinimized: false)))
        #expect(connection.windows[0].isFrontmost == true)
        #expect(connection.windows[0].title == "Edited")
        #expect(connection.windows[0].frame == changed.frame)
        first.isFrontmost = nil
        second.isFrontmost = true
        connection.handle(.windowList([first, second]))
        connection.handle(.windowChanged(WindowChanged(streamID: 1, window: changed, isMinimized: false)))
        #expect(connection.windows[0].isFrontmost == nil)
        #expect(connection.windows[1].isFrontmost == true)
        second.isFrontmost = nil
        connection.handle(.windowList([second]))
        #expect(connection.windows.allSatisfy { $0.isFrontmost == nil })
        connection.handle(.windowList([]))
        #expect(connection.windows.isEmpty)
    }
}

@MainActor @Suite struct MinimizedWindowTests {
    @Test func minimizedWindowsSkipThumbnailsAndRestoreExistingStreams() async throws {
        let listener = try NWListener(using: .deskMelt, on: .any)
        let peers = Mutex<[MessageConnection]>([])
        let received = Mutex<[ControlMessage]>([])
        listener.newConnectionHandler = { incoming in
            let peer = MessageConnection(connection: incoming)
            peers.withLock { $0.append(peer) }
            peer.start { event in
                if case .message(.control(let message)) = event { received.withLock { $0.append(message) } }
            }
        }
        let port = try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<UInt16, Error>) in
            listener.stateUpdateHandler = { state in
                switch state {
                case .ready: continuation.resume(returning: listener.port!.rawValue)
                case .failed(let error): continuation.resume(throwing: error)
                default: break
                }
            }
            listener.start(queue: DispatchQueue(label: "test.minimized.windows"))
        }
        defer { listener.cancel(); peers.withLock { $0.forEach { $0.cancel() } } }
        let platform = FakePlatform()
        let connection = HostConnection(host: "127.0.0.1", port: port, pairingCode: "X", platform: platform,
            settings: ClientSettings(defaults: temporaryDefaults()), servers: SavedServerStore(defaults: temporaryDefaults()))
        connection.connect()
        defer { connection.disconnect() }
        try await waitUntil { received.withLock { !$0.isEmpty } }
        connection.handle(.helloAck(HelloAck(serverID: UUID(), serverName: "Test",
            defaultEncoding: started(streamID: 1, windowID: 10).encoding, supportedCodecs: [.hevc])))
        let normal = started(streamID: 1, windowID: 10).window
        var minimized = started(streamID: 2, windowID: 11).window
        minimized.isMinimized = true
        connection.handle(.windowList([normal, minimized]))
        connection.open(minimized)
        try await waitUntil { received.withLock { $0.contains { if case .openStream(let request) = $0 { request.windowID == 11 } else { false } } } }
        #expect(received.withLock { $0.contains(.requestThumbnail(windowID: 10, maxPixelSize: 320)) })
        #expect(!received.withLock { $0.contains(.requestThumbnail(windowID: 11, maxPixelSize: 320)) })
        // A newly opened stream clears the minimized badge; later changes put it back without a refresh.
        let stream = started(streamID: 2, windowID: 11)
        connection.handle(.streamStarted(stream))
        #expect(connection.windows.first { $0.windowID == 11 }?.isMinimized == nil)
        connection.handle(.windowChanged(WindowChanged(streamID: 2, window: stream.window, isMinimized: true)))
        let current = try #require(connection.windows.first { $0.windowID == 11 })
        #expect(current.isMinimized == true)
        connection.open(current)
        try await waitUntil { received.withLock { $0.contains(.setWindowMinimized(streamID: 2, isMinimized: false)) } }
        #expect(platform.windows.count == 1)
        #expect(platform.windows.first?.presentationCount == 2)
        #expect(received.withLock { $0.filter { if case .openStream = $0 { true } else { false } }.count } == 1)
        // Opening a normal/maximized stream again must not send SW_RESTORE via setWindowMinimized(false).
        connection.handle(.windowChanged(WindowChanged(streamID: 2, window: stream.window, isMinimized: false)))
        connection.open(try #require(connection.windows.first { $0.windowID == 11 }))
        try await Task.sleep(for: .milliseconds(40))
        #expect(received.withLock { $0.filter { $0 == .setWindowMinimized(streamID: 2, isMinimized: false) }.count } == 1)
        connection.handle(.windowChanged(WindowChanged(streamID: 2, window: stream.window, isMinimized: true)))
        connection.handle(.sessionState(RemoteSessionState(isScreenLocked: true, isOnConsole: true)))
        connection.open(try #require(connection.windows.first { $0.windowID == 11 }))
        try await Task.sleep(for: .milliseconds(40))
        #expect(received.withLock { $0.filter { $0 == .setWindowMinimized(streamID: 2, isMinimized: false) }.count } == 1,
                "A locked server's window must not be restored")
    }
}

private final class TestServer: @unchecked Sendable {
    let listener: NWListener
    let peers = Mutex<[MessageConnection]>([])
    let received = Mutex<[ControlMessage]>([])
    var port: UInt16 = 0

    init(label: String) async throws {
        listener = try NWListener(using: .deskMelt, on: .any)
        listener.newConnectionHandler = { [self] incoming in
            let peer = MessageConnection(connection: incoming)
            peers.withLock { $0.append(peer) }
            peer.start { event in
                if case .message(.control(let message)) = event { self.received.withLock { $0.append(message) } }
            }
        }
        port = try await withCheckedThrowingContinuation { [listener] (continuation: CheckedContinuation<UInt16, Error>) in
            listener.stateUpdateHandler = { state in
                switch state {
                case .ready: continuation.resume(returning: listener.port!.rawValue)
                case .failed(let error): continuation.resume(throwing: error)
                default: break
                }
            }
            listener.start(queue: DispatchQueue(label: label))
        }
    }

    func stop() {
        listener.cancel()
        peers.withLock { $0.forEach { $0.cancel() } }
    }
}

@MainActor @Suite struct RemoteNotificationTests {
    private let notification = RemoteNotification(id: 7, appID: "com.example.Chat", appName: "Chat", title: "Alice", body: "Hi")

    @Test func forwardingFollowsTheServersCapabilityAndTheSetting() async throws {
        let server = try await TestServer(label: "test.notifications.forwarding")
        defer { server.stop() }
        let platform = FakePlatform()
        let settings = ClientSettings(defaults: temporaryDefaults())
        let connection = HostConnection(host: "127.0.0.1", port: server.port, pairingCode: "X", platform: platform,
            settings: settings, servers: SavedServerStore(defaults: temporaryDefaults()))
        connection.connect()
        defer { connection.disconnect() }
        try await waitUntil { server.received.withLock { !$0.isEmpty } }
        let encoding = started(streamID: 1, windowID: 10).encoding
        connection.handle(.helloAck(HelloAck(serverID: UUID(), serverName: "Test", defaultEncoding: encoding,
                                             supportedCodecs: [.hevc], capabilities: [.notifications])))
        try await waitUntil { server.received.withLock { $0.contains(.setNotificationForwarding(isEnabled: true)) } }
        connection.handle(.appIcon(bundleID: "com.example.Chat", png: nil))
        connection.handle(.remoteNotification(notification))
        #expect(platform.notifications == [notification])
        settings.showsRemoteNotifications = false
        connection.applyNotificationForwarding()
        try await waitUntil { server.received.withLock { $0.contains(.setNotificationForwarding(isEnabled: false)) } }
        connection.handle(.remoteNotification(notification))
        #expect(platform.notifications.count == 1, "A notification arriving after the setting was turned off is dropped")
    }

    @Test func aServerWithoutTheCapabilityIsNotAsked() async throws {
        let server = try await TestServer(label: "test.notifications.capability")
        defer { server.stop() }
        let connection = HostConnection(host: "127.0.0.1", port: server.port, pairingCode: "X", platform: FakePlatform(),
            settings: ClientSettings(defaults: temporaryDefaults()), servers: SavedServerStore(defaults: temporaryDefaults()))
        connection.connect()
        defer { connection.disconnect() }
        try await waitUntil { server.received.withLock { !$0.isEmpty } }
        connection.handle(.helloAck(HelloAck(serverID: UUID(), serverName: "Test",
            defaultEncoding: started(streamID: 1, windowID: 10).encoding, supportedCodecs: [.hevc], capabilities: [.audio])))
        try await waitUntil { server.received.withLock { $0.contains { if case .setAudio = $0 { true } else { false } } } }
        try await Task.sleep(for: .milliseconds(40))
        #expect(!server.received.withLock { $0.contains { if case .setNotificationForwarding = $0 { true } else { false } } })
    }

    @Test func aClickOpensTheWindowTheServerReports() async throws {
        let server = try await TestServer(label: "test.notifications.open")
        defer { server.stop() }
        let platform = FakePlatform()
        let connection = HostConnection(host: "127.0.0.1", port: server.port, pairingCode: "X", platform: platform,
            settings: ClientSettings(defaults: temporaryDefaults()), servers: SavedServerStore(defaults: temporaryDefaults()))
        connection.connect()
        defer { connection.disconnect() }
        try await waitUntil { server.received.withLock { !$0.isEmpty } }
        connection.handle(.helloAck(HelloAck(serverID: UUID(), serverName: "Test",
            defaultEncoding: started(streamID: 1, windowID: 10).encoding, supportedCodecs: [.hevc], capabilities: [.notifications])))
        connection.handle(.remoteNotification(notification))
        connection.openNotification(id: 7, appID: "com.example.Chat")
        try await waitUntil { server.received.withLock { $0.contains(.openNotification(id: 7, appID: "com.example.Chat")) } }
        // A window that is not shown yet is opened ...
        connection.handle(.notificationOpened(id: 7, windowID: 10))
        try await waitUntil { server.received.withLock { $0.contains { if case .openStream(let request) = $0 { request.windowID == 10 } else { false } } } }
        connection.handle(.streamStarted(started(streamID: 1, windowID: 10)))
        // ... and one that is shown is brought forward without a second stream.
        connection.handle(.notificationOpened(id: 7, windowID: 10))
        try await Task.sleep(for: .milliseconds(40))
        #expect(platform.windows.first?.presentationCount == 2)
        #expect(server.received.withLock { $0.filter { if case .openStream = $0 { true } else { false } }.count } == 1)
        // An app without a window is reported by name.
        connection.handle(.remoteNotification(RemoteNotification(id: 8, appID: nil, appName: "Chat", title: "", body: "")))
        connection.handle(.notificationOpened(id: 8, windowID: nil))
        #expect(connection.lastError == "Chat has no window to show.")
    }

    /// G-100: a window of its own the user's operation brought up on the server opens, once.
    @Test func aWindowTheUsersOperationBroughtUpOpens() async throws {
        let server = try await TestServer(label: "test.windowOpenedByInput")
        defer { server.stop() }
        let platform = FakePlatform()
        let connection = HostConnection(host: "127.0.0.1", port: server.port, pairingCode: "X", platform: platform,
            settings: ClientSettings(defaults: temporaryDefaults()), servers: SavedServerStore(defaults: temporaryDefaults()))
        connection.connect()
        defer { connection.disconnect() }
        try await waitUntil { server.received.withLock { !$0.isEmpty } }
        connection.handle(.helloAck(HelloAck(serverID: UUID(), serverName: "Test",
            defaultEncoding: started(streamID: 1, windowID: 10).encoding, supportedCodecs: [.hevc])))
        let window = WindowInfo(windowID: 10, processID: 1, bundleID: "com.apple.finder", appName: "Finder", title: "nihondo",
                                frame: CGRect(x: 0, y: 0, width: 800, height: 600))
        connection.handle(.windowOpenedByInput(window: window))
        try await waitUntil { server.received.withLock { $0.contains { if case .openStream(let request) = $0 { request.windowID == 10 } else { false } } } }
        connection.handle(.streamStarted(started(streamID: 1, windowID: 10)))
        // Brought up again: the window is presented, no second stream.
        connection.handle(.windowOpenedByInput(window: window))
        try await Task.sleep(for: .milliseconds(40))
        #expect(platform.windows.first?.presentationCount == 2)
        #expect(server.received.withLock { $0.filter { if case .openStream = $0 { true } else { false } }.count } == 1)
    }

    /// G-118: the controls work on what another client shows, on the entire screen without one, and no window is opened for
    /// what an operation brings up; the streams opened for the mode go at its end, and the sound is off meanwhile.
    @Test func controlsOnlyFollowsWhatAnotherClientShows() async throws {
        let server = try await TestServer(label: "test.controlsOnly")
        defer { server.stop() }
        let platform = FakePlatform()
        let settings = ClientSettings(defaults: temporaryDefaults())
        settings.audioMode = .entireMac
        let connection = HostConnection(host: "127.0.0.1", port: server.port, pairingCode: "X", platform: platform,
            settings: settings, servers: SavedServerStore(defaults: temporaryDefaults()))
        connection.connect()
        defer { connection.disconnect() }
        try await waitUntil { server.received.withLock { !$0.isEmpty } }
        connection.handle(.helloAck(HelloAck(serverID: UUID(), serverName: "Test",
            defaultEncoding: started(streamID: 1, windowID: 10).encoding, supportedCodecs: [.hevc], supportsControlsOnly: true)))
        let screen = WindowInfo(windowID: 1, processID: 0, bundleID: nil, appName: "Screen", title: "",
                                frame: CGRect(x: 0, y: 0, width: 1000, height: 500), displayID: 1)
        let second = WindowInfo(windowID: 2, processID: 0, bundleID: nil, appName: "Screen 2", title: "",
                                frame: CGRect(x: 1000, y: 0, width: 500, height: 500), displayID: 1)
        let window = started(streamID: 5, windowID: 10).window
        func opened(_ id: UInt32) -> Int {
            server.received.withLock { $0.filter { if case .openStream(let request) = $0 { request.windowID == id } else { false } }.count }
        }
        var ends = 0
        connection.startControlsOnly(showing: nil) { ends += 1 }
        try await waitUntil { server.received.withLock { $0.contains(.setControlsOnly(isEnabled: true)) && $0.last(where: Self.isAudio) == .setAudio(mode: .off) } }
        connection.handle(.windowList([screen, second, window]))
        connection.handle(.controlTarget(window: nil))
        try await waitUntil { opened(1) == 1 }
        connection.handle(.streamStarted(StreamStarted(streamID: 4, window: screen, encoding: connection.defaultEncoding!)))
        #expect(connection.controls?.shown == 1)
        #expect(connection.displaysBeside(windowID: 1) == [CGRect(x: 1, y: 0, width: 0.5, height: 1)])
        #expect(connection.displaysBeside(windowID: 10).isEmpty)

        connection.handle(.controlTarget(window: window))
        try await waitUntil { opened(10) == 1 }
        connection.handle(.streamStarted(started(streamID: 5, windowID: 10)))
        try await waitUntil { server.received.withLock { $0.contains(.closeStream(streamID: 4)) } }
        #expect(platform.windows[0].isClosed && !platform.windows[1].isClosed)

        connection.handle(.windowOpenedByInput(window: started(streamID: 9, windowID: 11).window))
        connection.handle(.remotePointer(streamID: 5, position: NormalizedPoint(x: 0.5, y: 0.25)))
        #expect(platform.windows[1].remotePointers == [NormalizedPoint(x: 0.5, y: 0.25)])

        connection.endControlsOnly()
        try await waitUntil { server.received.withLock { $0.contains(.setControlsOnly(isEnabled: false)) && $0.last(where: Self.isAudio) == .setAudio(mode: .entireMac) } }
        #expect(platform.windows[1].isClosed)
        #expect(opened(11) == 0)
        #expect(connection.controls == nil && ends == 1)
    }

    /// The review 5e8901e..59d5f2d: an error names the window it is about, a child is worked through its window, and a window that
    /// was still on its way when the mode ended does not come up.
    @Test func theControlsKeepWhatWasAskedForApart() async throws {
        let server = try await TestServer(label: "test.controlsOnly.requests")
        defer { server.stop() }
        let platform = FakePlatform()
        let connection = HostConnection(host: "127.0.0.1", port: server.port, pairingCode: "X", platform: platform,
            settings: ClientSettings(defaults: temporaryDefaults()), servers: SavedServerStore(defaults: temporaryDefaults()))
        connection.connect()
        defer { connection.disconnect() }
        try await waitUntil { server.received.withLock { !$0.isEmpty } }
        connection.handle(.helloAck(HelloAck(serverID: UUID(), serverName: "Test",
            defaultEncoding: started(streamID: 1, windowID: 10).encoding, supportedCodecs: [.hevc], supportsControlsOnly: true)))
        let screen = WindowInfo(windowID: 1, processID: 0, bundleID: nil, appName: "Screen", title: "", frame: .zero, displayID: 1)
        func opened(_ id: UInt32) -> Int {
            server.received.withLock { $0.filter { if case .openStream(let request) = $0 { request.windowID == id } else { false } }.count }
        }
        connection.startControlsOnly(showing: nil) {}
        connection.handle(.windowList([screen, started(streamID: 5, windowID: 10).window, started(streamID: 5, windowID: 30).window]))
        connection.handle(.controlTarget(window: started(streamID: 5, windowID: 30).window))
        // Asked for by name while the mode is on: the controls go there, and no window opens beside them.
        connection.open(started(streamID: 5, windowID: 10).window)
        #expect(connection.controls?.choice == .window(10))
        try await waitUntil { opened(30) == 1 && opened(10) == 1 }

        // The target of before could not be opened; the chosen window is still on its way.
        connection.handle(.error(message: "gone", windowID: 30))
        #expect(connection.controls?.choice == .window(10) && connection.lastError == "gone")
        // An error that names no window is about something else.
        connection.handle(.error(message: "other"))
        #expect(connection.controls?.choice == .window(10))
        connection.handle(.streamStarted(started(streamID: 5, windowID: 10)))
        connection.handle(.streamStarted(started(streamID: 6, windowID: 20, parent: 5)))
        #expect(connection.childWindowIDs == [20])
        connection.chooseControlled(.automatic)
        connection.chooseControlled(.window(20))
        #expect(connection.controls?.choice == .window(10) && connection.controls?.shown == 10)
        connection.handle(.streamEnded(streamID: 6, reason: "closed"))

        // The mode ends while the screen is on its way; an error about something else in between changes nothing (the review
        // 59d5f2d..1230eaa, Codex R3).
        connection.handle(.controlTarget(window: nil))
        connection.chooseControlled(.automatic)
        try await waitUntil { opened(1) == 1 }
        connection.handle(.error(message: "other"))
        connection.endControlsOnly()
        let shown = platform.windows.count
        connection.handle(.streamStarted(StreamStarted(streamID: 7, window: screen, encoding: connection.defaultEncoding!)))
        try await waitUntil { server.received.withLock { $0.contains(.closeStream(streamID: 7)) } }
        #expect(platform.windows.count == shown)

        // Unless the user asks for that window meanwhile.
        connection.startControlsOnly(showing: nil) {}
        connection.handle(.controlTarget(window: nil))
        connection.handle(.windowList([screen]))
        try await waitUntil { opened(1) == 2 }
        connection.handle(.error(message: "other"))
        connection.endControlsOnly()
        connection.open(screen)
        connection.handle(.streamStarted(StreamStarted(streamID: 8, window: screen, encoding: connection.defaultEncoding!)))
        #expect(platform.windows.count == shown + 1 && platform.windows.last?.isClosed == false)
        #expect(opened(1) == 2)
    }

    /// A server from before the mode closes the connection at a message it does not know.
    @Test func controlsOnlyWorksWithAServerThatDoesNotKnowIt() async throws {
        let server = try await TestServer(label: "test.controlsOnly.older")
        defer { server.stop() }
        let platform = FakePlatform()
        let connection = HostConnection(host: "127.0.0.1", port: server.port, pairingCode: "X", platform: platform,
            settings: ClientSettings(defaults: temporaryDefaults()), servers: SavedServerStore(defaults: temporaryDefaults()))
        connection.connect()
        defer { connection.disconnect() }
        try await waitUntil { server.received.withLock { !$0.isEmpty } }
        connection.handle(.helloAck(HelloAck(serverID: UUID(), serverName: "Test",
            defaultEncoding: started(streamID: 1, windowID: 10).encoding, supportedCodecs: [.hevc])))
        var ends = 0
        connection.startControlsOnly(showing: nil) { ends += 1 }
        connection.handle(.windowList([WindowInfo(windowID: 1, processID: 0, bundleID: nil, appName: "Screen", title: "", frame: .zero, displayID: 1)]))
        try await waitUntil { server.received.withLock { $0.contains { if case .openStream(let request) = $0 { request.windowID == 1 } else { false } } } }
        #expect(!server.received.withLock { $0.contains(.setControlsOnly(isEnabled: true)) })
        connection.disconnect()
        try await waitUntil { ends == 1 }
        #expect(connection.controls == nil)
    }

    private nonisolated static func isAudio(_ message: ControlMessage) -> Bool {
        if case .setAudio = message { true } else { false }
    }

    @Test func aClickWhileDisconnectedWaitsForTheConnection() async throws {
        let server = try await TestServer(label: "test.notifications.pending")
        defer { server.stop() }
        let connection = HostConnection(host: "127.0.0.1", port: server.port, pairingCode: "X", platform: FakePlatform(),
            settings: ClientSettings(defaults: temporaryDefaults()), servers: SavedServerStore(defaults: temporaryDefaults()))
        connection.openNotification(id: 3, appID: "com.example.Chat")
        connection.connect()
        defer { connection.disconnect() }
        try await waitUntil { server.received.withLock { !$0.isEmpty } }
        #expect(!server.received.withLock { $0.contains(.openNotification(id: 3, appID: "com.example.Chat")) })
        connection.handle(.helloAck(HelloAck(serverID: UUID(), serverName: "Test",
            defaultEncoding: started(streamID: 1, windowID: 10).encoding, supportedCodecs: [.hevc], capabilities: [.notifications])))
        try await waitUntil { server.received.withLock { $0.contains(.openNotification(id: 3, appID: "com.example.Chat")) } }
    }

    @Test func aNotificationWaitsForTheIconOfItsApp() async throws {
        let server = try await TestServer(label: "test.notifications.icon")
        defer { server.stop() }
        let platform = FakePlatform()
        let connection = HostConnection(host: "127.0.0.1", port: server.port, pairingCode: "X", platform: platform,
            settings: ClientSettings(defaults: temporaryDefaults()), servers: SavedServerStore(defaults: temporaryDefaults()))
        connection.connect()
        defer { connection.disconnect() }
        try await waitUntil { server.received.withLock { !$0.isEmpty } }
        connection.handle(.helloAck(HelloAck(serverID: UUID(), serverName: "Test",
            defaultEncoding: started(streamID: 1, windowID: 10).encoding, supportedCodecs: [.hevc], capabilities: [.notifications])))
        connection.handle(.remoteNotification(notification))
        try await waitUntil { server.received.withLock { $0.contains(.requestAppIcon(bundleID: "com.example.Chat")) } }
        #expect(platform.notifications.isEmpty, "held back until the icon is here")
        let icon = Data([1, 2, 3])
        connection.handle(.appIcon(bundleID: "com.example.Chat", png: icon))
        #expect(platform.notifications == [notification])
        #expect(platform.notificationIcons == [icon])
        // The icon is known now: the next one goes at once, and the icon is not asked for again.
        connection.handle(.remoteNotification(RemoteNotification(id: 8, appID: "com.example.Chat", appName: "Chat", title: "Bob", body: "Yo")))
        #expect(platform.notifications.count == 2)
        #expect(platform.notificationIcons.last == icon)
        #expect(server.received.withLock { $0.filter { $0 == .requestAppIcon(bundleID: "com.example.Chat") }.count } == 1)
    }

    @Test func aNotificationGoesWithoutAnIconTheServerLacksOrDelays() async throws {
        let server = try await TestServer(label: "test.notifications.noicon")
        defer { server.stop() }
        let platform = FakePlatform()
        let connection = HostConnection(host: "127.0.0.1", port: server.port, pairingCode: "X", platform: platform,
            settings: ClientSettings(defaults: temporaryDefaults()), servers: SavedServerStore(defaults: temporaryDefaults()))
        connection.connect()
        defer { connection.disconnect() }
        try await waitUntil { server.received.withLock { !$0.isEmpty } }
        connection.handle(.helloAck(HelloAck(serverID: UUID(), serverName: "Test",
            defaultEncoding: started(streamID: 1, windowID: 10).encoding, supportedCodecs: [.hevc], capabilities: [.notifications])))
        connection.handle(.remoteNotification(notification))
        connection.handle(.appIcon(bundleID: "com.example.Chat", png: nil))
        #expect(platform.notifications == [notification])
        #expect(platform.notificationIcons == [nil])
        // No app ID, no icon to wait for.
        connection.handle(.remoteNotification(RemoteNotification(id: 9, appID: nil, appName: "Chat", title: "", body: "x")))
        #expect(platform.notifications.count == 2)
        // An icon that never comes does not hold the notification for good.
        connection.handle(.remoteNotification(RemoteNotification(id: 10, appID: "com.example.Slow", appName: "Slow", title: "", body: "y")))
        #expect(platform.notifications.count == 2)
        try await waitUntil { platform.notifications.count == 3 }
        #expect(platform.notificationIcons.last == .some(nil))
    }

    @Test func aClickConnectsTheSavedServerWhenNoConnectionIsLeft() async throws {
        let server = try await TestServer(label: "test.notifications.saved")
        defer { server.stop() }
        let defaults = temporaryDefaults()
        let saved = SavedServer(host: "127.0.0.1", port: server.port, name: "Test", serverID: UUID(), lastConnected: Date())
        defaults.set(try JSONEncoder().encode([saved]), forKey: "savedServers")
        let servers = SavedServerStore(defaults: defaults)
        let manager = ConnectionManager(platform: FakePlatform(), settings: ClientSettings(defaults: temporaryDefaults()), servers: servers)
        defer { manager.connections.forEach { manager.remove($0) } }
        let hostKey = "127.0.0.1:\(server.port)"
        manager.openNotification(hostKey: hostKey, id: 4, appID: "com.example.Chat")
        let connection = try #require(manager.connection(hostKey: hostKey))
        try await waitUntil { server.received.withLock { !$0.isEmpty } }
        #expect(!server.received.withLock { $0.contains(.openNotification(id: 4, appID: "com.example.Chat")) })
        connection.handle(.helloAck(HelloAck(serverID: UUID(), serverName: "Test",
            defaultEncoding: started(streamID: 1, windowID: 10).encoding, supportedCodecs: [.hevc], capabilities: [.notifications])))
        try await waitUntil { server.received.withLock { $0.contains(.openNotification(id: 4, appID: "com.example.Chat")) } }
    }

    @Test func aClickForAForgottenServerConnectsNothing() {
        let manager = ConnectionManager(platform: FakePlatform(), settings: ClientSettings(defaults: temporaryDefaults()),
                                        servers: SavedServerStore(defaults: temporaryDefaults()))
        manager.openNotification(hostKey: "127.0.0.1:9", id: 1, appID: nil)
        #expect(manager.connections.isEmpty)
    }
}

@MainActor @Suite struct ThumbnailRequestOrderTests {
    private func window(_ id: UInt32, app: String, title: String) -> WindowInfo {
        WindowInfo(windowID: id, processID: 1, bundleID: nil, appName: app, title: title, frame: .zero)
    }

    private func requestedThumbnails(_ server: TestServer) -> [UInt32] {
        server.received.withLock { $0.compactMap { if case .requestThumbnail(let id, _) = $0 { id } else { nil } } }
    }

    @Test func picturesAreAskedForInTheOrderTheCardsAreShown() async throws {
        let server = try await TestServer(label: "test.thumbnails.order")
        defer { server.stop() }
        let settings = ClientSettings(defaults: temporaryDefaults())
        let connection = HostConnection(host: "127.0.0.1", port: server.port, pairingCode: "X", platform: FakePlatform(),
                                        settings: settings, servers: SavedServerStore(defaults: temporaryDefaults()))
        connection.connect()
        defer { connection.disconnect() }
        try await waitUntil { server.received.withLock { !$0.isEmpty } }
        // The server lists windows by app name: Mail (2), Notes (3), Zed (1).
        let list = [window(2, app: "Mail", title: "Zebra"), window(3, app: "Notes", title: "Beta"), window(1, app: "Zed", title: "Alpha")]
        settings.windowListSortOrder = .name
        connection.handle(.windowList(list))
        try await waitUntil { requestedThumbnails(server).count == 3 }
        #expect(requestedThumbnails(server) == [1, 3, 2], "by window name: Alpha, Beta, Zebra")
        settings.windowListSortOrder = .appName
        connection.handle(.windowList(list))
        try await waitUntil { requestedThumbnails(server).count == 6 }
        #expect(requestedThumbnails(server).suffix(3) == [2, 3, 1], "by app name: Mail, Notes, Zed")
        #expect(connection.sortedWindows(list).map(\.windowID) == [2, 3, 1])
    }
}

@MainActor @Suite struct AppIconCacheConnectionTests {
    private func temporaryRoot() -> URL {
        FileManager.default.temporaryDirectory.appending(path: "AppIconCacheConnectionTests-\(UUID().uuidString)", directoryHint: .isDirectory)
    }

    /// A valid PNG: the connection decodes what it shows.
    private func png(side: Int) throws -> Data {
        let image = try #require(CGContext(data: nil, width: side, height: side, bitsPerComponent: 8, bytesPerRow: side * 4,
                                           space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)?.makeImage())
        let data = NSMutableData()
        let destination = try #require(CGImageDestinationCreateWithData(data, "public.png" as CFString, 1, nil))
        CGImageDestinationAddImage(destination, image, nil)
        #expect(CGImageDestinationFinalize(destination))
        return data as Data
    }

    private func makeConnection(port: UInt16, platform: FakePlatform, cache: AppIconCache) -> HostConnection {
        HostConnection(host: "127.0.0.1", port: port, pairingCode: "X", platform: platform,
                       settings: ClientSettings(defaults: temporaryDefaults()), servers: SavedServerStore(defaults: temporaryDefaults()),
                       iconCache: cache)
    }

    private func hello() -> ControlMessage {
        .helloAck(HelloAck(serverID: UUID(), serverName: "Test", defaultEncoding: started(streamID: 1, windowID: 10).encoding,
                           supportedCodecs: [.hevc]))
    }

    private func requestedIcons(_ server: TestServer) -> [String] {
        server.received.withLock { $0.compactMap { if case .requestAppIcon(let id) = $0 { id } else { nil } } }
    }

    @Test func keptIconsAreShownBeforeTheServerAnswers() async throws {
        let root = temporaryRoot()
        defer { try? FileManager.default.removeItem(at: root) }
        let cache = AppIconCache(root: root)
        let icon = try png(side: 1)
        cache.store(icon, bundleID: "com.apple.Safari", hostKey: "127.0.0.1:4242")
        cache.store(try png(side: 2), bundleID: "com.apple.mail", hostKey: "other:1")
        await cache.flush()
        let platform = FakePlatform()
        let connection = makeConnection(port: 4242, platform: platform, cache: cache)
        try await waitUntil { connection.appIcons["com.apple.Safari"] != nil }
        #expect(platform.icons["127.0.0.1:4242 com.apple.Safari"] == icon, "the platform (Dock proxies) gets it too")
        #expect(connection.appIcons["com.apple.mail"] == nil, "another server's icons are not shown")
    }

    @Test func aChangedIconReplacesTheKeptOneAndIsKept() async throws {
        let root = temporaryRoot()
        defer { try? FileManager.default.removeItem(at: root) }
        let cache = AppIconCache(root: root)
        let (old, new) = (try png(side: 1), try png(side: 2))
        cache.store(old, bundleID: "app", hostKey: "127.0.0.1:4242")
        await cache.flush()
        let platform = FakePlatform()
        let connection = makeConnection(port: 4242, platform: platform, cache: cache)
        try await waitUntil { connection.appIcons["app"] != nil }
        connection.handle(.appIcon(bundleID: "app", png: new))
        #expect(connection.appIcons["app"]?.width == 2)
        #expect(platform.icons["127.0.0.1:4242 app"] == new)
        await cache.flush()
        #expect(await AppIconCache(root: root).load(hostKey: "127.0.0.1:4242").mapValues(\.png) == ["app": new])
    }

    @Test func theSameIconIsNeitherShownNorWrittenAgain() async throws {
        let root = temporaryRoot()
        defer { try? FileManager.default.removeItem(at: root) }
        let cache = AppIconCache(root: root)
        let icon = try png(side: 1)
        cache.store(icon, bundleID: "app", hostKey: "127.0.0.1:4242")
        await cache.flush()
        let platform = FakePlatform()
        let connection = makeConnection(port: 4242, platform: platform, cache: cache)
        try await waitUntil { connection.appIcons["app"] != nil }
        let filesBefore = (try FileManager.default.contentsOfDirectory(atPath: root.path)).filter { $0.hasSuffix(".png") }
        let shown = platform.iconReceivedCount
        connection.handle(.appIcon(bundleID: "app", png: icon))
        await cache.flush()
        #expect(platform.iconReceivedCount == shown)
        #expect((try FileManager.default.contentsOfDirectory(atPath: root.path)).filter { $0.hasSuffix(".png") } == filesBefore)
    }

    @Test func anIconTheServerNoLongerHasIsDropped() async throws {
        let root = temporaryRoot()
        defer { try? FileManager.default.removeItem(at: root) }
        let cache = AppIconCache(root: root)
        cache.store(try png(side: 1), bundleID: "app", hostKey: "127.0.0.1:4242")
        await cache.flush()
        let platform = FakePlatform()
        let connection = makeConnection(port: 4242, platform: platform, cache: cache)
        try await waitUntil { connection.appIcons["app"] != nil }
        connection.handle(.appIcon(bundleID: "app", png: nil))
        #expect(connection.appIcons["app"] == nil)
        #expect(platform.icons["127.0.0.1:4242 app"] == .some(nil))
        await cache.flush()
        #expect(await AppIconCache(root: root).load(hostKey: "127.0.0.1:4242").isEmpty)
    }

    @Test func aLateCopyDoesNotReplaceTheServersAnswer() async throws {
        let root = temporaryRoot()
        defer { try? FileManager.default.removeItem(at: root) }
        let cache = AppIconCache(root: root)
        cache.store(try png(side: 1), bundleID: "app", hostKey: "127.0.0.1:4242")
        await cache.flush()
        let platform = FakePlatform()
        let connection = makeConnection(port: 4242, platform: platform, cache: cache)
        // The answer comes before the main actor gets to the copy that is being read.
        let answer = try png(side: 3)
        connection.handle(.appIcon(bundleID: "app", png: answer))
        try await Task.sleep(for: .milliseconds(100))
        #expect(connection.appIcons["app"]?.width == 3)
        #expect(platform.icons["127.0.0.1:4242 app"] == answer)
    }

    /// A connected one, with the icons in `cache` already shown.
    private func connectedWithKeptIcons(_ server: TestServer, cache: AppIconCache, platform: FakePlatform = FakePlatform(),
                                        expecting kept: [String]) async throws -> HostConnection {
        let connection = makeConnection(port: server.port, platform: platform, cache: cache)
        connection.connect()
        try await waitUntil { kept.allSatisfy { connection.appIcons[$0] != nil } }
        try await waitUntil { server.received.withLock { !$0.isEmpty } }
        connection.handle(hello())
        return connection
    }

    private func windows(_ ids: [UInt32]) -> ControlMessage {
        .windowList(ids.map { WindowInfo(windowID: $0, processID: 1, bundleID: nil, appName: "App", title: "", frame: .zero) })
    }

    private func requestedThumbnails(_ server: TestServer) -> [UInt32] {
        server.received.withLock { $0.compactMap { if case .requestThumbnail(let id, _) = $0 { id } else { nil } } }
    }

    private func appsNamed(_ ids: [String]) -> ControlMessage {
        .appList(ids.map { LaunchableApp(bundleID: $0, name: $0, isRunning: false, isInDock: false) })
    }

    @Test func appsWithoutACopyAreAskedForAtOnceAndKeptOnesAfterTheWindows() async throws {
        let server = try await TestServer(label: "test.iconcache.order")
        defer { server.stop() }
        let root = temporaryRoot()
        defer { try? FileManager.default.removeItem(at: root) }
        let cache = AppIconCache(root: root)
        cache.store(try png(side: 1), bundleID: "b", hostKey: "127.0.0.1:\(server.port)")
        await cache.flush()
        let connection = try await connectedWithKeptIcons(server, cache: cache, expecting: ["b"])
        defer { connection.disconnect() }
        connection.handle(appsNamed(["a", "b", "c"]))
        try await waitUntil { requestedIcons(server).count == 2 }
        try await Task.sleep(for: .milliseconds(50))
        #expect(requestedIcons(server) == ["a", "c"], "new apps at once; the kept one is only checked again, later")
        // The windows come (none to show): the kept one is checked now.
        connection.handle(windows([]))
        try await waitUntil { requestedIcons(server) == ["a", "c", "b"] }
        // Once each, as before.
        connection.handle(appsNamed(["a", "b", "c"]))
        try await Task.sleep(for: .milliseconds(50))
        #expect(requestedIcons(server).count == 3)
    }

    @Test func keptIconsAreCheckedAfterTheThumbnailsAreHere() async throws {
        let server = try await TestServer(label: "test.iconcache.thumbnails")
        defer { server.stop() }
        let root = temporaryRoot()
        defer { try? FileManager.default.removeItem(at: root) }
        let cache = AppIconCache(root: root)
        cache.store(try png(side: 1), bundleID: "kept", hostKey: "127.0.0.1:\(server.port)")
        await cache.flush()
        let connection = try await connectedWithKeptIcons(server, cache: cache, expecting: ["kept"])
        defer { connection.disconnect() }
        connection.handle(appsNamed(["kept"]))
        connection.handle(windows([1, 2]))
        try await waitUntil { requestedThumbnails(server) == [1, 2] }
        try await Task.sleep(for: .milliseconds(50))
        #expect(requestedIcons(server).isEmpty, "the windows come first")
        connection.handle(.thumbnail(windowID: 1, jpeg: Data([1])))
        try await Task.sleep(for: .milliseconds(50))
        #expect(requestedIcons(server).isEmpty, "one thumbnail is still to come")
        connection.handle(.thumbnail(windowID: 2, jpeg: Data([1])))
        try await waitUntil { requestedIcons(server) == ["kept"] }
    }

    @Test func theAppListMayComeAfterTheThumbnails() async throws {
        let server = try await TestServer(label: "test.iconcache.listorder")
        defer { server.stop() }
        let root = temporaryRoot()
        defer { try? FileManager.default.removeItem(at: root) }
        let cache = AppIconCache(root: root)
        cache.store(try png(side: 1), bundleID: "kept", hostKey: "127.0.0.1:\(server.port)")
        await cache.flush()
        let connection = try await connectedWithKeptIcons(server, cache: cache, expecting: ["kept"])
        defer { connection.disconnect() }
        connection.handle(windows([1]))
        connection.handle(.thumbnail(windowID: 1, jpeg: Data([1])))
        connection.handle(appsNamed(["kept"]))
        try await waitUntil { requestedIcons(server) == ["kept"] }
    }

    @Test func aThumbnailThatNeverComesDoesNotHoldTheChecksBackForGood() async throws {
        let server = try await TestServer(label: "test.iconcache.fallback")
        defer { server.stop() }
        let root = temporaryRoot()
        defer { try? FileManager.default.removeItem(at: root) }
        let cache = AppIconCache(root: root)
        cache.store(try png(side: 1), bundleID: "kept", hostKey: "127.0.0.1:\(server.port)")
        await cache.flush()
        let connection = try await connectedWithKeptIcons(server, cache: cache, expecting: ["kept"])
        defer { connection.disconnect() }
        connection.iconCheckFallbackDelay = .milliseconds(100)
        connection.handle(windows([1]))
        connection.handle(appsNamed(["kept"]))
        try await Task.sleep(for: .milliseconds(40))
        #expect(requestedIcons(server).isEmpty)
        try await waitUntil { requestedIcons(server) == ["kept"] }
    }

    @Test func keptIconsAreCheckedAFewAtATime() async throws {
        let server = try await TestServer(label: "test.iconcache.throttle")
        defer { server.stop() }
        let root = temporaryRoot()
        defer { try? FileManager.default.removeItem(at: root) }
        let cache = AppIconCache(root: root)
        let icon = try png(side: 1)
        let ids = (0..<6).map { "kept\($0)" }
        for id in ids { cache.store(icon, bundleID: id, hostKey: "127.0.0.1:\(server.port)") }
        await cache.flush()
        let connection = try await connectedWithKeptIcons(server, cache: cache, expecting: ids)
        defer { connection.disconnect() }
        connection.handle(windows([]))
        connection.handle(appsNamed(ids))
        try await waitUntil { requestedIcons(server).count == HostConnection.maximumIconChecksInFlight }
        try await Task.sleep(for: .milliseconds(50))
        #expect(requestedIcons(server) == Array(ids.prefix(4)), "four on their way, the rest waits")
        connection.handle(.appIcon(bundleID: "kept0", png: icon))
        try await waitUntil { requestedIcons(server).count == 5 }
        connection.handle(.appIcon(bundleID: "kept1", png: icon))
        try await waitUntil { requestedIcons(server) == ids }
    }

    @Test func checksStartOverWhenTheConnectionEndsAndComesBack() async throws {
        let server = try await TestServer(label: "test.iconcache.reconnect")
        defer { server.stop() }
        let root = temporaryRoot()
        defer { try? FileManager.default.removeItem(at: root) }
        let cache = AppIconCache(root: root)
        cache.store(try png(side: 1), bundleID: "kept", hostKey: "127.0.0.1:\(server.port)")
        await cache.flush()
        let connection = try await connectedWithKeptIcons(server, cache: cache, expecting: ["kept"])
        defer { connection.disconnect() }
        connection.handle(appsNamed(["kept"]))
        connection.handle(MessageConnection.Event.closed(reason: "network lost"))
        connection.handle(hello())
        connection.handle(appsNamed(["kept"]))
        try await Task.sleep(for: .milliseconds(50))
        #expect(requestedIcons(server).isEmpty, "the windows of the new connection come first as well")
        connection.handle(windows([]))
        try await waitUntil { requestedIcons(server) == ["kept"] }
    }

    private func datedApp(_ id: String, modifiedAt: Int64?) -> LaunchableApp {
        LaunchableApp(bundleID: id, name: id, isRunning: false, isInDock: false, modifiedAt: modifiedAt)
    }

    @Test func anAppListedWithTheDateOfItsKeptIconIsNotAskedFor() async throws {
        let server = try await TestServer(label: "test.iconcache.date.same")
        defer { server.stop() }
        let root = temporaryRoot()
        defer { try? FileManager.default.removeItem(at: root) }
        let cache = AppIconCache(root: root)
        cache.store(try png(side: 1), bundleID: "kept", hostKey: "127.0.0.1:\(server.port)", modifiedAt: 100)
        await cache.flush()
        let connection = try await connectedWithKeptIcons(server, cache: cache, expecting: ["kept"])
        defer { connection.disconnect() }
        connection.iconCheckFallbackDelay = .milliseconds(50)
        connection.handle(.appList([datedApp("kept", modifiedAt: 100)]))
        connection.handle(windows([]))
        // Neither at once nor after the windows, nor when the fallback runs out.
        try await Task.sleep(for: .milliseconds(150))
        #expect(requestedIcons(server).isEmpty, "the copy is of this version of the app: nothing to ask")
    }

    @Test func anAppThatChangedSinceItsIconWasKeptIsAskedForAtOnce() async throws {
        let server = try await TestServer(label: "test.iconcache.date.changed")
        defer { server.stop() }
        let root = temporaryRoot()
        defer { try? FileManager.default.removeItem(at: root) }
        let hostKey = "127.0.0.1:\(server.port)"
        let cache = AppIconCache(root: root)
        cache.store(try png(side: 1), bundleID: "changed", hostKey: hostKey, modifiedAt: 100)
        cache.store(try png(side: 1), bundleID: "undated", hostKey: hostKey)
        await cache.flush()
        let connection = try await connectedWithKeptIcons(server, cache: cache, expecting: ["changed", "undated"])
        defer { connection.disconnect() }
        // The windows have not come: the apps whose icon is out of date are asked for at once all the same.
        connection.handle(.appList([datedApp("changed", modifiedAt: 200), datedApp("undated", modifiedAt: 200)]))
        try await waitUntil { requestedIcons(server) == ["changed", "undated"] }
        let new = try png(side: 3)
        connection.handle(.appIcon(bundleID: "changed", png: new))
        #expect(connection.appIcons["changed"]?.width == 3)
        await cache.flush()
        #expect(await AppIconCache(root: root).load(hostKey: hostKey)["changed"] == AppIconCache.Icon(png: new, modifiedAt: 200))
    }

    @Test func anUpdateThatKeptTheIconOnlyMovesTheDate() async throws {
        let server = try await TestServer(label: "test.iconcache.date.moved")
        defer { server.stop() }
        let root = temporaryRoot()
        defer { try? FileManager.default.removeItem(at: root) }
        let hostKey = "127.0.0.1:\(server.port)"
        let cache = AppIconCache(root: root)
        let icon = try png(side: 1)
        cache.store(icon, bundleID: "app", hostKey: hostKey, modifiedAt: 100)
        await cache.flush()
        let platform = FakePlatform()
        let connection = try await connectedWithKeptIcons(server, cache: cache, platform: platform, expecting: ["app"])
        defer { connection.disconnect() }
        connection.handle(.appList([datedApp("app", modifiedAt: 200)]))
        try await waitUntil { requestedIcons(server) == ["app"] }
        let shown = platform.iconReceivedCount
        connection.handle(.appIcon(bundleID: "app", png: icon))
        #expect(platform.iconReceivedCount == shown, "the icon is the same: nothing to show again")
        await cache.flush()
        #expect(await AppIconCache(root: root).load(hostKey: hostKey)["app"] == AppIconCache.Icon(png: icon, modifiedAt: 200))
    }

    @Test func anIconAskedForIsKeptWithTheDateOfTheList() async throws {
        let server = try await TestServer(label: "test.iconcache.date.new")
        defer { server.stop() }
        let root = temporaryRoot()
        defer { try? FileManager.default.removeItem(at: root) }
        let hostKey = "127.0.0.1:\(server.port)"
        let cache = AppIconCache(root: root)
        let connection = try await connectedWithKeptIcons(server, cache: cache, expecting: [])
        defer { connection.disconnect() }
        connection.handle(.appList([datedApp("new", modifiedAt: 300), datedApp("undated", modifiedAt: nil)]))
        try await waitUntil { requestedIcons(server) == ["new", "undated"] }
        connection.handle(.appIcon(bundleID: "new", png: try png(side: 1)))
        connection.handle(.appIcon(bundleID: "undated", png: try png(side: 2)))
        await cache.flush()
        let kept = await AppIconCache(root: root).load(hostKey: hostKey)
        #expect(kept["new"]?.modifiedAt == 300)
        #expect(kept["undated"]?.modifiedAt == nil)
    }

    @Test func aRequestLeftOpenWhenTheConnectionEndedIsAskedAgain() async throws {
        let server = try await TestServer(label: "test.iconcache.reask")
        defer { server.stop() }
        let root = temporaryRoot()
        defer { try? FileManager.default.removeItem(at: root) }
        let connection = makeConnection(port: server.port, platform: FakePlatform(), cache: AppIconCache(root: root))
        connection.connect()
        defer { connection.disconnect() }
        try await waitUntil { server.received.withLock { !$0.isEmpty } }
        connection.handle(hello())
        let apps = ["answered", "open"].map { LaunchableApp(bundleID: $0, name: $0, isRunning: false, isInDock: false) }
        connection.handle(.appList(apps))
        try await waitUntil { requestedIcons(server).count == 2 }
        connection.handle(.appIcon(bundleID: "answered", png: try png(side: 1)))
        // The connection drops before the server answers for "open".
        connection.handle(MessageConnection.Event.closed(reason: "network lost"))
        connection.handle(hello())
        connection.handle(.appList(apps))
        try await waitUntil { requestedIcons(server).count == 3 }
        #expect(requestedIcons(server) == ["answered", "open", "open"])
    }

    @Test func forgettingAServerDropsItsKeptIcons() async throws {
        let root = temporaryRoot()
        defer { try? FileManager.default.removeItem(at: root) }
        let cache = AppIconCache(root: root)
        cache.store(try png(side: 1), bundleID: "app", hostKey: "127.0.0.1:9")
        cache.store(try png(side: 1), bundleID: "app", hostKey: "127.0.0.1:10")
        await cache.flush()
        let manager = ConnectionManager(platform: FakePlatform(), settings: ClientSettings(defaults: temporaryDefaults()),
                                        servers: SavedServerStore(defaults: temporaryDefaults()), iconCache: cache)
        manager.forget(SavedServer(host: "127.0.0.1", port: 9, name: "Test", serverID: UUID(), lastConnected: Date()))
        await cache.flush()
        #expect(await cache.load(hostKey: "127.0.0.1:9").isEmpty)
        #expect(await cache.load(hostKey: "127.0.0.1:10").count == 1)
    }
}

@MainActor
@Suite struct RemoteMenuModelTests {
    private let file = RemoteMenuItem(index: 2, title: "File", children: [
        RemoteMenuItem(index: 0, title: "New", keyEquivalent: "N"),
        RemoteMenuItem(index: 1, title: "Open Recent", children: []),
        RemoteMenuItem(index: 2, title: "", isSeparator: true),
        RemoteMenuItem(index: 3, title: "Save As…", keyEquivalent: "S", keyModifiers: 1 | 2),
    ])

    @Test func refreshedItemsReplaceTheMenuAtTheirPath() {
        let model = RemoteMenuModel()
        var sent: [ControlMessage] = []
        let owner = NSObject()
        model.install([RemoteMenuItem(index: 1, title: "TextEdit", children: []), file], streamID: 4, owner: owner) { sent.append($0) }
        let recent = [MenuPathElement(index: 2, title: "File"), MenuPathElement(index: 1, title: "Open Recent")]
        var answered: [RemoteMenuItem]?
        model.refresh(recent) { answered = $0 }
        #expect(sent == [.refreshMenu(streamID: 4, path: recent)])
        let documents = [RemoteMenuItem(index: 0, title: "Notes.rtf"), RemoteMenuItem(index: 1, title: "Plan.rtf", isEnabled: false)]
        // Another stream's answer is ignored.
        model.update(streamID: 5, path: recent, items: [])
        #expect(model.items(at: recent).isEmpty)
        model.update(streamID: 4, path: recent, items: documents)
        #expect(model.items(at: recent) == documents)
        #expect(answered == documents)
        #expect(model.items(at: [MenuPathElement(index: 2, title: "File")]).count == 4)
        model.press(recent + [MenuPathElement(index: 0, title: "Notes.rtf")])
        #expect(sent.last == .pressMenuItem(streamID: 4, path: recent + [MenuPathElement(index: 0, title: "Notes.rtf")]))
    }

    @Test func menusAreLoadedOneAtATimeAndTheRemoteOneIsClosedAfterwards() {
        let model = RemoteMenuModel()
        model.opensOnDemand = true
        var sent: [ControlMessage] = []
        let edit = RemoteMenuItem(index: 3, title: "Edit", children: [])
        let view = RemoteMenuItem(index: 4, title: "View", children: [])
        model.install([RemoteMenuItem(index: 1, title: "App", children: []), file, edit, view], streamID: 4,
                      owner: NSObject()) { sent.append($0) }
        let filePath = [MenuPathElement(index: 2, title: "File")]
        let editPath = [MenuPathElement(index: 3, title: "Edit")]
        let viewPath = [MenuPathElement(index: 4, title: "View")]
        var completed: [String] = []
        model.load(filePath) { completed.append("File") }
        model.load(editPath) { completed.append("Edit") }
        model.load(viewPath) { completed.append("View") }
        // Only the first goes out; the one waiting is replaced by the newest and finishes at once.
        #expect(sent == [.refreshMenu(streamID: 4, path: filePath)])
        #expect(completed == ["Edit"])
        model.update(streamID: 4, path: filePath, items: model.items(at: filePath))
        #expect(completed == ["Edit", "File"])
        #expect(sent.last == .refreshMenu(streamID: 4, path: viewPath))
        // The remote menu stays open while another is waiting or running, and goes when the last answer is in.
        model.update(streamID: 4, path: viewPath, items: [RemoteMenuItem(index: 0, title: "Zoom")])
        #expect(completed == ["Edit", "File", "View"])
        #expect(sent.last == .refreshMenu(streamID: 4, path: []))
        // Loading goes on after that.
        model.load(editPath) { completed.append("Edit again") }
        #expect(sent.last == .refreshMenu(streamID: 4, path: editPath))
    }

    @Test func onlyTheOwnerRemovesItsMenus() {
        let model = RemoteMenuModel()
        let owner = NSObject()
        var changes = 0
        model.onMenusChanged = { changes += 1 }
        model.install([file], streamID: 1, owner: owner) { _ in }
        model.uninstall(owner: NSObject())
        #expect(model.menus == [file])
        model.uninstall(owner: owner)
        #expect(model.menus.isEmpty)
        #expect(changes == 2)
    }

    @Test func itemsAreFoundByTitleWhenTheirPositionChanged() {
        let model = RemoteMenuModel()
        model.install([file], streamID: 1, owner: NSObject()) { _ in }
        #expect(model.items(at: [MenuPathElement(index: 7, title: "File")]).count == 4)
        #expect(model.items(at: [MenuPathElement(index: 2, title: "Edit")]).isEmpty)
    }

    @Test func submenusNotReadYetAreListed() {
        let model = RemoteMenuModel()
        model.install([RemoteMenuItem(index: 1, title: "TextEdit", children: []), file], streamID: 1, owner: NSObject()) { _ in }
        #expect(model.unloadedSubmenuPaths() == [
            [MenuPathElement(index: 1, title: "TextEdit")],
            [MenuPathElement(index: 2, title: "File"), MenuPathElement(index: 1, title: "Open Recent")],
        ])
    }

    @Test func prefetchDiscoversLazyDescendantsWithoutLoopingOnEmptyMenus() {
        let model = RemoteMenuModel()
        let owner = NSObject()
        let root = RemoteMenuItem(index: 0, title: "File", children: [])
        var sent: [ControlMessage] = []
        model.install([root], streamID: 1, owner: owner) { sent.append($0) }
        let filePath = [MenuPathElement(index: 0, title: "File")]
        model.prefetchUnloadedSubmenus()
        model.prefetchUnloadedSubmenus()
        #expect(sent == [.refreshMenu(streamID: 1, path: filePath)])
        model.update(streamID: 1, path: filePath, items: [
            RemoteMenuItem(index: 0, title: "Recent", children: []),
            RemoteMenuItem(index: 1, title: "Disabled", isEnabled: false, children: [])])
        model.prefetchUnloadedSubmenus()
        let recentPath = filePath + [MenuPathElement(index: 0, title: "Recent")]
        #expect(sent.count == 2)
        #expect(sent.last == .refreshMenu(streamID: 1, path: recentPath))
        model.update(streamID: 1, path: recentPath, items: [])
        model.prefetchUnloadedSubmenus()
        #expect(sent.count == 2)
        model.install([root], streamID: 2, owner: owner) { sent.append($0) }
        model.prefetchUnloadedSubmenus()
        #expect(sent.last == .refreshMenu(streamID: 2, path: filePath))
    }

    @Test func onDemandMenusSkipPrefetchAndCloseOnce() {
        let model = RemoteMenuModel()
        model.opensOnDemand = true
        let owner = NSObject()
        let root = RemoteMenuItem(index: 0, title: "File", children: [])
        var sent: [ControlMessage] = []
        model.install([root], streamID: 7, owner: owner) { sent.append($0) }

        model.prefetchUnloadedSubmenus()
        model.closeOpened()
        model.refresh([])
        #expect(sent.isEmpty)

        let filePath = [MenuPathElement(index: 0, title: "File")]
        model.refresh(filePath)
        model.closeOpened()
        model.closeOpened()
        #expect(sent == [
            .refreshMenu(streamID: 7, path: filePath),
            .refreshMenu(streamID: 7, path: []),
        ])

        sent.removeAll()
        model.refresh(filePath)
        let savePath = filePath + [MenuPathElement(index: 1, title: "Save")]
        model.press(savePath)
        model.closeOpened()
        #expect(sent == [
            .refreshMenu(streamID: 7, path: filePath),
            .pressMenuItem(streamID: 7, path: savePath),
        ])

        sent.removeAll()
        model.refresh(filePath)
        model.uninstall(owner: owner)
        #expect(sent == [
            .refreshMenu(streamID: 7, path: filePath),
            .refreshMenu(streamID: 7, path: []),
        ])
    }

    @Test func shortcutsReadLikeMenus() {
        #expect(file.children?[0].shortcutDescription == "⌘N")
        #expect(file.children?[3].shortcutDescription == "⌥⇧⌘S")
        #expect(RemoteMenuItem(index: 0, title: "Ctrl", keyEquivalent: "a", keyModifiers: 4 | 8).shortcutDescription == "⌃A")
        #expect(RemoteMenuItem(index: 0, title: "Find Next", keyEquivalent: "\u{F706}", keyModifiers: 8).shortcutDescription == "F3")
        #expect(RemoteMenuItem(index: 0, title: "Find Previous", keyEquivalent: "\u{F706}", keyModifiers: 1 | 8).shortcutDescription == "⇧F3")
        #expect(RemoteMenuItem(index: 0, title: "Delete", keyEquivalent: "\u{F728}", keyModifiers: 8).shortcutDescription == "⌦")
        #expect(RemoteMenuItem(index: 0, title: "Next Tab", keyEquivalent: "\t", keyModifiers: 4 | 8).shortcutDescription == "⌃⇥")
        #expect(RemoteMenuItem(index: 0, title: "Complete", keyEquivalent: " ", keyModifiers: 4 | 8).shortcutDescription == "⌃Space")
        #expect(RemoteMenuItem(index: 0, title: "Zoom In", keyEquivalent: "+", keyModifiers: 0).shortcutDescription == "⌘+")
        #expect(RemoteMenuItem(index: 0, title: "Unknown PUA", keyEquivalent: "\u{F740}", keyModifiers: 8).shortcutDescription == nil)
        #expect(file.shortcutDescription == nil)
    }
}


@MainActor @Suite struct ReconnectLifecycleTests {
    @Test func disconnectClosesPendingReattachWindows() throws {
        let platform = FakePlatform()
        let connection = HostConnection(host: "localhost", port: 1, pairingCode: "X", platform: platform,
                                        settings: ClientSettings(defaults: temporaryDefaults()),
                                        servers: SavedServerStore(defaults: temporaryDefaults()))
        let instance = UUID()
        let ack = ControlMessage.helloAck(HelloAck(serverID: UUID(), serverName: "Test",
            defaultEncoding: started(streamID: 1, windowID: 10).encoding, supportedCodecs: [.hevc], serverInstanceID: instance))
        connection.handle(ack)
        connection.handle(.streamStarted(started(streamID: 1, windowID: 10)))
        let window = try #require(platform.windows.first)
        connection.handle(MessageConnection.Event.closed(reason: "network lost"))
        connection.handle(ack)
        connection.disconnect()
        connection.handle(MessageConnection.Event.closed(reason: nil))
        #expect(window.isClosed, "Disconnect must close a window waiting for streamStarted after reconnect")
    }

    /// G-90: Disconnect while the client waits to reconnect closes its windows and ends in `.closed` at once (the lost
    /// connection is closed already and says nothing more).
    @Test func disconnectWhileWaitingToReconnectClosesTheWindowsAtOnce() throws {
        let platform = FakePlatform()
        let connection = HostConnection(host: "localhost", port: 1, pairingCode: "X", platform: platform,
                                        settings: ClientSettings(defaults: temporaryDefaults()),
                                        servers: SavedServerStore(defaults: temporaryDefaults()))
        connection.handle(ControlMessage.helloAck(HelloAck(serverID: UUID(), serverName: "Test",
            defaultEncoding: started(streamID: 1, windowID: 10).encoding, supportedCodecs: [.hevc], serverInstanceID: UUID())))
        connection.handle(.streamStarted(started(streamID: 1, windowID: 10)))
        let window = try #require(platform.windows.first)
        connection.handle(MessageConnection.Event.closed(reason: "network lost"))
        guard case .reconnecting = connection.state else { Issue.record("not reconnecting: \(connection.state)"); return }
        #expect(!window.isClosed, "a lost connection keeps the window while it tries to come back")
        connection.disconnect()
        #expect(connection.state == .closed)
        #expect(window.isClosed)
    }

    /// The review 5e8901e..59d5f2d (codex R2): the mode ends while its window waits for the stream after a reconnect.
    @Test func endingTheControlsClosesAWindowThatWaitsForItsStream() throws {
        let platform = FakePlatform()
        let connection = HostConnection(host: "localhost", port: 1, pairingCode: "X", platform: platform,
                                        settings: ClientSettings(defaults: temporaryDefaults()),
                                        servers: SavedServerStore(defaults: temporaryDefaults()))
        let ack = ControlMessage.helloAck(HelloAck(serverID: UUID(), serverName: "Test",
            defaultEncoding: started(streamID: 1, windowID: 10).encoding, supportedCodecs: [.hevc], serverInstanceID: UUID(), supportsControlsOnly: true))
        connection.handle(ack)
        connection.startControlsOnly(showing: nil) {}
        connection.handle(.controlTarget(window: started(streamID: 1, windowID: 10).window))
        connection.handle(.windowList([started(streamID: 1, windowID: 10).window]))
        connection.handle(.streamStarted(started(streamID: 1, windowID: 10)))
        let window = try #require(platform.windows.first)
        connection.handle(MessageConnection.Event.closed(reason: "network lost"))
        connection.handle(ack)
        #expect(!window.isClosed)
        connection.endControlsOnly()
        #expect(window.isClosed)
    }

    /// The review 59d5f2d..1230eaa: the controls worked window 10, the connection came back, and its stream has not.
    private func controlsWaitingForWindow10() -> (HostConnection, FakePlatform, ControlMessage) {
        let platform = FakePlatform()
        let connection = HostConnection(host: "localhost", port: 1, pairingCode: "X", platform: platform,
                                        settings: ClientSettings(defaults: temporaryDefaults()),
                                        servers: SavedServerStore(defaults: temporaryDefaults()))
        let ack = ControlMessage.helloAck(HelloAck(serverID: UUID(), serverName: "Test",
            defaultEncoding: started(streamID: 1, windowID: 10).encoding, supportedCodecs: [.hevc], serverInstanceID: UUID(), supportsControlsOnly: true))
        connection.handle(ack)
        startControlsOn10(connection)
        connection.handle(.streamStarted(started(streamID: 5, windowID: 10)))
        connection.handle(MessageConnection.Event.closed(reason: "network lost"))
        connection.handle(ack)
        return (connection, platform, ack)
    }

    private func startControlsOn10(_ connection: HostConnection) {
        connection.startControlsOnly(showing: nil) {}
        connection.handle(.controlTarget(window: started(streamID: 1, windowID: 10).window))
        connection.handle(.windowList([started(streamID: 1, windowID: 10).window]))
    }

    /// Codex R1: a stream that was given up serves the controls that want the window again.
    @Test func theControlsStartedAgainTakeTheStreamThatWasOnItsWay() {
        let (connection, platform, _) = controlsWaitingForWindow10()
        connection.endControlsOnly()
        startControlsOn10(connection)
        connection.handle(.streamStarted(started(streamID: 1, windowID: 10)))
        #expect(connection.controls?.shown == 10)
        #expect(platform.windows.count == 2 && platform.windows[1].isClosed == false)
        connection.endControlsOnly()
        #expect(platform.windows[1].isClosed)

        // Or the mode ends once more before it comes: nobody wants it again.
        let (other, otherPlatform, _) = controlsWaitingForWindow10()
        other.endControlsOnly()
        startControlsOn10(other)
        other.endControlsOnly()
        other.handle(.streamStarted(started(streamID: 1, windowID: 10)))
        #expect(otherPlatform.windows.count == 1 && otherPlatform.windows[0].isClosed)
    }

    /// The review 1230eaa..ba6c972 (codex R1, antigravity R2): the mode starts while the user's own window waits for its stream.
    @Test func theControlsStartedWhileAWindowWaitsKnowIt() throws {
        for comesBack in [true, false] {
            let platform = FakePlatform()
            let connection = HostConnection(host: "localhost", port: 1, pairingCode: "X", platform: platform,
                                            settings: ClientSettings(defaults: temporaryDefaults()),
                                            servers: SavedServerStore(defaults: temporaryDefaults()))
            let ack = ControlMessage.helloAck(HelloAck(serverID: UUID(), serverName: "Test",
                defaultEncoding: started(streamID: 1, windowID: 10).encoding, supportedCodecs: [.hevc], serverInstanceID: UUID(), supportsControlsOnly: true))
            connection.handle(ack)
            connection.open(started(streamID: 1, windowID: 10).window)
            connection.handle(.streamStarted(started(streamID: 1, windowID: 10)))
            let window = try #require(platform.windows.first)
            connection.handle(MessageConnection.Event.closed(reason: "network lost"))
            connection.handle(ack)
            connection.startControlsOnly(showing: nil) {}
            let presentations = window.presentationCount
            connection.chooseControlled(.window(10))
            #expect(connection.controls?.shown == 10 && window.presentationCount == presentations + 1)
            if comesBack {
                connection.handle(.streamStarted(started(streamID: 1, windowID: 10)))
            } else {
                connection.handle(.error(message: "gone", windowID: 10))
                #expect(window.isClosed && connection.controls?.shown == nil)
            }
            // Another window, then the first again: it can be chosen either way.
            connection.chooseControlled(.window(11))
            connection.handle(.streamStarted(started(streamID: 2, windowID: 11)))
            #expect(connection.controls?.shown == 11)
            connection.chooseControlled(.window(10))
            if !comesBack { connection.handle(.streamStarted(started(streamID: 3, windowID: 10))) }
            #expect(connection.controls?.shown == 10)
            // The user's own window stays after the mode; one opened for it goes.
            connection.endControlsOnly()
            #expect(connection.openWindowIDs == (comesBack ? [10] : []))
        }
    }

    /// Codex R4: the server started the window's dialog before it heard that the window is closed.
    @Test func aDialogThatComesAfterItsWindowWasClosedIsClosed() throws {
        let (connection, platform, ack) = controlsWaitingForWindow10()
        connection.endControlsOnly()
        connection.handle(.streamStarted(started(streamID: 1, windowID: 10)))
        connection.handle(.streamStarted(started(streamID: 2, windowID: 20, parent: 1)))
        connection.handle(.streamStarted(started(streamID: 3, windowID: 21, parent: 2)))
        #expect(platform.windows.count == 1)
        // The same for a window the user closed.
        connection.handle(.streamStarted(started(streamID: 4, windowID: 10)))
        try #require(platform.windows.last).close()
        connection.handle(.streamStarted(started(streamID: 5, windowID: 20, parent: 4)))
        #expect(platform.windows.count == 2)
        // The next connection numbers its streams anew, also after a window closed while there was none.
        connection.handle(.streamStarted(started(streamID: 6, windowID: 10)))
        connection.handle(.streamStarted(started(streamID: 7, windowID: 12)))
        connection.handle(MessageConnection.Event.closed(reason: "network lost"))
        try #require(platform.windows.last).close()
        connection.handle(ack)
        connection.handle(.streamStarted(started(streamID: 7, windowID: 10)))
        connection.handle(.streamStarted(started(streamID: 8, windowID: 20, parent: 7)))
        #expect(platform.windows.count == 5 && platform.windows.last?.windowID == 20)
    }

    /// Codex R5: the window's wait is over, and its stream comes after the mode ended.
    @Test func aStreamLaterThanTheWaitDoesNotComeUpAfterTheControls() async throws {
        let cases = [true, false].flatMap { endsFirst in [true, false].map { (endsFirst, $0) } }
        let all = cases.map { _ in controlsWaitingForWindow10() }
        for ((endsFirst, _), (connection, _, _)) in zip(cases, all) where endsFirst { connection.endControlsOnly() }
        try await Task.sleep(for: .seconds(5.5))
        for ((endsFirst, asksAgain), (connection, platform, _)) in zip(cases, all) {
            #expect(platform.windows[0].isClosed)
            if !endsFirst { connection.endControlsOnly() }
            if asksAgain { connection.open(started(streamID: 1, windowID: 10).window) }
            connection.handle(.streamStarted(started(streamID: 1, windowID: 10)))
            #expect(platform.windows.count == (asksAgain ? 2 : 1), "ends first: \(endsFirst)")
        }
    }

    /// Antigravity R2: the server says that a window does not come back after the reconnect.
    @Test func aWindowTheServerCannotOpenAgainClosesAtOnce() throws {
        let (connection, platform, ack) = controlsWaitingForWindow10()
        connection.handle(.error(message: "gone", windowID: 10))
        #expect(platform.windows[0].isClosed && connection.controls?.shown == nil)
        connection.endControlsOnly()
        connection.open(started(streamID: 1, windowID: 10).window)
        connection.handle(.streamStarted(started(streamID: 1, windowID: 10)))
        let window = try #require(platform.windows.last)
        #expect(platform.windows.count == 2)
        // Asked for by the user while it waits: the same window. Closed here meanwhile: the next connection does not bring it.
        connection.handle(MessageConnection.Event.closed(reason: "network lost"))
        connection.handle(ack)
        let presentations = window.presentationCount
        connection.open(started(streamID: 1, windowID: 10).window)
        #expect(window.presentationCount == presentations + 1)
        window.close()
        connection.handle(.streamStarted(started(streamID: 1, windowID: 10)))
        #expect(platform.windows.count == 2 && connection.openWindowIDs.isEmpty)
    }

    /// Antigravity R3: the list has the window a native tab brought up, and knows that it is open here.
    @Test func aNativeTabTakesThePlaceOfItsWindowInTheList() {
        let (connection, platform, _) = controlsWaitingForWindow10()
        connection.handle(.streamStarted(started(streamID: 1, windowID: 10)))
        var front = started(streamID: 1, windowID: 10).window
        front.isFrontmost = true
        connection.handle(.windowList([front, started(streamID: 1, windowID: 20).window]))
        connection.handle(.windowChanged(WindowChanged(streamID: 1, window: started(streamID: 1, windowID: 12).window, isMinimized: false)))
        #expect(connection.windows.map(\.windowID) == [12, 20] && connection.windows[0].isFrontmost == true)
        #expect(platform.windows.count == 1 && connection.openWindowIDs == [12])
    }

    @Test func anEmptyWindowListIsNotNoWindowsUntilTheListHasCome() {
        let connection = HostConnection(host: "localhost", port: 1, pairingCode: "X", platform: FakePlatform(),
                                        settings: ClientSettings(defaults: temporaryDefaults()),
                                        servers: SavedServerStore(defaults: temporaryDefaults()))
        #expect(!connection.isLoadingWindows, "not connected yet: that is the connecting state")
        connection.handle(.helloAck(HelloAck(serverID: UUID(), serverName: "Test",
            defaultEncoding: started(streamID: 1, windowID: 10).encoding, supportedCodecs: [.hevc])))
        #expect(connection.isLoadingWindows, "connected, the server is still making the list")
        connection.handle(.windowList([]))
        #expect(connection.hasWindowList && !connection.isLoadingWindows, "an empty list that has come is no windows")
        // A connection that ended and came back waits for its list again.
        connection.handle(MessageConnection.Event.closed(reason: "network lost"))
        connection.handle(.helloAck(HelloAck(serverID: UUID(), serverName: "Test",
            defaultEncoding: started(streamID: 1, windowID: 10).encoding, supportedCodecs: [.hevc])))
        #expect(connection.isLoadingWindows)
        // An error is the answer: nothing more to wait for.
        connection.handle(.error(message: "no list"))
        #expect(!connection.isLoadingWindows)
    }

    @Test func secondReconnectRepeatsPendingOpenRequests() async throws {
        let listener = try NWListener(using: .deskMelt, on: .any)
        let peers = Mutex<[MessageConnection]>([])
        let messages = Mutex<[ControlMessage]>([])
        listener.newConnectionHandler = { incoming in
            let peer = MessageConnection(connection: incoming)
            peers.withLock { $0.append(peer) }
            peer.start { event in
                if case .message(.control(let message)) = event { messages.withLock { $0.append(message) } }
            }
        }
        let port = try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<UInt16, Error>) in
            listener.stateUpdateHandler = { state in
                switch state {
                case .ready: continuation.resume(returning: listener.port!.rawValue)
                case .failed(let error): continuation.resume(throwing: error)
                default: break
                }
            }
            listener.start(queue: DispatchQueue(label: "review.listener"))
        }
        defer { listener.cancel(); peers.withLock { $0.forEach { $0.cancel() } } }
        let connection = HostConnection(host: "127.0.0.1", port: port, pairingCode: "X", platform: FakePlatform(),
                                        settings: ClientSettings(defaults: temporaryDefaults()),
                                        servers: SavedServerStore(defaults: temporaryDefaults()))
        connection.connect()
        defer { connection.disconnect() }
        try await waitUntil { messages.withLock { !$0.isEmpty } }
        let instance = UUID()
        let ack = ControlMessage.helloAck(HelloAck(serverID: UUID(), serverName: "Test",
            defaultEncoding: started(streamID: 1, windowID: 10).encoding, supportedCodecs: [.hevc], serverInstanceID: instance))
        connection.handle(ack)
        connection.handle(.streamStarted(started(streamID: 1, windowID: 10)))
        connection.handle(MessageConnection.Event.closed(reason: "first loss"))
        connection.handle(ack)
        try await waitUntil { messages.withLock { $0.contains { if case .openStream = $0 { true } else { false } } } }
        messages.withLock { $0.removeAll() }
        connection.handle(MessageConnection.Event.closed(reason: "lost before streamStarted"))
        connection.handle(ack)
        try await Task.sleep(for: .milliseconds(100))
        #expect(messages.withLock { $0.contains { if case .openStream = $0 { true } else { false } } },
                "Second reconnect must request the window that is still waiting for streamStarted")
    }

    /// The 5 s timer of the first reconnect must not close what the second one is still waiting for.
    @Test func timerOfAnEarlierReconnectDoesNotCloseTheWindow() async throws {
        let platform = FakePlatform()
        let connection = HostConnection(host: "localhost", port: 1, pairingCode: "X", platform: platform,
                                        settings: ClientSettings(defaults: temporaryDefaults()),
                                        servers: SavedServerStore(defaults: temporaryDefaults()))
        let ack = ControlMessage.helloAck(HelloAck(serverID: UUID(), serverName: "Test",
            defaultEncoding: started(streamID: 1, windowID: 10).encoding, supportedCodecs: [.hevc], serverInstanceID: UUID()))
        connection.handle(ack)
        connection.handle(.streamStarted(started(streamID: 1, windowID: 10)))
        let window = try #require(platform.windows.first)
        connection.handle(MessageConnection.Event.closed(reason: "first loss"))
        connection.handle(ack)
        try await Task.sleep(for: .seconds(3))
        connection.handle(MessageConnection.Event.closed(reason: "second loss"))
        connection.handle(ack)
        // Past the first reconnect's timer (5 s after it) but not the second's, while still waiting for the stream.
        try await Task.sleep(for: .seconds(3))
        #expect(!window.isClosed)
        connection.disconnect()
    }
}

@MainActor @Suite struct StreamAddressedMessageTests {
    @Test func oldStreamIsNotAddressedBeforeTheNewConnectionIsAnswered() async throws {
        let listener = try NWListener(using: .deskMelt, on: .any)
        let peers = Mutex<[MessageConnection]>([])
        let received = Mutex<[(Int, ControlMessage)]>([])
        listener.newConnectionHandler = { incoming in
            let peer = MessageConnection(connection: incoming)
            let index = peers.withLock { list in let index = list.count; list.append(peer); return index }
            peer.start { event in
                if case .message(.control(let message)) = event { received.withLock { $0.append((index, message)) } }
            }
        }
        let port = try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<UInt16, Error>) in
            listener.stateUpdateHandler = { state in
                switch state {
                case .ready: continuation.resume(returning: listener.port!.rawValue)
                case .failed(let error): continuation.resume(throwing: error)
                default: break
                }
            }
            listener.start(queue: DispatchQueue(label: "test.reconnect.resize"))
        }
        defer { listener.cancel(); peers.withLock { $0.forEach { $0.cancel() } } }
        let platform = FakePlatform()
        let connection = HostConnection(host: "127.0.0.1", port: port, pairingCode: "X", platform: platform,
            settings: ClientSettings(defaults: temporaryDefaults()), servers: SavedServerStore(defaults: temporaryDefaults()))
        connection.connect()
        defer { connection.disconnect() }
        try await waitUntil { received.withLock { !$0.isEmpty } }
        connection.handle(.helloAck(HelloAck(serverID: UUID(), serverName: "Test",
            defaultEncoding: started(streamID: 7, windowID: 10).encoding, supportedCodecs: [.hevc], serverInstanceID: UUID())))
        connection.handle(.streamStarted(started(streamID: 7, windowID: 10)))
        let window = try #require(platform.windows.first)
        peers.withLock { $0.first }?.cancel()
        try await waitUntil { received.withLock { $0.contains { index, message in
            if case .hello = message { return index == 1 }; return false
        } } }
        // Connection 2 has sent hello, but its server has not answered helloAck: the iPad can rotate meanwhile.
        window.onResize?(CGSize(width: 820, height: 1077))
        try await Task.sleep(for: .milliseconds(100))
        let sentOldID = received.withLock { $0.contains { index, message in
            if case .resizeWindow(let id, _) = message { return index == 1 && id == 7 }; return false
        } }
        #expect(!sentOldID, "A resize from a reconnecting surface must not address an old stream on the new connection")
    }
}

@MainActor @Suite struct KeyReleaseOnStreamEndTests {
    @Test func aKeyReleaseOnStreamEndedStillReachesTheServer() async throws {
        let listener = try NWListener(using: .deskMelt, on: .any)
        let peers = Mutex<[MessageConnection]>([])
        let messages = Mutex<[ControlMessage]>([])
        listener.newConnectionHandler = { incoming in
            let peer = MessageConnection(connection: incoming)
            peers.withLock { $0.append(peer) }
            peer.start { event in
                if case .message(.control(let message)) = event { messages.withLock { $0.append(message) } }
            }
        }
        let port = try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<UInt16, Error>) in
            listener.stateUpdateHandler = { state in
                switch state {
                case .ready: continuation.resume(returning: listener.port!.rawValue)
                case .failed(let error): continuation.resume(throwing: error)
                default: break
                }
            }
            listener.start(queue: DispatchQueue(label: "test.release.streamended"))
        }
        defer { listener.cancel(); peers.withLock { $0.forEach { $0.cancel() } } }
        let platform = FakePlatform()
        let connection = HostConnection(host: "127.0.0.1", port: port, pairingCode: "X", platform: platform,
            settings: ClientSettings(defaults: temporaryDefaults()), servers: SavedServerStore(defaults: temporaryDefaults()))
        connection.connect()
        defer { connection.disconnect() }
        try await waitUntil { messages.withLock { !$0.isEmpty } }
        connection.handle(.helloAck(HelloAck(serverID: UUID(), serverName: "Test",
            defaultEncoding: started(streamID: 7, windowID: 10).encoding, supportedCodecs: [.hevc], serverInstanceID: UUID())))
        connection.handle(.streamStarted(started(streamID: 7, windowID: 10)))
        let window = try #require(platform.windows.first)
        let down = ControlMessage.input(streamID: 7, event: .key(keyCode: 0, isDown: true, isRepeat: false, modifiers: 0))
        let up = ControlMessage.input(streamID: 7, event: .key(keyCode: 0, isDown: false, isRepeat: false, modifiers: 0))
        window.onInput?(.key(keyCode: 0, isDown: true, isRepeat: false, modifiers: 0))
        try await waitUntil { messages.withLock { $0.contains(down) } }
        let didClose = window.onClose
        // Models RemoteWindowController.windowWillClose: detach the keyboard, then call onClose.
        window.onClose = {
            window.onInput?(.key(keyCode: 0, isDown: false, isRepeat: false, modifiers: 0))
            didClose?()
        }
        defer { window.onClose = nil }
        connection.handle(.streamEnded(streamID: 7, reason: "closed"))
        try await Task.sleep(for: .milliseconds(100))
        #expect(messages.withLock { $0.contains(up) }, "A key held in a window that closes must be let go of on the server")
    }
}

@MainActor @Suite struct StreamIDReuseTests {
    @Test func aWaitingWindowCannotSendToAnotherWindowsReusedStreamID() async throws {
        let listener = try NWListener(using: .deskMelt, on: .any)
        let peers = Mutex<[MessageConnection]>([])
        let received = Mutex<[(Int, ControlMessage)]>([])
        listener.newConnectionHandler = { incoming in
            let peer = MessageConnection(connection: incoming)
            let index = peers.withLock { list in let index = list.count; list.append(peer); return index }
            peer.start { event in
                if case .message(.control(let message)) = event { received.withLock { $0.append((index, message)) } }
            }
        }
        let port = try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<UInt16, Error>) in
            listener.stateUpdateHandler = { state in
                switch state {
                case .ready: continuation.resume(returning: listener.port!.rawValue)
                case .failed(let error): continuation.resume(throwing: error)
                default: break
                }
            }
            listener.start(queue: DispatchQueue(label: "test.streamid.reuse"))
        }
        defer { listener.cancel(); peers.withLock { $0.forEach { $0.cancel() } } }
        let platform = FakePlatform()
        let connection = HostConnection(host: "127.0.0.1", port: port, pairingCode: "X", platform: platform,
            settings: ClientSettings(defaults: temporaryDefaults()), servers: SavedServerStore(defaults: temporaryDefaults()))
        connection.connect()
        defer { connection.disconnect() }
        try await waitUntil { received.withLock { !$0.isEmpty } }
        let ack = ControlMessage.helloAck(HelloAck(serverID: UUID(), serverName: "Test",
            defaultEncoding: started(streamID: 1, windowID: 10).encoding, supportedCodecs: [.hevc], serverInstanceID: UUID()))
        connection.handle(ack)
        connection.handle(.streamStarted(started(streamID: 1, windowID: 10)))
        connection.handle(.streamStarted(started(streamID: 2, windowID: 11)))
        let firstWindow = try #require(platform.windows.first)
        // Both would have the focus again after the reconnect; the first one's app is in the background.
        platform.windows.forEach { $0.isKey = true }
        firstWindow.isHeldBack = true
        peers.withLock { $0.first }?.cancel()
        try await waitUntil { received.withLock { $0.contains { index, message in
            if case .hello = message { return index == 1 }; return false
        } } }
        connection.handle(ack)
        // The second window returns first; the new connection assigns it ID 1. Window 10 is still reconnecting.
        connection.handle(.streamStarted(started(streamID: 1, windowID: 11)))
        firstWindow.onInput?(.key(keyCode: 0, isDown: true, isRepeat: false, modifiers: 0))
        firstWindow.onResize?(CGSize(width: 900, height: 600))
        try await Task.sleep(for: .milliseconds(100))
        let sentToOtherWindow = received.withLock { list in list.contains { index, message in
            guard index == 1 else { return false }
            switch message {
            case .input(let id, .key(_, true, _, _)), .resizeWindow(let id, _): return id == 1
            default: return false
            }
        } }
        #expect(!sentToOtherWindow, "Old window 10 must not address the current stream 1, which belongs to window 11")
        // Once the original window returns, input must resume on its newly assigned stream.
        connection.handle(.streamStarted(started(streamID: 3, windowID: 10)))
        firstWindow.onResize?(CGSize(width: 901, height: 601))
        try await waitUntil { received.withLock { $0.contains { index, message in
            if case .resizeWindow(let id, let size) = message {
                return index == 1 && id == 3 && size == CGSize(width: 901, height: 601)
            }
            return false
        } } }
        let focused = received.withLock { list in list.compactMap { index, message -> UInt32? in
            if index == 1, case .focusWindow(let id) = message { id } else { nil }
        } }
        #expect(focused == [1], "Window 11 comes to the front again, window 10 does not")
    }

    @Test func closingAWaitingWindowDoesNotEndAnotherWindowsStream() async throws {
        let listener = try NWListener(using: .deskMelt, on: .any)
        let peers = Mutex<[MessageConnection]>([])
        let received = Mutex<[(Int, ControlMessage)]>([])
        listener.newConnectionHandler = { incoming in
            let peer = MessageConnection(connection: incoming)
            let index = peers.withLock { list in let index = list.count; list.append(peer); return index }
            peer.start { event in
                if case .message(.control(let message)) = event { received.withLock { $0.append((index, message)) } }
            }
        }
        let port = try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<UInt16, Error>) in
            listener.stateUpdateHandler = { state in
                switch state {
                case .ready: continuation.resume(returning: listener.port!.rawValue)
                case .failed(let error): continuation.resume(throwing: error)
                default: break
                }
            }
            listener.start(queue: DispatchQueue(label: "test.streamid.reuse.close"))
        }
        defer { listener.cancel(); peers.withLock { $0.forEach { $0.cancel() } } }
        let platform = FakePlatform()
        let connection = HostConnection(host: "127.0.0.1", port: port, pairingCode: "X", platform: platform,
            settings: ClientSettings(defaults: temporaryDefaults()), servers: SavedServerStore(defaults: temporaryDefaults()))
        connection.connect()
        defer { connection.disconnect() }
        try await waitUntil { received.withLock { !$0.isEmpty } }
        let ack = ControlMessage.helloAck(HelloAck(serverID: UUID(), serverName: "Test",
            defaultEncoding: started(streamID: 1, windowID: 10).encoding, supportedCodecs: [.hevc], serverInstanceID: UUID()))
        connection.handle(ack)
        connection.handle(.streamStarted(started(streamID: 1, windowID: 10)))
        connection.handle(.streamStarted(started(streamID: 2, windowID: 11)))
        let firstWindow = try #require(platform.windows.first)
        let secondWindow = try #require(platform.windows.last)
        peers.withLock { $0.first }?.cancel()
        try await waitUntil { received.withLock { $0.contains { index, message in
            if case .hello = message { return index == 1 }; return false
        } } }
        connection.handle(ack)
        connection.handle(.streamStarted(started(streamID: 1, windowID: 11)))
        // The user closes window 10 while it waits; stream 1 now belongs to window 11.
        firstWindow.onClose?()
        try await Task.sleep(for: .milliseconds(100))
        #expect(!received.withLock { list in list.contains { index, message in
            if case .closeStream(let id) = message { return index == 1 && id == 1 }; return false
        } }, "Closing window 10 must not close window 11's stream")
        // Window 11 still sends on its stream.
        secondWindow.onResize?(CGSize(width: 900, height: 600))
        try await waitUntil { received.withLock { $0.contains { index, message in
            if case .resizeWindow(let id, _) = message { return index == 1 && id == 1 }; return false
        } } }
    }
}

@MainActor @Suite struct WindowListHistoryLifecycleTests {
    @Test func explicitPresentationOnlyAndReconnectKeepsHistory() throws {
        let defaults = temporaryDefaults(), settings = ClientSettings(defaults: defaults), platform = FakePlatform()
        let connection = HostConnection(host: "history", port: 1, pairingCode: "X", platform: platform,
                                        settings: settings, servers: SavedServerStore(defaults: temporaryDefaults()))
        let instance = UUID()
        let ack = ControlMessage.helloAck(HelloAck(serverID: UUID(), serverName: "Test",
            defaultEncoding: started(streamID: 1, windowID: 10).encoding, supportedCodecs: [.hevc], serverInstanceID: instance))
        connection.handle(ack)
        let first = started(streamID: 1, windowID: 10), second = started(streamID: 2, windowID: 20)
        connection.handle(.windowList([first.window, second.window]))
        connection.open(first.window)
        connection.open(first.window)
        #expect(settings.windowListHistory.entries.isEmpty)
        connection.handle(.streamStarted(first))
        #expect(settings.windowListHistory.entries.map(\.windowID) == [10])
        connection.open(second.window)
        connection.handle(.error(message: "failed"))
        #expect(settings.windowListHistory.entries.map(\.windowID) == [10])
        connection.open(second.window)
        connection.handle(.streamStarted(second))
        platform.windows.first?.onFocus?()
        connection.handle(.streamStarted(started(streamID: 3, windowID: 30, parent: 1)))
        #expect(settings.windowListHistory.entries.map(\.windowID) == [20, 10])
        connection.open(first.window)
        #expect(settings.windowListHistory.entries.map(\.windowID) == [10, 20])
        settings.windowListSortOrder = .lastOpened
        #expect(connection.sortedWindows(connection.windows).map(\.windowID) == [10, 20])
        connection.handle(MessageConnection.Event.closed(reason: "network lost"))
        connection.handle(ack)
        connection.handle(.streamStarted(started(streamID: 5, windowID: 10)))
        connection.handle(.streamStarted(started(streamID: 6, windowID: 20)))
        #expect(settings.windowListHistory.entries.map(\.windowID) == [10, 20])
        connection.open(second.window)
        #expect(settings.windowListHistory.entries.map(\.windowID) == [20, 10])
        #expect(WindowListHistoryStore(defaults: defaults).entries.map(\.windowID) == [20, 10])
        // An explicit selection while automatic reattachment is still pending is a user action.
        connection.handle(MessageConnection.Event.closed(reason: "network lost again"))
        connection.handle(ack)
        connection.open(first.window)
        connection.handle(.streamStarted(started(streamID: 7, windowID: 10)))
        #expect(settings.windowListHistory.entries.map(\.windowID) == [10, 20])
        connection.disconnect()
    }

    @Test func forgettingServerRemovesOnlyItsHistory() {
        let settings = ClientSettings(defaults: temporaryDefaults())
        let manager = ConnectionManager(platform: FakePlatform(), settings: settings,
                                        servers: SavedServerStore(defaults: temporaryDefaults()))
        let info = started(streamID: 1, windowID: 10).window
        settings.windowListHistory.record(info, hostKey: "one:1", instanceID: UUID())
        settings.windowListHistory.record(info, hostKey: "two:1", instanceID: UUID())
        manager.forget(SavedServer(host: "one", port: 1, name: nil, serverID: nil, lastConnected: Date()))
        #expect(settings.windowListHistory.entries.map(\.hostKey) == ["two:1"])
    }
}

@MainActor
struct SavedAppLaunchTests {
    private func connection() -> HostConnection {
        HostConnection(host: "127.0.0.1", port: 1, pairingCode: "X", platform: FakePlatform(),
                       settings: ClientSettings(defaults: temporaryDefaults()), servers: SavedServerStore(defaults: temporaryDefaults()))
    }

    private func acknowledge(_ connection: HostConnection, capabilities: [ServerCapability]? = nil) {
        connection.handle(.helloAck(HelloAck(serverID: UUID(), serverName: "Test",
                                             defaultEncoding: started(streamID: 1, windowID: 42).encoding,
                                             supportedCodecs: [.hevc], capabilities: capabilities)))
    }

    @Test func pendingLaunchIsDiscardedOnDisconnectOrTransportFailure() {
        for explicitly in [false, true] {
            let c = connection()
            c.requestLaunch(bundleID: "app.note")
            if explicitly { c.disconnect() } else { c.handle(.closed(reason: "offline")) }
            acknowledge(c)
            #expect(c.launchingApps.isEmpty)
        }
    }

    @Test func unsupportedLaunchAndInFlightTransportFailureDoNotReplay() {
        let unsupported = connection()
        unsupported.requestLaunch(bundleID: "app.note")
        acknowledge(unsupported, capabilities: [])
        #expect(unsupported.launchingApps.isEmpty)
        #expect(unsupported.lastError == "This server does not support opening apps.")
        let c = connection()
        c.requestLaunch(bundleID: "app.note")
        acknowledge(c)
        #expect(c.launchingApps == ["app.note"])
        c.handle(.closed(reason: "offline"))
        acknowledge(c)
        #expect(c.launchingApps.isEmpty)
        c.disconnect()
    }

    @Test func managerRejectsUnknownAndForgottenTargetsWithoutConnecting() throws {
        let defaults = temporaryDefaults()
        let launchers = AppLaunchStore(defaults: defaults)
        let manager = ConnectionManager(platform: FakePlatform(), settings: ClientSettings(defaults: defaults),
                                        servers: SavedServerStore(defaults: defaults), launchers: launchers)
        manager.launchSavedApp(key: UUID())
        #expect(manager.launchError != nil)
        let request = manager.launchRequestID
        let target = try #require(launchers.register(serverID: "forgotten:1", bundleID: "app.note", name: "Notes"))
        manager.launchSavedApp(key: target.id)
        #expect(manager.launchRequestID != request)
        #expect(manager.launchServerID == "forgotten:1")
        #expect(manager.launchError != nil)
        #expect(manager.connections.isEmpty)
    }
}

@MainActor
struct SilenceReconnectTests {
    @Test func reconnectsWhenServerGoesSilentAndStaysConnectedWithPongs() async throws {
        let listener = try NWListener(using: .deskMelt, on: .any)
        let peers = Mutex<[MessageConnection]>([])
        let replyWithPong = Mutex(false)
        let serverID = UUID()
        let instanceID = UUID()
        let ack = ControlMessage.helloAck(HelloAck(
            serverID: serverID,
            serverName: "Test",
            defaultEncoding: EncodingProfile(codec: .hevc, lowLatency: true, scale: .native, maxFrameRate: 60),
            supportedCodecs: [.hevc],
            serverInstanceID: instanceID
        ))
        listener.newConnectionHandler = { incoming in
            let peer = MessageConnection(connection: incoming)
            peers.withLock { $0.append(peer) }
            peer.start { event in
                guard case .message(.control(let message)) = event else { return }
                switch message {
                case .hello:
                    peer.send(.control(ack))
                case .ping(let clientTime):
                    if replyWithPong.withLock({ $0 }) {
                        peer.send(.control(.pong(clientTime: clientTime, serverTime: HostClock.now())))
                    }
                default:
                    break
                }
            }
        }
        let port = try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<UInt16, Error>) in
            listener.stateUpdateHandler = { state in
                switch state {
                case .ready: continuation.resume(returning: listener.port!.rawValue)
                case .failed(let error): continuation.resume(throwing: error)
                default: break
                }
            }
            listener.start(queue: DispatchQueue(label: "test.silence.reconnect"))
        }
        defer { listener.cancel(); peers.withLock { $0.forEach { $0.cancel() } } }

        let connection = HostConnection(
            host: "127.0.0.1",
            port: port,
            pairingCode: "X",
            platform: FakePlatform(),
            settings: ClientSettings(defaults: temporaryDefaults()),
            servers: SavedServerStore(defaults: temporaryDefaults())
        )
        connection.silenceLimit = 200_000_000 // 200 ms
        connection.pingInterval = .milliseconds(40)
        connection.connect()
        defer { connection.disconnect() }

        try await waitUntil { connection.state == .connected }
        // First peer ignores pings -> silence watchdog cancels and transitions to reconnecting.
        try await waitUntil {
            if case .reconnecting = connection.state { return true }
            return false
        }
        // Enable pong replies for the reconnected session and verify it stays connected past silenceLimit.
        replyWithPong.withLock { $0 = true }
        connection.reconnectNow()
        try await waitUntil { connection.state == .connected && peers.withLock { $0.count >= 2 } }
        try await Task.sleep(for: .milliseconds(350))
        #expect(connection.state == .connected)
    }
}

/// TEST-EXPANSION 2b (iii), the counterpart of dm-client-core's `disconnecting_while_it_waits_to_reconnect_stops_there`:
/// the user's Disconnect while the client waits to reconnect (no connection of its own at that moment) ends it there.
@MainActor
struct DisconnectWhileReconnectingTests {
    @Test func disconnectingWhileWaitingToReconnectClosesAndNeverComesBack() async throws {
        let listener = try NWListener(using: .deskMelt, on: .any)
        let peers = Mutex<[MessageConnection]>([])
        let ack = ControlMessage.helloAck(HelloAck(
            serverID: UUID(),
            serverName: "Test",
            defaultEncoding: EncodingProfile(codec: .hevc, lowLatency: true, scale: .native, maxFrameRate: 60),
            supportedCodecs: [.hevc],
            serverInstanceID: UUID()
        ))
        listener.newConnectionHandler = { incoming in
            let peer = MessageConnection(connection: incoming)
            peers.withLock { $0.append(peer) }
            peer.start { event in
                if case .message(.control(.hello)) = event { peer.send(.control(ack)) }
            }
        }
        let port = try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<UInt16, Error>) in
            listener.stateUpdateHandler = { state in
                switch state {
                case .ready: continuation.resume(returning: listener.port!.rawValue)
                case .failed(let error): continuation.resume(throwing: error)
                default: break
                }
            }
            listener.start(queue: DispatchQueue(label: "test.disconnect.reconnecting"))
        }
        defer { listener.cancel(); peers.withLock { $0.forEach { $0.cancel() } } }

        let connection = HostConnection(
            host: "127.0.0.1",
            port: port,
            pairingCode: "X",
            platform: FakePlatform(),
            settings: ClientSettings(defaults: temporaryDefaults()),
            servers: SavedServerStore(defaults: temporaryDefaults())
        )
        connection.connect()
        try await waitUntil { connection.state == .connected }
        // The server goes away: the client waits a second before its first attempt.
        peers.withLock { $0.forEach { $0.cancel() } }
        try await waitUntil {
            if case .reconnecting = connection.state { return true }
            return false
        }
        connection.disconnect()
        try await waitUntil { connection.state == .closed }
        // The attempt that was due after a second never comes.
        try await Task.sleep(for: .milliseconds(1_800))
        #expect(peers.withLock { $0.count } == 1, "the client came back after the user disconnected")
        // G-90: it used to stay `.reconnecting` (the lost connection is closed already and said nothing more).
        #expect(connection.state == .closed)
    }
}

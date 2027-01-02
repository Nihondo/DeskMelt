#if DEBUG
import DMInput
import DMProtocol
import DMTransport
import Foundation
import Network

/// A server inside the app for UI tests of what needs a connection: `-DMDemoServer` with `-DMDemoWindow`. It has two screens
/// and two windows without a picture, and lists what it is told in `DemoInputLog`. A right click makes another client show
/// Notes, a click of the wheel makes it stop, so that a test can walk through "Headless Mode". `-DMDemoSettings` gives Letter a
/// settings window, which has a stage of its own and closes at a click of the wheel; with `-DMDemoLocked` the screen is locked as soon as the controls work it.
/// `-DMDemoDropInBackground` cuts the connection once when the app goes to the background, `-DMDemoDropInList` when the stage gives
/// way to the server list.
@MainActor
final class DemoServer {
    static let shared = DemoServer()
    static var isRequested: Bool { ProcessInfo.processInfo.arguments.contains("-DMDemoServer") }

    private static let encoding = EncodingProfile(codec: .hevc, lowLatency: true, scale: .oneX, maxFrameRate: 60)
    private var listener: NWListener?
    private var peer: MessageConnection?
    private var streams: [UInt32: WindowInfo] = [:]
    private var nextStreamID: UInt32 = 1
    private var target: WindowInfo?

    private static func isAsked(_ argument: String) -> Bool { ProcessInfo.processInfo.arguments.contains(argument) }
    private static let settings = WindowInfo(windowID: 12, processID: 2, bundleID: "com.apple.TextEdit", appName: "TextEdit", title: "Settings",
                                             frame: CGRect(x: 400, y: 260, width: 400, height: 300), closeButtonOrigin: CGPoint(x: 12, y: 6))

    private let windows: [WindowInfo] = {
        func screen(_ index: Int, x: Double) -> WindowInfo {
            WindowInfo(windowID: WindowInfo.displayWindowID(index: index), processID: 0, bundleID: nil, appName: "Entire Screen",
                       title: "Screen \(index + 1)", frame: CGRect(x: x, y: 0, width: 1600, height: 1000), displayID: UInt32(index + 1))
        }
        return [screen(0, x: 0), screen(1, x: 1600),
                WindowInfo(windowID: 10, processID: 1, bundleID: "com.apple.Notes", appName: "Notes", title: "Shopping",
                           frame: CGRect(x: 100, y: 100, width: 800, height: 600), isFrontmost: true),
                WindowInfo(windowID: 11, processID: 2, bundleID: "com.apple.TextEdit", appName: "TextEdit", title: "Letter",
                           frame: CGRect(x: 300, y: 200, width: 700, height: 500))] + (isAsked("-DMDemoSettings") ? [settings] : [])
    }()

    /// Listens on this device only, and hands over the port.
    func start(onReady: @escaping @MainActor (UInt16) -> Void) {
        let parameters = NWParameters.deskMelt
        parameters.requiredLocalEndpoint = .hostPort(host: "127.0.0.1", port: .any)
        guard let listener = try? NWListener(using: parameters) else { return DemoInputLog.shared.note("demo server FAILED") }
        self.listener = listener
        listener.newConnectionHandler = { incoming in
            let peer = MessageConnection(connection: incoming)
            Task { @MainActor in DemoServer.shared.accept(peer) }
        }
        listener.stateUpdateHandler = { [weak listener] state in
            guard case .ready = state, let port = listener?.port?.rawValue else { return }
            Task { @MainActor in onReady(port) }
        }
        listener.start(queue: .main)
    }

    private func accept(_ peer: MessageConnection) {
        self.peer = peer
        streams.removeAll()
        peer.start { event in
            guard case .message(.control(let message)) = event else { return }
            // One after the other, in the order they came.
            DispatchQueue.main.async { MainActor.assumeIsolated { DemoServer.shared.handle(message) } }
        }
    }

    private var hasDropped = false
    private var wasShown = false

    func appMoved(toBackground isInBackground: Bool) {
        guard Self.isAsked("-DMDemoDropInBackground") else { return }
        DemoInputLog.shared.note(isInBackground ? "app away" : "app back")
        if isInBackground { drop() }
    }

    private func drop() {
        guard !hasDropped else { return }
        hasDropped = true
        peer?.cancel()
    }

    private func send(_ message: ControlMessage) { peer?.send(.control(message)) }

    private func handle(_ message: ControlMessage) {
        let log = DemoInputLog.shared
        switch message {
        case .hello:
            send(.helloAck(HelloAck(serverID: UUID(), serverName: "Demo Server", defaultEncoding: Self.encoding, supportedCodecs: [.hevc],
                                    capabilities: [.streamActivity, .screenUnlock], supportsControlsOnly: true)))
        case .listWindows: send(.windowList(windows))
        case .listApps: send(.appList([]))
        case .openStream(let request):
            guard let window = windows.first(where: { $0.windowID == request.windowID }) else { return send(.error(message: "gone", windowID: request.windowID)) }
            streams[nextStreamID] = window
            log.note("open \(window.title)")
            send(.streamStarted(StreamStarted(streamID: nextStreamID, window: window, encoding: Self.encoding)))
            if ProcessInfo.processInfo.arguments.contains("-DMDemoRemotePointer") {
                send(.remotePointer(streamID: nextStreamID, position: NormalizedPoint(x: 0.75, y: 0.25)))
            }
            nextStreamID += 1
            if window.windowID == 11, Self.isAsked("-DMDemoSettings") {
                streams[nextStreamID] = Self.settings
                send(.streamStarted(StreamStarted(streamID: nextStreamID, window: Self.settings, encoding: Self.encoding, parentStreamID: nextStreamID - 1)))
                nextStreamID += 1
            }
        case .closeStream(let streamID):
            if let window = streams.removeValue(forKey: streamID) { log.note("close \(window.title)") }
        case .focusWindow(let streamID): log.note("focus \(streams[streamID]?.title ?? "?")", countsRepeats: true)
        case .setStreamActivity(let streamID, let activity):
            log.note("\(activity) \(streams[streamID]?.title ?? "?")")
            // A window that opens says so too, before it is on the stage.
            if activity == .background, wasShown, Self.isAsked("-DMDemoDropInList") { drop() }
            if activity == .active { wasShown = true }
        case .resizeWindow(let streamID, _): log.note("resize \(streams[streamID]?.title ?? "?")")
        case .setAudio(let mode): log.note("audio \(mode)")
        case .setControlsOnly(let isEnabled):
            log.note("controls \(isEnabled)")
            if isEnabled { send(.controlTarget(window: target)) }
            if isEnabled, Self.isAsked("-DMDemoLocked") { send(.sessionState(RemoteSessionState(isScreenLocked: true, isOnConsole: true))) }
        case .input(_, let event):
            log.record(event)
            switch event {
            case .mouseUp(.right, _, _, _): show(windows[2])
            case .mouseUp(.other, _, _, _):
                show(nil)
                endSettings()
            default: break
            }
        case .ping(let time): send(.pong(clientTime: time, serverTime: HostClock.now()))
        default: break
        }
    }

    /// The settings window closes on the server.
    private func endSettings() {
        guard let streamID = streams.first(where: { $0.value.windowID == Self.settings.windowID })?.key else { return }
        streams[streamID] = nil
        DemoInputLog.shared.note("ended Settings")
        send(.streamEnded(streamID: streamID, reason: "closed"))
    }

    /// Another client shows this window now.
    private func show(_ window: WindowInfo?) {
        target = window
        send(.controlTarget(window: window))
    }
}
#endif

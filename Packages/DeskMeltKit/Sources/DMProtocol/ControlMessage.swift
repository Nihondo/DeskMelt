import CoreGraphics
import DMInput
import Foundation

/// Messages on the reliable control path. Encoded as JSON inside a `FrameCodec` frame.
public enum ControlMessage: Codable, Sendable, Equatable {
    case hello(Hello)
    case helloAck(HelloAck)
    /// `windowID` is the window that could not be opened, when that is what failed. Servers before "Controls Only" (0.9.3 and
    /// older) never say it.
    case error(message: String, windowID: UInt32? = nil)
    case listWindows
    case windowList([WindowInfo])
    /// Finder, Dock apps, then other running regular apps on the server.
    case listApps
    case appList([LaunchableApp])
    case launchApp(bundleID: String)
    /// Nil when the app did not produce a shareable window within the launch timeout.
    case appLaunched(bundleID: String, windowID: UInt32?)
    case requestThumbnail(windowID: UInt32, maxPixelSize: Int)
    case thumbnail(windowID: UInt32, jpeg: Data)
    case openStream(OpenStream)
    case streamStarted(StreamStarted)
    case closeStream(streamID: UInt32)
    case streamEnded(streamID: UInt32, reason: String)
    case requestKeyFrame(streamID: UInt32)
    /// The client handled (displayed or dropped) a frame. The server limits unacknowledged frames and reads
    /// queueing delay from the round trip (client → server).
    case frameAck(streamID: UInt32, frameSequence: UInt32)
    /// The client's window for this stream became key; the server brings the remote window to the front.
    case focusWindow(streamID: UInt32)
    case input(streamID: UInt32, event: InputEvent)
    /// The remote window was resized, retitled, minimized or restored (server → client).
    case windowChanged(WindowChanged)
    /// A forwarded drag started moving the remote window: the app has a draggable area of its own, such as Chrome's
    /// tab strip (server → client). The server has released the button and put the window back; the client moves
    /// its own window instead.
    case beginWindowDrag(streamID: UInt32)
    /// The client's window was resized; the server resizes the remote window (size in points).
    case resizeWindow(streamID: UInt32, size: CGSize)
    /// The client's window was minimized or restored; the server does the same to the remote window.
    case setWindowMinimized(streamID: UInt32, isMinimized: Bool)
    /// The user closes the remote window from the client: its own close button is covered by the sharing indicator
    /// macOS draws on captured windows. The server presses the window's close button.
    case closeWindow(streamID: UInt32)
    /// Closes a listed window, even when it is not being viewed here.
    case closeRemoteWindow(windowID: UInt32)
    /// Asks the remote app to quit normally, allowing it to ask to save.
    case quitApp(bundleID: String)
    /// The software keyboard covers part of the client's window (client → server): while enabled, the server reports
    /// where the caret of the remote app's focused text is with `textCaret`, so that the client keeps it in view.
    case setCaretTracking(streamID: UInt32, isEnabled: Bool)
    /// The caret of the focused text, in points from the top-left corner of the stream's window; nil when the app does
    /// not tell (server → client). `fontSize` (points, optional; M-43) is the size of the text there, for the client's
    /// own composing box; nil when unknown.
    case textCaret(streamID: UInt32, rect: CGRect?, fontSize: Double? = nil)
    /// Once a second per stream, for the statistics overlay (server → client).
    case serverStats(ServerStreamStats)
    /// The client window moved to a display with another scale, or the user changed the priority.
    case setStreamPreferences(streamID: UInt32, clientScale: Double, priority: StreamPriority)
    /// How much of the stream the client is using (protocol 24, capability `streamActivity`): the window is on the stage,
    /// in the background (a few frames a second) or not watched at all. The server decides what each level costs.
    case setStreamActivity(streamID: UInt32, activity: StreamActivity)
    /// The layout of the client's hardware keyboard, known only after `hello` (protocol 26, client → server): from the next
    /// key event on, a Mac server types with it (`LMGetKbdType()` values: 40 ANSI, 41 ISO, 42 JIS). Other values are
    /// ignored. A Windows server does not use it, and clients send it to Macs only.
    case setKeyboardType(keyboardType: UInt32)
    /// New clipboard contents, in either direction.
    case clipboard(ClipboardContent)
    /// The server's mouse cursor changed shape (server → client).
    case cursor(CursorImage)
    /// The menu bar of the app owning a stream's window, sent when the window gets the focus (server → client).
    case menuBar(streamID: UInt32, menus: [RemoteMenuItem])
    /// Requests the stream app's menu bar without activating or focusing its window (client → server).
    case requestMenuBar(streamID: UInt32)
    /// A menu is opening on the client; the server answers with `menuUpdated` (current enabled and checked states).
    case refreshMenu(streamID: UInt32, path: [MenuPathElement])
    case menuUpdated(streamID: UInt32, path: [MenuPathElement], items: [RemoteMenuItem])
    /// The user chose a remote menu item on the client.
    case pressMenuItem(streamID: UInt32, path: [MenuPathElement])
    /// The icon of an app the client shows windows of (client → server), for its Dock proxy.
    case requestAppIcon(bundleID: String)
    /// A PNG of the app's icon; nil when the server has no app with that bundle ID (server → client).
    case appIcon(bundleID: String, png: Data?)
    /// Which remote sound the client wants (client → server); sent after `helloAck` and when the user changes it.
    case setAudio(mode: AudioMode)
    /// The server started sending `AudioPacket`s in this format (server → client).
    case audioStarted(AudioFormat)
    /// Audio capture failed on the server; no more packets follow until the next `setAudio`.
    case audioEnded(reason: String)
    /// Whether the server's screen is locked (server → client); sent after `helloAck` and whenever it changes.
    /// While locked, injected input reaches the lock screen instead of apps.
    case sessionState(RemoteSessionState)
    /// The user's password for the server's lock screen (client → server). Typed into the lock screen, never stored.
    case unlockScreen(password: String)
    /// Starts a file transfer in either direction (protocol 16). The receiver answers with `fileOfferAnswer`; the sender
    /// then sends `FilePacket`s, keeping at most a window of unacknowledged bytes in flight. The sender picks the
    /// transfer's ID from its own range (`FileOffer.clientIDs` / `serverIDs`), so an ID names one transfer on both sides.
    case offerFiles(FileOffer)
    /// The receiver accepts or refuses an offer (`reason` says why, for the user).
    case fileOfferAnswer(transferID: UInt32, isAccepted: Bool, reason: String?)
    /// The receiver got this many bytes of the transfer so far (receiver → sender); drives the sender's window.
    case fileAck(transferID: UInt32, receivedBytes: UInt64)
    /// The receiver is done with a transfer, for whatever reason (receiver → sender).
    case fileTransferEnded(transferID: UInt32, outcome: FileTransferOutcome)
    /// Either side stops a transfer; the receiver removes what it has.
    case cancelFileTransfer(transferID: UInt32)
    /// A forwarded left-button drag left the window at `position` (client → server): is the remote app dragging
    /// files? The server answers with `dragOutOffer`.
    case probeDragOut(streamID: UInt32, dragID: UInt32, position: NormalizedPoint)
    /// The files the remote app is dragging, or nil when it is not dragging files (server → client).
    case dragOutOffer(dragID: UInt32, items: [FileItem]?)
    /// The user dropped the dragged files locally (client → server): the server sends them with `offerFiles`
    /// (purpose `dragOut(dragID:)`).
    case requestDragOut(dragID: UInt32)
    /// The local drag ended without a drop (client → server); the server drops what it holds for it.
    case endDragOut(dragID: UInt32)
    /// The client wants a lossless picture of the remote window or display (client → server, protocol 17). The server
    /// captures it once, at the display's own resolution, and sends a PNG with `offerFiles` (purpose
    /// `screenshot(requestID:)`), or answers `screenshotFailed`.
    case requestScreenshot(streamID: UInt32, requestID: UInt32)
    /// No picture could be taken for `requestID` (server → client).
    case screenshotFailed(requestID: UInt32, reason: String)
    /// Whether the client wants `remoteNotification`s (client → server, protocol 18); sent after `helloAck` and when
    /// the user changes the setting. Only sessions that asked get them.
    case setNotificationForwarding(isEnabled: Bool)
    /// A notification appeared on the server (server → client).
    case remoteNotification(RemoteNotification)
    /// The user clicked the local copy of a notification (client → server). The server presses the notification if it
    /// is still there, else brings `appID`'s app to the front, and answers with `notificationOpened`.
    case openNotification(id: UInt32, appID: String?)
    /// The front window of the notification's app after `openNotification`; nil when the app has none to show
    /// (server → client).
    case notificationOpened(id: UInt32, windowID: UInt32?)
    /// A window of its own that this client's operation brought up on the server, such as a new Finder window after ⌘N
    /// (protocol 28, G-100, `UserOpenedWindowRule`; server → client). The client opens it, or brings it forward when it
    /// shows it already. A dialog or settings window comes as a child stream instead.
    case windowOpenedByInput(window: WindowInfo)
    /// The widgets on the server's desktop (protocol 29, capability `widgets`, G-102; client → server). They are not windows
    /// of the window list and cannot be streamed, only pictured. Answered with `widgetList`.
    case listWidgets
    case widgetList(WidgetList)
    /// Pictures of listed widgets (client → server); answered with one `widgetPictures`, a picture or a failure per widget.
    case requestWidgetPictures(WidgetPictureRequest)
    case widgetPictures(WidgetPictures)
    /// The user agrees that this connection controls windows of apps that run as administrator and User Account Control prompts
    /// of a Windows server, or takes it back (client → server, W-136). Off at the start of every connection; without it the
    /// server drops that input. Only for a server that says `RemoteSessionState.isElevatedInputAllowed`.
    case setElevatedInput(isEnabled: Bool)
    /// This client works the server without a picture, or shows its windows again (client → server, G-118). Off at the start
    /// of every connection. Only for a server that says `HelloAck.supportsControlsOnly`; it answers with `controlTarget`.
    case setControlsOnly(isEnabled: Bool)
    /// The window or display another client shows, for a client that said `setControlsOnly`: at once and whenever it
    /// changes (server → client, G-118). Nil when no other client shows any.
    case controlTarget(window: WindowInfo?)
    /// Where the server's pointer is in the stream's picture; nil takes it away (server → client, G-118). Only for a client
    /// that said `Hello.drawsRemotePointer`: one that shows a window another client works on without a picture draws the
    /// pointer there, and that other client goes on from there (the place can be outside 0…1 for it).
    case remotePointer(streamID: UInt32, position: NormalizedPoint?)
    case ping(clientTime: UInt64)
    case pong(clientTime: UInt64, serverTime: UInt64)

    /// Asks for the accessible UI element tree of a stream's window (or hit-test at `query.at`) (protocol 20).
    case requestElements(streamID: UInt32, requestID: UInt32, query: ElementQuery)
    case elementTree(requestID: UInt32, snapshot: ElementSnapshot)
    case elementsFailed(requestID: UInt32, reason: String)
    /// Runs an accessibility action on a previously returned `UIElement` (protocol 20).
    case performElementAction(streamID: UInt32, requestID: UInt32, generation: UInt64, elementID: UInt32, action: ElementAction)
    case elementActionResult(requestID: UInt32, error: String?)
    /// Asks for recent lines of the server's own log (protocol 23, capability `serverLogs`).
    case requestLogs(requestID: UInt32, query: LogQuery)
    /// `truncated`: older matching lines were left out because a limit was reached.
    case logs(requestID: UInt32, lines: [String], truncated: Bool)
    case logsFailed(requestID: UInt32, reason: String)
}

/// Which log lines `requestLogs` wants. The server applies its own hard limits on top.
public struct LogQuery: Codable, Sendable, Equatable {
    /// The newest this many matching lines (the server's default and cap apply).
    public var maxLines: UInt32?
    /// Only lines logged within this many seconds before the request.
    public var sinceSeconds: Double?
    /// Only lines containing this text (case-insensitive).
    public var contains: String?

    public init(maxLines: UInt32? = nil, sinceSeconds: Double? = nil, contains: String? = nil) {
        self.maxLines = maxLines
        self.sinceSeconds = sinceSeconds
        self.contains = contains
    }
}

/// An app the server offers for launch, identified by its bundle ID rather than a client-provided file path.
public struct LaunchableApp: Codable, Sendable, Hashable, Identifiable {
    public var bundleID: String
    public var name: String
    public var isRunning: Bool
    public var isInDock: Bool
    /// When the app was last changed, in seconds since 1970 (the Mac: its `Info.plist`; Windows: its executable). A client
    /// compares it with the date its kept copy of the icon was made for, and asks for the icon only when they differ; it
    /// is compared for equality only. Nil when the server cannot tell (a packaged Windows app): the client then asks.
    public var modifiedAt: Int64?
    public var id: String { bundleID }

    public init(bundleID: String, name: String, isRunning: Bool, isInDock: Bool, modifiedAt: Int64? = nil) {
        self.bundleID = bundleID
        self.name = name
        self.isRunning = isRunning
        self.isInDock = isInDock
        self.modifiedAt = modifiedAt
    }
}

/// A notification shown on the server (protocol 18).
public struct RemoteNotification: Codable, Sendable, Equatable {
    /// Counts up in the server process; names the notification in `openNotification`.
    public var id: UInt32
    /// Like `WindowInfo.bundleID`: a bundle ID on the Mac, an AUMID or an executable path on Windows; nil when unknown.
    public var appID: String?
    public var appName: String
    public var title: String
    public var body: String

    public init(id: UInt32, appID: String?, appName: String, title: String, body: String) {
        self.id = id
        self.appID = appID
        self.appName = appName
        self.title = title
        self.body = body
    }
}

/// First message from the client.
public struct Hello: Codable, Sendable, Equatable {
    public var protocolVersion: UInt16
    public var appVersion: String
    public var deviceName: String
    /// The server's pairing code; the server refuses the connection when it does not match.
    public var pairingCode: String
    /// `LMGetKbdType()` of the client. Key codes are physical positions, so the server types them
    /// with the client's keyboard layout (JIS, ANSI or ISO). Nil for clients without a hardware keyboard type.
    public var keyboardType: UInt32?
    /// The user wants the right ⌘ to be the Windows key on a Windows server whose ⌘ is Ctrl. Nil (left out) when not;
    /// servers that do not know it, and Mac servers, ignore it.
    public var rightCommandIsWindowsKey: Bool?
    /// The client can draw a stream whose video is larger than its window (`StreamStarted.videoCanvasSize`). Nil (left
    /// out) when not; servers that do not know it send the exact size.
    public var acceptsVideoCanvas: Bool?
    /// The largest picture, in pixels, that the client's decoder takes (G-59). The server fits every stream's video into
    /// this size (smaller by scale, same shape), whatever the window's size. Both are nil (left out) when the client
    /// has no limit to report; servers that do not know it send the size the capture scale gives. Needs both to apply.
    public var maxVideoWidth: Int?
    public var maxVideoHeight: Int?
    /// The client takes `remotePointer` (G-118). Nil from clients that would drop the connection at it.
    public var drawsRemotePointer: Bool?

    public init(protocolVersion: UInt16 = ProtocolVersion.current, appVersion: String, deviceName: String, pairingCode: String,
                keyboardType: UInt32? = nil, rightCommandIsWindowsKey: Bool? = nil, acceptsVideoCanvas: Bool? = nil,
                maxVideoWidth: Int? = nil, maxVideoHeight: Int? = nil, drawsRemotePointer: Bool? = nil) {
        self.protocolVersion = protocolVersion
        self.appVersion = appVersion
        self.deviceName = deviceName
        self.pairingCode = pairingCode
        self.keyboardType = keyboardType
        self.rightCommandIsWindowsKey = rightCommandIsWindowsKey
        self.acceptsVideoCanvas = acceptsVideoCanvas
        self.maxVideoWidth = maxVideoWidth
        self.maxVideoHeight = maxVideoHeight
        self.drawsRemotePointer = drawsRemotePointer
    }
}

/// Server reply to `hello`. Clients identify a server by `serverID`, not by host name,
/// because several server instances can run on one Mac.
public struct HelloAck: Codable, Sendable, Equatable {
    public var protocolVersion: UInt16
    public var serverID: UUID
    public var serverName: String
    public var defaultEncoding: EncodingProfile
    public var supportedCodecs: [VideoCodec]
    /// The server's operating system. Nil from servers before protocol 15, which were all Macs.
    public var serverPlatform: ServerPlatform?
    /// What the server can do beyond showing and controlling windows. Nil means everything (a Mac server).
    public var capabilities: [ServerCapability]?
    /// Changes every time the server process starts: window IDs from an earlier run may name other windows now.
    public var serverInstanceID: UUID?
    /// Which build this server is and since when it runs. Nil from servers that do not say (optional field, the protocol version stays).
    public var serverBuild: ServerBuild?
    /// The server's pairing code, only for a client that was let in with the six-digit code the server shows (protocol 27,
    /// G-94): the client keeps this one for later connections and reconnects, since the six digits work only once.
    public var pairingCode: String?
    /// The server takes `setControlsOnly` (G-118). Nil from servers that would drop the connection at it.
    public var supportsControlsOnly: Bool?

    public init(protocolVersion: UInt16 = ProtocolVersion.current, serverID: UUID, serverName: String,
                defaultEncoding: EncodingProfile, supportedCodecs: [VideoCodec], serverPlatform: ServerPlatform? = nil,
                capabilities: [ServerCapability]? = nil, serverInstanceID: UUID? = nil, serverBuild: ServerBuild? = nil,
                pairingCode: String? = nil, supportsControlsOnly: Bool? = nil) {
        self.protocolVersion = protocolVersion
        self.serverID = serverID
        self.serverName = serverName
        self.defaultEncoding = defaultEncoding
        self.supportedCodecs = supportedCodecs
        self.serverPlatform = serverPlatform
        self.capabilities = capabilities
        self.serverInstanceID = serverInstanceID
        self.serverBuild = serverBuild
        self.pairingCode = pairingCode
        self.supportsControlsOnly = supportsControlsOnly
    }

    public var platform: ServerPlatform { serverPlatform ?? .macOS }

    public func supports(_ capability: ServerCapability) -> Bool {
        capabilities?.contains(capability) ?? true
    }
}

/// Identifies the running server build, so a client can tell a stale deployment from a current one.
public struct ServerBuild: Codable, Sendable, Equatable {
    public var appVersion: String
    /// Size of the running executable in bytes.
    public var executableSize: UInt64?
    /// Modification time of the running executable, seconds since the Unix epoch.
    public var executableModifiedAt: Double?
    /// When the server process started, seconds since the Unix epoch.
    public var startedAt: Double?

    public init(appVersion: String, executableSize: UInt64? = nil, executableModifiedAt: Double? = nil, startedAt: Double? = nil) {
        self.appVersion = appVersion
        self.executableSize = executableSize
        self.executableModifiedAt = executableModifiedAt
        self.startedAt = startedAt
    }
}

/// The operating system a server runs on (protocol 15).
public enum ServerPlatform: String, Codable, Sendable, CaseIterable {
    case macOS
    case windows

    /// Captured Mac windows carry macOS's window buttons, which the clients cover with their own;
    /// other systems draw their buttons inside the video.
    public var hasMacWindowButtons: Bool { self == .macOS }

    public var displayName: String {
        switch self {
        case .macOS: "Mac"
        case .windows: "Windows PC"
        }
    }
}

/// Optional server features (protocol 15). Messages for a missing feature are answered with "nothing"
/// (an empty list, a nil icon, `audioEnded`) or ignored, so clients use these only to hide what cannot work.
public enum ServerCapability: String, Codable, Sendable, CaseIterable {
    case remoteMenus
    case appLaunch
    case screenUnlock
    case textCaret
    case audio
    case clipboard
    case cursor
    case displays
    /// Files dropped on a remote window arrive in it, or in the server's save folder (protocol 16).
    case fileDrop
    /// Files can be dragged out of remote windows to the client (protocol 16).
    case fileDragOut
    /// `requestScreenshot` (protocol 17).
    case screenshot
    /// `setNotificationForwarding` and `remoteNotification` (protocol 18).
    case notifications
    /// `GamepadPacket`s are reproduced by a virtual game controller (protocol 19). A server advertises it only while
    /// it can make one (the Windows server needs the ViGEmBus driver); without it clients send the pad as keys.
    case virtualGamepad
    /// Exposes the accessible UI element tree and element actions (`requestElements`, `performElementAction`) (protocol 20).
    case uiElements
    /// Answers `requestLogs` with lines of the server's log (protocol 23).
    case serverLogs
    /// `setStreamActivity`: the server sends fewer frames, or none, of a stream the client is not showing (protocol 24).
    case streamActivity
    /// `listWidgets` and `requestWidgetPictures`: the server's desktop widgets, to look at (protocol 29).
    case widgets
}

/// How a stream is captured and encoded.
public struct EncodingProfile: Codable, Sendable, Equatable {
    public enum Scale: String, Codable, Sendable {
        /// Backing pixels of the window (2x on Retina displays).
        case native
        /// One pixel per point.
        case oneX
    }

    public var codec: VideoCodec
    public var lowLatency: Bool
    public var scale: Scale
    public var maxFrameRate: Int

    public init(codec: VideoCodec, lowLatency: Bool, scale: Scale, maxFrameRate: Int) {
        self.codec = codec
        self.lowLatency = lowLatency
        self.scale = scale
        self.maxFrameRate = maxFrameRate
    }
}

/// A shareable window on the server. `frame` is in points, global display coordinates with a top-left origin.
public struct WindowInfo: Codable, Sendable, Equatable, Identifiable {
    public var windowID: UInt32
    public var processID: Int32
    public var bundleID: String?
    public var appName: String
    public var title: String
    public var frame: CGRect
    /// Where the window's close button is, from the window's top-left corner (points), for streams: the client puts
    /// its own buttons there. Nil in window lists, for windows without one, and from servers before it was added.
    public var closeButtonOrigin: CGPoint?
    /// Verified close-button hit bounds relative to the visible window origin (points). Optional on older servers.
    public var closeButtonBounds: CGRect?
    /// The color around the window buttons (sampled from the video just right of macOS's sharing indicator), so that
    /// the client can cover the indicator with it. Nil until the server has a frame.
    public var buttonBackground: RGBColor?
    /// Set for a whole display offered as a window (the server's `CGDirectDisplayID`): no app, no menus, no window
    /// buttons, and the server does not resize it. Its `windowID` comes from `displayWindowID(index:)`.
    public var displayID: UInt32?
    /// True for a minimized window in the catalog. Nil means not minimized or an older server.
    public var isMinimized: Bool?
    /// True for the one window that is in front of the others on the server (the topmost window of the frontmost app
    /// on a Mac, the foreground window on Windows). Only set in window lists; nil otherwise and from older servers.
    public var isFrontmost: Bool?
    /// True when the server cannot send this window input: on Windows, the window's process runs as administrator and
    /// the server does not (UIPI drops injected keys and clicks). Nil otherwise, from the Mac server and older servers.
    public var isInputBlocked: Bool?

    public var id: UInt32 { windowID }
    public var isDisplay: Bool { displayID != nil }

    public init(windowID: UInt32, processID: Int32, bundleID: String?, appName: String, title: String, frame: CGRect,
                closeButtonOrigin: CGPoint? = nil, closeButtonBounds: CGRect? = nil, buttonBackground: RGBColor? = nil, displayID: UInt32? = nil,
                isMinimized: Bool? = nil, isFrontmost: Bool? = nil, isInputBlocked: Bool? = nil) {
        self.windowID = windowID
        self.processID = processID
        self.bundleID = bundleID
        self.appName = appName
        self.title = title
        self.frame = frame
        self.closeButtonOrigin = closeButtonOrigin
        self.closeButtonBounds = closeButtonBounds
        self.buttonBackground = buttonBackground
        self.displayID = displayID
        self.isMinimized = isMinimized
        self.isFrontmost = isFrontmost
        self.isInputBlocked = isInputBlocked
    }

    /// Window IDs for displays count down from the top of the range (index 0 is the main display): display IDs
    /// themselves can be as small as window IDs, while window IDs never get this high.
    public static func displayWindowID(index: Int) -> UInt32 {
        .max - UInt32(index)
    }
}

/// An sRGB-ish color with components from 0 to 1.
public struct RGBColor: Codable, Sendable, Equatable {
    public var red: Double
    public var green: Double
    public var blue: Double

    public init(red: Double, green: Double, blue: Double) {
        self.red = red
        self.green = green
        self.blue = blue
    }

    /// A video-range BT.709 YCbCr sample (as ScreenCaptureKit delivers NV12 frames).
    public init(videoRangeY y: UInt8, cb: UInt8, cr: UInt8) {
        let luma = (Double(y) - 16) / 219
        let blueDifference = (Double(cb) - 128) / 224
        let redDifference = (Double(cr) - 128) / 224
        func clamp(_ value: Double) -> Double { min(max(value, 0), 1) }
        red = clamp(luma + 1.5748 * redDifference)
        green = clamp(luma - 0.1873 * blueDifference - 0.4681 * redDifference)
        blue = clamp(luma + 1.8556 * blueDifference)
    }

    /// Whether the colors differ by more than `tolerance` in any component.
    public func differs(from other: RGBColor, by tolerance: Double = 0.02) -> Bool {
        abs(red - other.red) > tolerance || abs(green - other.green) > tolerance || abs(blue - other.blue) > tolerance
    }
}

/// One pasteboard item, with the representations both sides understand (text, RTF, PNG, TIFF).
public struct ClipboardContent: Codable, Sendable, Equatable {
    public struct Representation: Codable, Sendable, Equatable {
        /// Uniform type identifier, e.g. `public.utf8-plain-text`.
        public var type: String
        public var data: Data

        public init(type: String, data: Data) {
            self.type = type
            self.data = data
        }
    }

    /// Larger contents are not synchronized; control messages are JSON, so data grows by a third.
    public static let maxBytes = 8 << 20

    public var representations: [Representation]

    public init(representations: [Representation]) {
        self.representations = representations
    }

    public var byteCount: Int { representations.reduce(0) { $0 + $1.data.count } }
}

/// The server's cursor: a PNG at twice the point size, the size in points and the hot spot in points
/// (top-left origin, as `NSCursor` uses).
public struct CursorImage: Codable, Sendable, Equatable {
    public var png: Data
    public var size: CGSize
    public var hotSpot: CGPoint

    public init(png: Data, size: CGSize, hotSpot: CGPoint) {
        self.png = png
        self.size = size
        self.hotSpot = hotSpot
    }
}

/// A menu or menu item of a remote app, read through Accessibility.
public struct RemoteMenuItem: Codable, Sendable, Equatable {
    /// Position among the Accessibility children of its menu (the Apple menu is index 0 of the menu bar).
    public var index: Int
    public var title: String
    public var isEnabled: Bool
    public var isSeparator: Bool
    public var isChecked: Bool
    /// Key equivalent character as Accessibility reports it (usually uppercase), empty when there is none.
    public var keyEquivalent: String
    /// `kAXMenuItemCmdModifiersAttribute`: shift 1, option 2, control 4, no command 8.
    public var keyModifiers: Int
    /// Items of the submenu; nil when the item has none or it was beyond the depth that was read.
    public var children: [RemoteMenuItem]?

    public init(index: Int, title: String, isEnabled: Bool = true, isSeparator: Bool = false, isChecked: Bool = false,
                keyEquivalent: String = "", keyModifiers: Int = 0, children: [RemoteMenuItem]? = nil) {
        self.index = index
        self.title = title
        self.isEnabled = isEnabled
        self.isSeparator = isSeparator
        self.isChecked = isChecked
        self.keyEquivalent = keyEquivalent
        self.keyModifiers = keyModifiers
        self.children = children
    }
}

/// One step from the menu bar down to a menu item. The title lets the server find the item again
/// if the menu changed and the index moved.
public struct MenuPathElement: Codable, Sendable, Equatable, Hashable {
    public var index: Int
    public var title: String

    public init(index: Int, title: String) {
        self.index = index
        self.title = title
    }
}

/// What to give up when the encoder cannot keep up with a large window.
/// What a client does with a stream (`setStreamActivity`). The server chooses the frame rate and the quality work for each
/// level, and always treats a minimized window as `suspended`, whatever the client asks.
public enum StreamActivity: String, Codable, Sendable, CaseIterable {
    /// Shown: every frame the server can send (the default).
    case active
    /// Open but not visible (behind another window, the stage hidden): a few frames a second, no sharpening pass.
    case background
    /// Not watched at all (the app is in the background): no frames. Going back to `active` sends the latest picture.
    case suspended
}

public enum StreamPriority: String, Codable, Sendable, CaseIterable {
    /// Lower the capture scale to keep the frame rate and latency (default).
    case smoothness
    /// Keep the highest scale allowed and accept fewer frames and more latency.
    case sharpness
    /// Always 1x and half the bit rate: faster to encode and less data, for slow networks and busy servers.
    case lowQuality
}

/// The login session the server runs in.
public struct RemoteSessionState: Codable, Sendable, Equatable {
    public var isScreenLocked: Bool
    /// False when another user's session is on the display (fast user switching).
    public var isOnConsole: Bool
    /// True while an app holds Secure Event Input on the server (a password field or a privileged prompt such as
    /// SecurityAgent has the focus), when injected keys and clicks may be ignored. Nil when the server does not
    /// report it (Windows); optional, so the protocol version stays.
    public var isSecureInputActive: Bool?
    /// True while Windows shows a secure desktop (a User Account Control prompt, W-104) in the unlocked session: no
    /// injected input reaches it, unless `isElevatedInputAllowed`, and it is answered at the PC. Nil from the Mac server.
    public var isSecureDesktopActive: Bool?
    /// A system dialog of another process that no window of the list shows (M-21: a Mac's SecurityAgent or
    /// CoreServicesUIAgent): it can be answered only on the entire screen. Nil from the Windows server.
    public var systemDialog: RemoteSystemDialog?
    /// True while a Windows PC lets clients control administrator windows and User Account Control prompts (W-136): once
    /// this connection's user agreed (`setElevatedInput`), that input arrives. Nil from every other server; optional, so
    /// the protocol version stays.
    public var isElevatedInputAllowed: Bool?

    public init(isScreenLocked: Bool, isOnConsole: Bool, isSecureInputActive: Bool? = nil, isSecureDesktopActive: Bool? = nil,
                systemDialog: RemoteSystemDialog? = nil, isElevatedInputAllowed: Bool? = nil) {
        self.isScreenLocked = isScreenLocked
        self.isOnConsole = isOnConsole
        self.isSecureInputActive = isSecureInputActive
        self.isSecureDesktopActive = isSecureDesktopActive
        self.systemDialog = systemDialog
        self.isElevatedInputAllowed = isElevatedInputAllowed
    }

    /// Injected keys and clicks reach apps only in an unlocked session on the display.
    // parity: P-accepts-input
    public var acceptsInput: Bool { !isScreenLocked && isOnConsole }
}

/// A system dialog on the server's screen that no window of the list shows (M-21).
public struct RemoteSystemDialog: Codable, Sendable, Equatable {
    /// The bundle identifier of the process that shows it (`com.apple.SecurityAgent`).
    public var bundleID: String
    /// The process's name in the server's language.
    public var appName: String
    /// The window ID of the entire screen the dialog is on (`WindowInfo.displayWindowID(index:)`).
    public var displayWindowID: UInt32

    public init(bundleID: String, appName: String, displayWindowID: UInt32) {
        self.bundleID = bundleID
        self.appName = appName
        self.displayWindowID = displayWindowID
    }
}

/// Which sound of the remote Mac the client plays.
public enum AudioMode: String, Codable, Sendable, CaseIterable {
    case off
    /// The apps of the windows the client has open (ScreenCaptureKit filters audio by app, not by window).
    case viewedApps
    /// Everything the remote Mac plays except DeskMelt itself.
    case entireMac
}

public struct AudioFormat: Codable, Sendable, Equatable {
    public var codec: AudioCodecKind
    public var sampleRate: Int
    public var channelCount: Int
    /// Samples per channel in each packet.
    public var framesPerPacket: Int

    public init(codec: AudioCodecKind, sampleRate: Int, channelCount: Int, framesPerPacket: Int) {
        self.codec = codec
        self.sampleRate = sampleRate
        self.channelCount = channelCount
        self.framesPerPacket = framesPerPacket
    }
}

public struct OpenStream: Codable, Sendable, Equatable {
    public var windowID: UInt32
    /// Overrides the server's default encoding; `nil` uses `HelloAck.defaultEncoding`.
    public var encoding: EncodingProfile?
    /// Backing scale factor of the client's display; the server never captures above it.
    public var clientScale: Double
    public var priority: StreamPriority
    /// On display streams, includes DeskMelt's own windows when `true` (excluded by default).
    public var includesOwnApps: Bool?

    public init(windowID: UInt32, encoding: EncodingProfile? = nil, clientScale: Double = 2,
                priority: StreamPriority = .smoothness, includesOwnApps: Bool? = nil) {
        self.windowID = windowID
        self.encoding = encoding
        self.clientScale = clientScale
        self.priority = priority
        self.includesOwnApps = includesOwnApps
    }
}

public struct StreamStarted: Codable, Sendable, Equatable {
    public var streamID: UInt32
    public var window: WindowInfo
    /// Encoding actually in use, after any fallback on the server (e.g. low-latency mode unavailable).
    public var encoding: EncodingProfile
    /// Set when the server opened this stream for a dialog or panel of another stream's window.
    public var parentStreamID: UInt32?
    /// Set (only for clients that said `acceptsVideoCanvas`) when the video is larger than the window: the picture
    /// is this many points across, and the window shows its top-left `window.frame.size`, at the picture's scale,
    /// without scaling the picture to fit. The server keeps the encoder at this size while the window's content changes.
    public var videoCanvasSize: CGSize?

    public init(streamID: UInt32, window: WindowInfo, encoding: EncodingProfile, parentStreamID: UInt32? = nil,
                videoCanvasSize: CGSize? = nil) {
        self.streamID = streamID
        self.window = window
        self.encoding = encoding
        self.parentStreamID = parentStreamID
        self.videoCanvasSize = videoCanvasSize
    }
}

/// What happened on the server for one stream during `interval` seconds.
public struct ServerStreamStats: Codable, Sendable, Equatable {
    public var streamID: UInt32
    public var interval: Double
    /// Complete frames delivered by ScreenCaptureKit (it only delivers frames whose content changed).
    public var capturedFrames: Int
    /// Captured frames not encoded because two frames were already being encoded or sent.
    public var skippedFrames: Int
    public var sentFrames: Int
    /// Time from handing a frame to the encoder until its output, in milliseconds.
    public var averageEncodeMilliseconds: Double
    public var maxEncodeMilliseconds: Double
    /// Average share of the frame that changed (from ScreenCaptureKit's dirty rectangles), 0 to 1.
    public var changedArea: Double
    public var pixelWidth: Int
    public var pixelHeight: Int
    /// Capture scale in use (pixels per point).
    public var scale: Double
    /// Encoder bit rate in use, lowered when frames queue up on the way.
    public var bitRate: Int
    /// Smallest recent round trip of a frame and its acknowledgement, and the average time above it (queueing).
    public var baseRoundTripMilliseconds: Double?
    public var queueDelayMilliseconds: Double?
    /// Captured frames not encoded because nothing changed (empty dirty rectangles).
    public var unchangedFrames: Int
    /// Diagnostics: union and count of the last frame's dirty rectangles as ScreenCaptureKit reports them, and the
    /// captured area in display points, to see which coordinate space the rectangles use.
    public var lastDirtyUnion: CGRect?
    public var lastDirtyCount: Int
    public var sourceRect: CGRect?

    public init(streamID: UInt32, interval: Double, capturedFrames: Int, skippedFrames: Int, sentFrames: Int,
                averageEncodeMilliseconds: Double, maxEncodeMilliseconds: Double, changedArea: Double,
                pixelWidth: Int, pixelHeight: Int, scale: Double, bitRate: Int = 0,
                baseRoundTripMilliseconds: Double? = nil, queueDelayMilliseconds: Double? = nil, unchangedFrames: Int = 0,
                lastDirtyUnion: CGRect? = nil, lastDirtyCount: Int = 0, sourceRect: CGRect? = nil) {
        self.streamID = streamID
        self.interval = interval
        self.capturedFrames = capturedFrames
        self.skippedFrames = skippedFrames
        self.sentFrames = sentFrames
        self.averageEncodeMilliseconds = averageEncodeMilliseconds
        self.maxEncodeMilliseconds = maxEncodeMilliseconds
        self.changedArea = changedArea
        self.pixelWidth = pixelWidth
        self.pixelHeight = pixelHeight
        self.scale = scale
        self.bitRate = bitRate
        self.baseRoundTripMilliseconds = baseRoundTripMilliseconds
        self.queueDelayMilliseconds = queueDelayMilliseconds
        self.unchangedFrames = unchangedFrames
        self.lastDirtyUnion = lastDirtyUnion
        self.lastDirtyCount = lastDirtyCount
        self.sourceRect = sourceRect
    }
}

public struct WindowChanged: Codable, Sendable, Equatable {
    public var streamID: UInt32
    /// Current window, including its frame and title. The window ID changes when a native tab is switched.
    public var window: WindowInfo
    public var isMinimized: Bool
    /// A new `StreamStarted.videoCanvasSize` (the picture grew); nil leaves it as it was.
    public var videoCanvasSize: CGSize?

    public init(streamID: UInt32, window: WindowInfo, isMinimized: Bool, videoCanvasSize: CGSize? = nil) {
        self.streamID = streamID
        self.window = window
        self.isMinimized = isMinimized
        self.videoCanvasSize = videoCanvasSize
    }
}

/// What an `ElementQuery` with a point (`at`) is rooted at.
public enum ElementScope: String, Codable, Sendable, Equatable {
    /// The deepest element under the point (the default).
    case element
    /// The top-level window that holds the element under the point: the whole window's tree, which is how a display
    /// stream, where a point is the only way in, is read as a window.
    case window
}

public struct ElementQuery: Codable, Sendable, Equatable {
    public var maxDepth: UInt32?
    public var maxNodes: UInt32?
    public var at: NormalizedPoint?
    /// `nil` or `true` replaces the stream's element ref cache; `false` performs a lightweight non-caching lookup.
    public var cache: Bool?
    /// Only for display streams with `at`: `window` roots the tree at the window under the point instead of the
    /// deepest element. Optional, so the protocol version stays; a window stream ignores it (it is rooted at its window).
    public var scope: ElementScope?

    public init(maxDepth: UInt32? = nil, maxNodes: UInt32? = nil, at: NormalizedPoint? = nil, cache: Bool? = nil,
                scope: ElementScope? = nil) {
        self.maxDepth = maxDepth
        self.maxNodes = maxNodes
        self.at = at
        self.cache = cache
        self.scope = scope
    }
}

public struct ElementSnapshot: Codable, Sendable, Equatable {
    public var generation: UInt64
    public var nodes: [UIElement]
    public var truncated: Bool

    public init(generation: UInt64, nodes: [UIElement], truncated: Bool) {
        self.generation = generation
        self.nodes = nodes
        self.truncated = truncated
    }
}

public struct UIElement: Codable, Sendable, Equatable {
    public var id: UInt32
    public var parent: UInt32?
    public var role: String
    public var platformRole: String
    public var name: String?
    public var value: String?
    public var identifier: String?
    public var description: String?
    public var frame: CGRect
    public var isEnabled: Bool
    public var isFocused: Bool?
    public var isSelected: Bool?
    public var isChecked: Bool?
    public var isExpanded: Bool?
    public var actions: [ElementAction]

    public init(id: UInt32, parent: UInt32? = nil, role: String, platformRole: String, name: String? = nil,
                value: String? = nil, identifier: String? = nil, description: String? = nil, frame: CGRect,
                isEnabled: Bool, isFocused: Bool? = nil, isSelected: Bool? = nil, isChecked: Bool? = nil,
                isExpanded: Bool? = nil, actions: [ElementAction] = []) {
        self.id = id
        self.parent = parent
        self.role = role
        self.platformRole = platformRole
        self.name = name
        self.value = value
        self.identifier = identifier
        self.description = description
        self.frame = frame
        self.isEnabled = isEnabled
        self.isFocused = isFocused
        self.isSelected = isSelected
        self.isChecked = isChecked
        self.isExpanded = isExpanded
        self.actions = actions
    }
}

public enum ElementAction: Codable, Sendable, Equatable, Hashable {
    case press
    case focus
    case setValue(String)
    case toggle
    case expand
    case collapse
    case select
    case showMenu
    case increment
    case decrement
    case scrollIntoView
}

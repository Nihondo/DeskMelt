@preconcurrency import AVFoundation
import CoreGraphics
import DMFileTransfer
import DMInput
import DMLocalization
import DMProtocol
import Foundation

/// What the shared client needs from the platform it runs on. The macOS app implements it with AppKit (native windows,
/// the keyboard event tap, the menu bar); a future iPadOS app will implement it with UIKit.
@MainActor
public protocol ClientPlatform: AnyObject {
    /// Shown to the server in `hello`.
    var deviceName: String { get }
    /// `LMGetKbdType()` on the Mac; nil where there is no hardware keyboard type.
    var keyboardType: UInt32? { get }
    /// Backing scale of the main display; streams are never captured above it.
    var mainDisplayScale: Double { get }
    /// Nil when the platform does not synchronize the clipboard.
    var clipboard: (any ClipboardAccess)? { get }
    /// Whether its windows can show a video larger than the window (`StreamStarted.videoCanvasSize`), which keeps the
    /// encoder of windows that change size often (the IME's candidates) from starting over with each size.
    var acceptsVideoCanvas: Bool { get }
    /// Whether its windows show the pointer another client moves (`RemoteWindowSession.setRemotePointer`, G-118).
    var drawsRemotePointer: Bool { get }
    /// A local window (or view) for a remote window whose stream has started. `hostKey` (`host:port`) identifies
    /// the server across reconnects and launches. Windows of other systems than macOS bring their own buttons.
    func makeWindow(for started: StreamStarted, hostName: String, hostKey: String,
                    serverPlatform: ServerPlatform) -> any RemoteWindowSession
    /// Shows the remote app's menus while `owner` is the key window (the Mac's menu bar).
    func installMenus(_ menus: [RemoteMenuItem], streamID: UInt32, owner: any RemoteWindowSession,
                      send: @escaping (ControlMessage) -> Void)
    func updateMenus(streamID: UInt32, path: [MenuPathElement], items: [RemoteMenuItem])
    /// A user app launch has presented this window. Desktop platforms can activate it now, without
    /// bringing their server list forward while authentication or launch was still in progress.
    func didPresentAppLaunch(_ session: any RemoteWindowSession)
    /// The icon of a remote app whose windows are shown here (the Mac shows it in the Dock); nil if the server has none.
    func appIconReceived(_ png: Data?, bundleID: String, hostKey: String)
    /// A notification that appeared on the server, with the PNG icon of the app it came from when the server has one.
    /// The default posts a local notification.
    func showRemoteNotification(_ notification: RemoteNotification, icon: Data?, hostKey: String, serverName: String)
}

extension ClientPlatform {
    public var acceptsVideoCanvas: Bool { false }
    public var drawsRemotePointer: Bool { false }
    public func appIconReceived(_ png: Data?, bundleID: String, hostKey: String) {}
    public func didPresentAppLaunch(_ session: any RemoteWindowSession) {}
    public func showRemoteNotification(_ notification: RemoteNotification, icon: Data?, hostKey: String, serverName: String) {
        RemoteNotificationPresenter.shared.post(notification, icon: icon, hostKey: hostKey, serverName: serverName)
    }
}

/// The remote app a window belongs to, so that each remote app can appear as an app of its own (the Mac's Dock
/// proxies). The same app on two servers is two apps.
public struct RemoteAppID: Hashable, Sendable {
    /// `host:port` of the server.
    public let hostKey: String
    /// The bundle ID, or the app's name when it has none.
    public let app: String

    public init(hostKey: String, window: WindowInfo) {
        self.hostKey = hostKey
        app = window.bundleID ?? window.appName
    }

    /// Stable across launches, for naming things kept on disk.
    public var stableKey: String { "\(hostKey)|\(app)" }
}

/// The local pasteboard, for clipboard synchronization.
@MainActor
public protocol ClipboardAccess: AnyObject {
    /// Changes whenever any app changes the pasteboard; reading it does not touch the contents.
    var changeCount: Int { get }
    func read() -> ClipboardContent?
    /// Replaces the contents and returns the new change count, so that the caller recognizes its own write.
    func write(_ content: ClipboardContent) -> Int
}

/// One remote window shown locally. `HostConnection` drives it; the platform decides how it looks.
@MainActor
public protocol RemoteWindowSession: AnyObject {
    var streamID: UInt32 { get }
    var windowID: UInt32 { get }
    var parentStreamID: UInt32? { get }
    /// Whether the window shows the statistics overlay when it is on: a window of its own, not a dialog or the input
    /// method's candidates floating over one (too small; they would be hidden). A child window the iPad shows on a stage
    /// of its own (`ChildStage`) shows them.
    var showsOwnStatistics: Bool { get }
    /// Backing scale of the display the window is on.
    var displayScale: Double { get }
    /// Visible or minimized (not closed by the user).
    var isOpen: Bool { get }
    var isKey: Bool { get }
    /// Whether the server brings the window to the front when it gets its stream again after a reconnect. The key window,
    /// but on the iPad not while the server list is shown or the app is in the background.
    var takesFocusAfterReconnect: Bool { get }
    var videoRenderer: AVSampleBufferVideoRenderer { get }
    /// Pictures are shown on the main queue, after the window changes that came before them: for windows that take
    /// each new size with its first picture (the IME's candidates of a Windows server), which otherwise showed the new
    /// picture scaled into the old size for a moment.
    var showsVideoAfterWindowChanges: Bool { get }

    var onClose: (() -> Void)? { get set }
    /// The window became key; the server brings the remote window to the front.
    var onFocus: (() -> Void)? { get set }
    var onInput: ((InputEvent) -> Void)? { get set }
    /// Size in points of the local window's content.
    var onResize: ((CGSize) -> Void)? { get set }
    var onMinimize: ((Bool) -> Void)? { get set }
    /// The user closes the remote window itself (not just the local view of it).
    var onCloseRemote: (() -> Void)? { get set }
    var onDisplayScaleChange: ((Double) -> Void)? { get set }
    /// The user entered the remote Mac's password from this window's lock message.
    var onUnlock: ((String) -> Void)? { get set }
    /// The user pressed the button of the message over this window (the OK of `WindowStatus.inputBlocked`, the Open
    /// Entire Screen of `WindowStatus.systemDialog`, the Not Now of `WindowStatus.elevatedWindowConsent`).
    var onStatusAction: (() -> Void)? { get set }
    /// The user pressed Allow in the message that asks to control administrator windows and User Account Control prompts
    /// (`WindowStatus.asksForConsent`, W-136).
    var onElevatedConsent: (() -> Void)? { get set }
    /// The software keyboard started (true) or stopped covering part of the window; meanwhile the server reports the
    /// remote caret (`showCaret`).
    var onCaretTracking: ((Bool) -> Void)? { get set }
    /// The window is shown, kept in the background or not watched (protocol 24): the server sends fewer frames, or none,
    /// of a stream that is not shown. Bound again after a reconnect: a window that is not shown says so again.
    var onActivityChange: ((StreamActivity) -> Void)? { get set }
    /// Files were dropped on the window; the position is where, inside the video (protocol 16).
    var onFileDrop: (([URL], NormalizedPoint) -> Void)? { get set }
    /// The user cancels the file transfer with this ID from the progress shown over the window.
    var onCancelTransfer: ((UInt32) -> Void)? { get set }
    /// The user wants a lossless picture of this window (protocol 17); the handler asks the server and reports the PNG.
    var onScreenshotRequest: ((@escaping (Result<URL, ScreenshotError>) -> Void) -> Void)? { get set }
    /// The pointer left the window during a drag that was forwarded to the server, at this point of the video: asks
    /// whether the drag carries files (protocol 16). The answer comes as `dragOutOffered`.
    var onDragOutProbe: ((NormalizedPoint) -> Void)? { get set }
    /// The files of drag `dragID` were dropped locally: the server sends them.
    var onDragOutRequest: ((UInt32) -> Void)? { get set }
    /// The local drag of drag `dragID` ended without a drop: the server cancels its drag.
    var onDragOutEnd: ((UInt32) -> Void)? { get set }

    /// Sends game controllers to this window as controllers (protocol 19); nil while the server has no virtual
    /// controller. Replaced after a reconnect.
    var gamepadOutput: GamepadOutput? { get set }

    func present()
    func close()
    /// Places a dialog's window relative to its parent's, as on the server.
    func attach(to parent: any RemoteWindowSession)
    /// The same remote window on a new stream (after a reconnect).
    func rebind(to started: StreamStarted)
    func apply(_ change: WindowChanged)
    /// The remote app started moving its window under a forwarded drag; the drag moves the local window instead.
    func beginWindowDrag()
    /// A message over the video (reconnecting, locked); nil removes it.
    func showStatus(_ status: WindowStatus?)
    /// The same with a second button, Open Entire Screen, when `canOpenDisplay` (M-20: the lock screen on the main
    /// display). Surfaces that offer no such button keep the default, which drops it.
    func showStatus(_ status: WindowStatus?, canOpenDisplay: Bool)
    func show(_ overlay: OverlayContent)
    func setCursor(_ cursor: CursorImage)
    /// Where the server's pointer is in this window while another client moves it (nil: not here any more), or, on a client
    /// that only controls the server, where its own pointer goes on from (G-118).
    func setRemotePointer(_ position: NormalizedPoint?)
    func setStatisticsVisible(_ isVisible: Bool)
    func setStatisticsCorner(_ corner: OverlayCorner)
    /// Nil removes the Mac's optional inner border. Platforms with one surface at a time need no border.
    func setBorder(_ border: WindowBorderColor?)
    /// Where the remote caret is, in points from the window's top-left corner (nil: unknown), while tracking, and the
    /// size of the text there in points (nil: unknown).
    func showCaret(_ rect: CGRect?, fontSize: Double?)
    /// Progress of a file transfer for this window (nil removes it).
    func showTransfer(_ update: FileTransferUpdate?)
    /// Marks staged outgoing files from an earlier `onFileDrop` handoff as no longer needed.
    func finishFileDrop(_ urls: [URL])
    /// The server's answer to `onDragOutProbe`: the files the remote drag carries (top-level and below), or nil when
    /// it carries none. The window starts dragging them locally.
    func dragOutOffered(dragID: UInt32, items: [FileItem]?)
    /// The files of drag `dragID` have arrived (top-level items in a folder that stays for the caller to move from).
    func dragOutArrived(dragID: UInt32, urls: [URL])
}

/// Windows without a software keyboard over them (the Mac's) never track the caret.
extension RemoteWindowSession {
    public var showsVideoAfterWindowChanges: Bool { false }

    public var takesFocusAfterReconnect: Bool { isKey }

    public func setRemotePointer(_ position: NormalizedPoint?) {}

    public var showsOwnStatistics: Bool { parentStreamID == nil }

    public var onCaretTracking: ((Bool) -> Void)? {
        get { nil }
        set {}
    }

    /// Windows that are always on screen (the Mac's; a minimized one is known to the server) say nothing of their activity.
    public var onActivityChange: ((StreamActivity) -> Void)? {
        get { nil }
        set {}
    }

    public func showCaret(_ rect: CGRect?, fontSize: Double?) {}

    /// Platforms that show no message with a button keep no handler.
    public var onStatusAction: (() -> Void)? {
        get { nil }
        set {}
    }

    public var onElevatedConsent: (() -> Void)? {
        get { nil }
        set {}
    }

    public func showStatus(_ status: WindowStatus?, canOpenDisplay: Bool) {
        showStatus(status)
    }

    /// Sessions that send no game controllers.
    public var gamepadOutput: GamepadOutput? {
        get { nil }
        set {}
    }

    /// Only the Mac client takes file drops for now.
    public var onFileDrop: (([URL], NormalizedPoint) -> Void)? {
        get { nil }
        set {}
    }

    public var onCancelTransfer: ((UInt32) -> Void)? {
        get { nil }
        set {}
    }

    public func showTransfer(_ update: FileTransferUpdate?) {}
    public func finishFileDrop(_ urls: [URL]) {}
    public func setBorder(_ border: WindowBorderColor?) {}

    /// Platforms that take window pictures retain this handler; other platforms ignore it (protocol 17).
    public var onScreenshotRequest: ((@escaping (Result<URL, ScreenshotError>) -> Void) -> Void)? {
        get { nil }
        set {}
    }

    /// Only the Mac client takes files out of a window for now.
    public var onDragOutProbe: ((NormalizedPoint) -> Void)? {
        get { nil }
        set {}
    }

    public var onDragOutRequest: ((UInt32) -> Void)? {
        get { nil }
        set {}
    }

    public var onDragOutEnd: ((UInt32) -> Void)? {
        get { nil }
        set {}
    }

    public func dragOutOffered(dragID: UInt32, items: [FileItem]?) {}
    public func dragOutArrived(dragID: UInt32, urls: [URL]) {}
}

/// A platform-independent color choice for the remote window border.
public enum WindowBorderColor: Sendable, Equatable {
    case accent
    case server(index: Int)
}

/// Why a remote window cannot be used right now.
public enum WindowStatus: Sendable, Equatable {
    /// The connection dropped; DeskMelt is reconnecting.
    case reconnecting
    /// The remote Mac's screen is locked: input reaches its lock screen.
    case locked
    /// The remote computer is locked and cannot be unlocked from here (a Windows lock screen takes no injected input).
    case lockedAtServer
    /// Another user's session is on the remote Mac's display.
    case sessionInactive
    /// The server cannot send this window input (it runs as administrator on a Windows server that does not; W-45).
    /// The user can dismiss it.
    case inputBlocked
    /// The same, on a PC that lets clients control such windows (W-136): asks for the user's consent, which holds until
    /// the connection ends. The user can dismiss it.
    case elevatedWindowConsent
    /// Windows shows a secure desktop (a User Account Control prompt, W-104): no input reaches any window until the
    /// prompt is answered at the PC.
    case secureDesktopAtServer
    /// The same, on a PC that lets clients answer the prompt (W-136): asks for the user's consent.
    case elevatedPromptConsent
    /// The user agreed, and the prompt can be answered on the entire screen, which the button opens. Never shown over an
    /// entire screen.
    case elevatedPromptOnDisplay
    /// A system dialog of another process that no window shows is on the remote Mac's screen (M-21): the button opens
    /// the entire screen that shows it. Never shown over an entire screen.
    case systemDialog

    /// The message has an Allow button (`onElevatedConsent`).
    public var asksForConsent: Bool { self == .elevatedWindowConsent || self == .elevatedPromptConsent }

    public var message: String {
        switch self {
        case .reconnecting: L10n.text("Reconnecting…")
        case .locked: L10n.text("The remote machine is locked.")
        case .lockedAtServer: L10n.text("The remote computer is locked. Unlock it at the computer.")
        case .sessionInactive: L10n.text("The remote machine's session is not active (another user is on its display).")
        case .inputBlocked: L10n.text("This window runs as administrator on the remote PC, so DeskMelt cannot send it keys or clicks, and the close button in its picture does not work. To close it, use Close on Remote Machine in the window list.")
        case .systemDialog: L10n.text("A system dialog is open on the remote Mac. Open the entire screen to answer it.")
        case .secureDesktopAtServer: L10n.text("A security prompt (such as User Account Control) is open on the remote computer. Answer it at the computer.")
        case .elevatedWindowConsent: L10n.text("This window runs as administrator on the remote PC. Allow this device to control administrator windows and User Account Control prompts on that PC until it disconnects?")
        case .elevatedPromptConsent: L10n.text("A security prompt (such as User Account Control) is open on the remote PC. Allow this device to answer such prompts and control administrator windows on that PC until it disconnects?")
        case .elevatedPromptOnDisplay: L10n.text("A security prompt (such as User Account Control) is open on the remote PC. Open the entire screen to answer it.")
        }
    }
}

/// Macs on the network that may run DeskMelt Server (the Mac reads them from the Tailscale CLI).
@MainActor
public protocol PeerProvider: AnyObject {
    var peers: [DiscoveredPeer] { get }
    /// Why the list is empty, e.g. "Tailscale is not running."
    var message: String? { get }
    var isRefreshing: Bool { get }
    func refresh(port: UInt16)
}

public struct DiscoveredPeer: Identifiable, Sendable, Equatable {
    public enum ServerState: Sendable, Equatable {
        case offline
        case checking
        /// DeskMelt Server answers on the port.
        case available
        case unavailable
    }

    /// MagicDNS name, used to connect.
    public var dnsName: String
    public var name: String
    public var serverState: ServerState
    public var id: String { dnsName }

    public init(dnsName: String, name: String, serverState: ServerState) {
        self.dnsName = dnsName
        self.name = name
        self.serverState = serverState
    }
}

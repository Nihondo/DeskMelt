import AppKit
@preconcurrency import AVFoundation
import DMClient
import DMClientUI
import DMFileTransfer
import DMInput
import DMProtocol
import DMTheme
import SwiftUI
import os

/// A local window showing one remote window. The local title bar is transparent, so the remote window's own title bar
/// is what you see (§3 of the development plan). The local close, minimize and zoom buttons sit where the remote ones
/// are: macOS covers those of captured windows with its sharing indicator, whose menu cannot be captured (S13). They
/// act on the remote window: close stops viewing it or presses its close button (`ClientSettings.closeButtonAction`;
/// Option-click always presses it), minimize and zoom are followed by it.
final class RemoteWindowController: NSWindowController, NSWindowDelegate, RemoteWindowSession {
    let serverPlatform: ServerPlatform

    /// The user's key remapping rules for this window's server (the settings' `keyRemap`).
    private var keyRemapRules: () -> [KeyRemapRule] {
        { [serverPlatform] in ClientSettings.shared.keyRemap.rules(for: serverPlatform == .windows ? .windowsServer : .macServer) }
    }
    /// Live resizing is forwarded at most this often; the server throttles again before re-encoding.
    private static let resizeSendInterval: TimeInterval = 0.1

    private(set) var streamID: UInt32
    let parentStreamID: UInt32?
    /// The window this one is a child of (a dialog's, or the IME candidates' of a Windows server).
    private weak var parentController: RemoteWindowController?
    let contentView: RemoteContentView
    private(set) var remoteWindow: WindowInfo
    private var encoding: EncodingProfile
    var onClose: (() -> Void)?
    private var isApplyingRemoteState = false
    /// True only while this window is minimized or restored because the server said so. Separate from
    /// `isApplyingRemoteState`, which every `apply` resets while the minimize animation's nested event loop is still
    /// delivering messages; a reset there made the animation's end look like the user's own action and echoed it.
    private var isApplyingRemoteMinimize = false
    /// Separates server observations from local requests, retaining the M-45 1.5-second echo suppression.
    private var minimizeState = RemoteMinimizeState()
    private var lastResizeSent = Date.distantPast
    /// Last size requested from the server because the remote window did not fit on this screen.
    /// Not repeated, so a remote window that cannot shrink (minimum size) does not cause a loop.
    private var lastFitRequest: CGSize?

    /// Called when this window becomes key, so the server can bring the remote window to the front.
    var onFocus: (() -> Void)?
    /// Sends input for this stream; also used as the keyboard sink while the window is key.
    var onInput: ((InputEvent) -> Void)? {
        didSet {
            contentView.onInput = onInput
            // A new stream after a reconnect: keys typed into the key window must follow it.
            if window?.isKeyWindow == true, let onInput {
                KeyboardForwarder.shared.attach(owner: self, isDisplay: isDisplay, remapRules: keyRemapRules, sink: onInput)
                GamepadForwarder.shared.attach(owner: self, window: windowOptionsOwner.remoteWindow, output: gamepadOutput,
                                               pointer: gamepadPointer, sink: onInput)
            }
        }
    }
    /// Sends game controllers to this window as controllers (protocol 19); nil while the server has no virtual one.
    /// A new stream after a reconnect brings a new one, which the pad of the key window must follow.
    var gamepadOutput: GamepadOutput? {
        didSet {
            if gamepadOutput != oldValue { GamepadForwarder.shared.setOutput(gamepadOutput, owner: self) }
        }
    }
    var onResize: ((CGSize) -> Void)?
    var onMinimize: ((Bool) -> Void)?
    /// How much of the stream this Mac uses (protocol 24): active while any part of the window shows, suspended while it is
    /// hidden (covered by other windows, on another Space, the app hidden, the screen asleep, minimized). Bound again
    /// after a reconnect: a window that is not shown says so again. Dialogs follow their window on the server.
    var onActivityChange: ((StreamActivity) -> Void)? {
        didSet { if activity != .active { onActivityChange?(activity) } }
    }
    private(set) var activity = StreamActivity.active
    /// The window moved to a display with another backing scale; the server never captures above it.
    var onDisplayScaleChange: ((Double) -> Void)?
    var onUnlock: ((String) -> Void)?
    var onStatusAction: (() -> Void)?
    var onElevatedConsent: (() -> Void)?
    var onCloseRemote: (() -> Void)?
    /// Files dropped on the video, with where (protocol 16).
    var onFileDrop: (([URL], NormalizedPoint) -> Void)? {
        didSet { contentView.onFileDrop = onFileDrop }
    }
    var onCancelTransfer: ((UInt32) -> Void)? {
        didSet { contentView.onCancelTransfer = onCancelTransfer }
    }
    /// The server should report the remote caret (the text being composed with the local input method is shown there).
    var onCaretTracking: ((Bool) -> Void)? {
        // Bound after the window is made (and after a reconnect).
        didSet { if isLocalInputEnabled { onCaretTracking?(true) } }
    }
    /// Asks the server for a lossless picture of the window (protocol 17).
    var onScreenshotRequest: ((@escaping (Result<URL, ScreenshotError>) -> Void) -> Void)?
    var onDragOutProbe: ((NormalizedPoint) -> Void)? {
        didSet { contentView.onDragOutProbe = onDragOutProbe }
    }
    var onDragOutRequest: ((UInt32) -> Void)? {
        didSet { contentView.onDragOutRequest = onDragOutRequest }
    }
    var onDragOutEnd: ((UInt32) -> Void)? {
        didSet { contentView.onDragOutEnd = onDragOutEnd }
    }
    private let hostName: String
    /// The server's `HostConnection.hostKey` (`host:port`); empty in tests that make a window without one.
    let hostKey: String
    /// The message over the video; while there is one, the remote window cannot be reached.
    private var status: WindowStatus?
    /// Covers macOS's sharing indicator around the remote buttons, in the window's own color, behind the local buttons.
    private let buttonBackground = NSView()
    private var unlockSheet: NSWindow?
    private var border: WindowBorderColor?
    private var borderCornerRadius: CGFloat = 10
    /// Above other apps' windows (`setPinned`).
    private var isPinnedForGroup = false
    var isPinned: Bool {
        get { windowOptionsOwner.isPinnedForGroup }
        set { windowOptionsOwner.isPinnedForGroup = newValue }
    }
    /// Translucent while not key (`setGhostedWhenInactive`).
    private var isGhostedForGroup = false
    var isGhostedWhenInactive: Bool {
        get { windowOptionsOwner.isGhostedForGroup }
        set { windowOptionsOwner.isGhostedForGroup = newValue }
    }
    /// A dialog shares the appearance of its top-level remote window.
    var windowOptionsOwner: RemoteWindowController { parentController?.windowOptionsOwner ?? self }
    /// Typing goes through this Mac's input method (`setLocalInput`).
    var isLocalInputEnabled = false

    var displayScale: Double { Double(window?.backingScaleFactor ?? 2) }

    var windowID: UInt32 { remoteWindow.windowID }
    /// A whole display: a standard title bar over the video, no remote buttons, and the remote side never resizes.
    private var isDisplay: Bool { remoteWindow.isDisplay }
    /// The local title bar.
    private enum TitleBar {
        /// Transparent, with the local close, minimize and zoom buttons over the remote ones (Mac servers).
        case overRemoteButtons
        /// A standard title bar above the video: displays, and windows of other systems, whose own title bar and
        /// buttons are part of the video.
        case standard
        /// None, for windows of other systems (`WindowsTitleBar.windowsOnly`): only their own title bar shows.
        case hidden
    }
    private let titleBar: TitleBar
    var isOpen: Bool { window?.isVisible == true || window?.isMiniaturized == true }
    var isKey: Bool { window?.isKeyWindow == true }
    var videoRenderer: AVSampleBufferVideoRenderer { contentView.displayLayer.sampleBufferRenderer }
    /// The IME's candidates and dialogs of other systems take their new size with its first picture.
    var showsVideoAfterWindowChanges: Bool { window is UntitledWindow }

    init(started: StreamStarted, hostName: String, hostKey: String = "", serverPlatform: ServerPlatform) {
        self.serverPlatform = serverPlatform
        self.hostKey = hostKey
        streamID = started.streamID
        parentStreamID = started.parentStreamID
        remoteWindow = started.window
        encoding = started.encoding
        self.hostName = hostName
        let size = started.window.frame.size
        let isDisplay = started.window.isDisplay
        titleBar = isDisplay ? .standard
            : serverPlatform.hasMacWindowButtons ? .overRemoteButtons
            : ClientSettings.shared.windowsTitleBar == .windowsOnly ? .hidden : .standard
        let contentSize = isDisplay ? Self.initialDisplaySize(size) : size
        contentView = RemoteContentView(frame: NSRect(origin: .zero, size: contentSize))
        let contentRect = NSRect(origin: .zero, size: contentSize)
        let window: NSWindow
        if started.parentStreamID != nil, !serverPlatform.hasMacWindowButtons {
            // Dialogs and IME candidates of other systems draw their own title bar, if any; a local one hid the text
            // being typed under the candidates.
            window = UntitledWindow(contentRect: contentRect, styleMask: [.borderless], backing: .buffered, defer: false)
            window.hasShadow = true
            // Clear until the video comes and wherever it does not reach while the window changes size: the IME's
            // candidates come and go with each conversion, and black there flickered over the text.
            window.isOpaque = false
            window.backgroundColor = .clear
            contentView.layer?.backgroundColor = .clear
        } else {
            window = NSWindow(contentRect: contentRect,
                              styleMask: titleBar == .standard ? [.titled, .closable, .miniaturizable, .resizable]
                                  : [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
                              backing: .buffered, defer: false)
        }
        if titleBar != .overRemoteButtons {
            if isDisplay {
                window.contentAspectRatio = size
                window.collectionBehavior.insert(.fullScreenPrimary)
            }
            // The top of the video is the remote menu bar or the remote window's own title bar, which takes its
            // clicks and drags itself.
            contentView.hasTitleBarStrip = false
        }
        if titleBar != .standard {
            window.titlebarAppearsTransparent = true
            window.titleVisibility = .hidden
            window.titlebarSeparatorStyle = .none
        }
        if titleBar == .hidden {
            // Still a titled window, so that it resizes, minimizes and has the system's corners and shadow; the remote
            // window's own buttons minimize/maximize it; its close button follows the local close setting.
            for button in [NSWindow.ButtonType.closeButton, .miniaturizeButton, .zoomButton] {
                window.standardWindowButton(button)?.isHidden = true
            }
        }
        window.subtitle = hostName
        window.isReleasedWhenClosed = false
        window.contentView = contentView
        window.center()
        super.init(window: window)
        window.delegate = self
        updateTitle()
        if titleBar == .overRemoteButtons { matchWindowButtons(to: started.window.closeButtonOrigin) }
        // A titled window without a toolbar.
        if titleBar == .hidden, #available(macOS 26, *) { borderCornerRadius = 16 }
        takeCloseButton()
        contentView.videoCanvasSize = started.videoCanvasSize
        contentView.videoAspectSize = size
        updateRemoteCloseButton()
        contentView.onRemoteCloseButton = { [weak self] modifiers in
            guard let self, self.shouldStopViewing(isOptionClick: modifiers.contains(.option)) else { return }
            self.close()
        }
        contentView.onUnlockRequest = { [weak self] in self?.presentUnlockSheet() }
        contentView.onStatusAction = { [weak self] in self?.onStatusAction?() }
        contentView.onElevatedConsent = { [weak self] in self?.onElevatedConsent?() }
        applyDefaultOptions()
    }

    /// Starts the window with the input method the settings say (a child window then takes its parent's in
    /// `attach(to:)`). Keeping on top and fading are never defaults.
    private func applyDefaultOptions() {
        if ClientSettings.shared.usesLocalInputMethod { setLocalInput(true) }
    }

    func present() {
        if window?.isMiniaturized == true { window?.deminiaturize(nil) }
        showWindow(nil)
    }

    /// A display scaled down to 90% of the main screen's visible area, if it is larger.
    private static func initialDisplaySize(_ size: CGSize) -> CGSize {
        guard let visible = NSScreen.main?.visibleFrame else { return size }
        let bounds = visible.insetBy(dx: visible.width * 0.05, dy: visible.height * 0.05)
        guard size.width > bounds.width || size.height > bounds.height else { return size }
        return AVMakeRect(aspectRatio: size, insideRect: bounds).size
    }

    override func showWindow(_ sender: Any?) {
        if let window, !window.isVisible, isDisplay {
            window.center()
        } else if let window, !window.isVisible, parentStreamID == nil, let screen = window.screen ?? NSScreen.main {
            // A remote window taller than this screen is shrunk to fit (resizable windows lose height).
            window.setFrame(window.constrainFrameRect(window.frame, to: screen), display: false)
            window.center()
        }
        super.showWindow(sender)
        if parentStreamID == nil { RemoteWindowHint.showIfNeeded(over: self) }
        guard !isDisplay else { return }
        updateButtonBackground()
        fitRemoteWindowToLocalSize()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    /// The same remote window on a new stream (after a reconnect).
    func rebind(to started: StreamStarted) {
        contentView.resetRemoteCloseInput()
        contentView.remotePointer = nil
        streamID = started.streamID
        encoding = started.encoding
        contentView.videoCanvasSize = started.videoCanvasSize
        showStatus(nil)
        if isLocalInputEnabled { onCaretTracking?(true) }
        apply(WindowChanged(streamID: started.streamID, window: started.window, isMinimized: window?.isMiniaturized ?? false))
    }

    /// A message over the video, e.g. while reconnecting; nil removes it.
    func showStatus(_ status: WindowStatus?) {
        showStatus(status, canOpenDisplay: false)
    }

    func showStatus(_ status: WindowStatus?, canOpenDisplay: Bool) {
        if self.status != status { contentView.cancelRemoteClosePress() }
        self.status = status
        contentView.showStatus(status, canOpenDisplay: canOpenDisplay)
        if status != .locked, let unlockSheet { window?.endSheet(unlockSheet) }
    }

    /// Asks for the remote Mac's password in a sheet on this window.
    private func presentUnlockSheet() {
        guard let window, unlockSheet == nil else { return }
        let sheet = NSWindow(contentViewController: NSHostingController(rootView: UnlockView(
            serverName: hostName,
            unlock: { [weak self] password in self?.onUnlock?(password) },
            close: { [weak self] in
                guard let self, let sheet = self.unlockSheet else { return }
                self.window?.endSheet(sheet)
            })))
        unlockSheet = sheet
        window.beginSheet(sheet) { [weak self] _ in self?.unlockSheet = nil }
    }

    /// Places a dialog's window where the server shows it relative to its parent window, and attaches it.
    func attach(to parent: any RemoteWindowSession) {
        guard let parent = parent as? RemoteWindowController, let window, let parentWindow = parent.window else { return }
        parentController = parent
        placeOnParent()
        parentWindow.addChildWindow(window, ordered: .above)
        applyOptions()
        // A dialog or an IME's candidate window starts as its parent types, not with the default for new windows
        // (`applyDefaultOptions` ran before the parent was known).
        if isLocalInputEnabled != parent.isLocalInputEnabled { setLocalInput(parent.isLocalInputEnabled) }
    }

    /// Puts this window's video where the server shows it relative to the parent's video, below the title bars that
    /// windows of other systems have here (the IME's candidates move with the text as it is typed).
    private func placeOnParent() {
        guard let parent = parentController, let window, let parentWindow = parent.window,
              let parentView = parentWindow.contentView, let content = window.contentView?.frame,
              parent.remoteWindow.frame.width > 0 else { return }
        let parentContent = parentWindow.convertToScreen(parentView.frame)
        let scale = parentContent.width / parent.remoteWindow.frame.width
        let left = parentContent.minX + (remoteWindow.frame.minX - parent.remoteWindow.frame.minX) * scale
        let top = parentContent.maxY - (remoteWindow.frame.minY - parent.remoteWindow.frame.minY) * scale
        window.setFrameTopLeftPoint(NSPoint(x: left, y: top + window.frame.height - content.height))
    }

    /// Applies a change made on the server: size (keeping the top-left corner), title and minimized state, and for a
    /// child window its place on the parent.
    func apply(_ change: WindowChanged) {
        guard let window else { return }
        defer { placeOnParent() }
        if change.window.windowID != remoteWindow.windowID || change.window.processID != remoteWindow.processID
            || change.window.frame != remoteWindow.frame {
            contentView.cancelRemoteClosePress()
        }
        let buttonsChanged = change.window.closeButtonOrigin != remoteWindow.closeButtonOrigin
            || change.window.buttonBackground != remoteWindow.buttonBackground
        if titleBar == .overRemoteButtons, change.window.closeButtonOrigin != remoteWindow.closeButtonOrigin {
            matchWindowButtons(to: change.window.closeButtonOrigin)
            takeCloseButton()
        }
        remoteWindow = change.window
        updateRemoteCloseButton()
        if buttonsChanged { updateButtonBackground() }
        updateTitle()
        isApplyingRemoteState = true
        defer { isApplyingRemoteState = false }
        minimizeState.receive(change.isMinimized, at: Date.timeIntervalSinceReferenceDate)
        // A report that disagrees with a request the server has not answered yet is the old state: ignore it.
        if let target = minimizeState.remoteTarget, target != window.isMiniaturized {
            // The minimize animation runs a nested event loop; start it on its own, not inside message handling.
            DispatchQueue.main.async { [weak self] in
                guard let self, let window = self.window, let isMinimized = self.minimizeState.remoteTarget,
                      window.isMiniaturized != isMinimized else { return }
                let wasApplying = self.isApplyingRemoteMinimize
                self.isApplyingRemoteMinimize = true
                if isMinimized { window.miniaturize(nil) } else { window.deminiaturize(nil) }
                self.isApplyingRemoteMinimize = wasApplying
            }
        }
        let size = change.window.frame.size
        if let canvas = change.videoCanvasSize { contentView.videoCanvasSize = canvas }
        contentView.videoAspectSize = size
        if isDisplay {
            window.contentAspectRatio = size
            return
        }
        guard !window.inLiveResize, !Self.isSameSize(size, localContentSize) else { return }
        var frame = window.frameRect(forContentRect: NSRect(origin: .zero, size: size))
        frame.origin = NSPoint(x: window.frame.minX, y: window.frame.maxY - frame.height)
        if let screen = window.screen {
            frame = window.constrainFrameRect(frame, to: screen)
        }
        window.setFrame(frame, display: true)
        fitRemoteWindowToLocalSize()
    }

    func showCaret(_ rect: CGRect?, fontSize: Double?) {
        contentView.remoteFontSize = fontSize.map { CGFloat($0) }
        contentView.remoteCaret = rect
    }

    func showTransfer(_ update: FileTransferUpdate?) {
        contentView.showTransfer(update)
    }

    func dragOutOffered(dragID: UInt32, items: [FileItem]?) {
        contentView.dragOutOffered(dragID: dragID, items: items)
    }

    func dragOutArrived(dragID: UInt32, urls: [URL]) {
        contentView.dragOutArrived(dragID: dragID, urls: urls)
    }

    func beginWindowDrag() {
        contentView.beginWindowDrag()
    }

    /// Title bar styles and where macOS puts the close button with each (measured on macOS 27, from the top-left).
    private static let buttonPlacements: [(style: NSWindow.ToolbarStyle?, origin: CGPoint)] = [
        (nil, CGPoint(x: 9, y: 9)), (.unifiedCompact, CGPoint(x: 12, y: 13)), (.unified, CGPoint(x: 19, y: 19)),
    ]

    /// Puts the local close, minimize and zoom buttons where the remote ones are (a toolbar window such as Finder's has
    /// them further in) by giving the window the title bar style with the nearest placement: an empty, transparent
    /// toolbar moves them as macOS does for the remote window, which moving the buttons by hand could not keep up with.
    private func matchWindowButtons(to origin: CGPoint?) {
        guard let window else { return }
        let target = origin ?? Self.buttonPlacements[0].origin
        let style = Self.buttonPlacements.min {
            hypot($0.origin.x - target.x, $0.origin.y - target.y) < hypot($1.origin.x - target.x, $1.origin.y - target.y)
        }?.style
        if let style {
            if window.toolbar == nil { window.toolbar = NSToolbar() }
            window.toolbarStyle = style
        } else {
            window.toolbar = nil
        }
        // AppKit's compositor owns the outer mask (the frame layer reports a zero radius).
        // Initial radii by title bar style; visual calibration on macOS 26/27 is still pending (Phase 12 plan).
        if #available(macOS 26, *) {
            borderCornerRadius = style == .unified ? 26 : style == .unifiedCompact ? 20 : 16
        } else {
            borderCornerRadius = 10
        }
        updateBorder()
        Logger(subsystem: "com.dmng.deskmelt", category: "window")
            .info("remote close button at \(String(describing: origin), privacy: .public): toolbar style \(String(describing: style), privacy: .public)")
    }

    /// The close button closes this window only. AppKit's own action closes all of DeskMelt's windows on an Option-click,
    /// the servers window too, and SwiftUI quits the app when that one (its only `Window` scene) closes.
    private func takeCloseButton() {
        guard let close = window?.standardWindowButton(.closeButton) else { return }
        close.target = self
        close.action = #selector(closeButtonPressed(_:))
    }

    @objc private func closeButtonPressed(_ sender: Any?) {
        guard let window, windowShouldClose(window) else { return }
        window.close()
    }

    /// A rounded background in the color the server sampled next to the indicator, as wide as the indicator (about
    /// 12 pt beyond the outer buttons, 26 pt high), behind the local buttons.
    private func updateButtonBackground() {
        guard let window, let close = window.standardWindowButton(.closeButton),
              let zoom = window.standardWindowButton(.zoomButton), let container = close.superview else { return }
        guard let color = remoteWindow.buttonBackground else {
            buttonBackground.removeFromSuperview()
            return
        }
        container.layoutSubtreeIfNeeded()
        let height: CGFloat = 26
        buttonBackground.frame = CGRect(x: close.frame.midX - 12, y: close.frame.midY - height / 2,
                                        width: zoom.frame.midX - close.frame.midX + 24, height: height)
        buttonBackground.wantsLayer = true
        buttonBackground.layer?.backgroundColor = CGColor(srgbRed: color.red, green: color.green, blue: color.blue, alpha: 1)
        buttonBackground.layer?.cornerRadius = height / 2
        buttonBackground.autoresizingMask = [.maxXMargin, container.isFlipped ? .maxYMargin : .minYMargin]
        if buttonBackground.superview !== container {
            container.addSubview(buttonBackground, positioned: .below, relativeTo: close)
        }
    }

    private var localContentSize: CGSize {
        guard let window else { return .zero }
        return window.contentRect(forFrameRect: window.frame).size
    }

    /// When the local window had to be smaller than the remote one (it did not fit on this screen), resizes the
    /// remote window to match, so that the video fills the window and clicks land where they appear.
    private func fitRemoteWindowToLocalSize() {
        let local = localContentSize
        guard !Self.isSameSize(local, remoteWindow.frame.size), lastFitRequest.map({ !Self.isSameSize($0, local) }) ?? true else { return }
        lastFitRequest = local
        onResize?(local)
    }

    private static func isSameSize(_ a: CGSize, _ b: CGSize) -> Bool {
        abs(a.width - b.width) < 1 && abs(a.height - b.height) < 1
    }

    func setCursor(_ cursor: CursorImage) {
        guard let image = NSImage(data: cursor.png) else { return }
        image.size = cursor.size
        contentView.remoteCursor = NSCursor(image: image, hotSpot: cursor.hotSpot)
    }

    func setRemotePointer(_ position: NormalizedPoint?) {
        contentView.remotePointer = position
    }

    func setStatisticsVisible(_ isVisible: Bool) {
        contentView.isStatisticsVisible = isVisible
    }

    func setStatisticsCorner(_ corner: OverlayCorner) {
        contentView.statisticsCorner = corner
    }

    func setBorder(_ border: WindowBorderColor?) {
        self.border = border
        updateBorder()
    }

    private func updateBorder() {
        let color: NSColor? = switch border {
        case .accent: NSColor(DeskMeltTheme.brand)
        case .server(let index): NSColor(DeskMeltTheme.serverColors[index])
        case nil: nil
        }
        let corners: CACornerMask = titleBar == .standard ? [.layerMinXMinYCorner, .layerMaxXMinYCorner]
            : [.layerMinXMinYCorner, .layerMaxXMinYCorner, .layerMinXMaxYCorner, .layerMaxXMaxYCorner]
        contentView.setBorder(color: color, cornerRadius: titleBar == .standard ? 10 : borderCornerRadius, maskedCorners: corners)
    }

    func show(_ overlay: OverlayContent) {
        contentView.showOverlay(overlay)
    }

    private func updateTitle() {
        window?.title = remoteWindow.title.isEmpty ? remoteWindow.appName : "\(remoteWindow.appName) — \(remoteWindow.title)"
    }

    // MARK: NSWindowDelegate

    private func updateRemoteCloseButton() {
        contentView.remoteCloseButtonBounds = serverPlatform == .windows && !isDisplay && parentStreamID == nil
            ? remoteWindow.closeButtonBounds : nil
    }

    /// The close button closes only this window, or, if the settings say so or with Option, the remote window (its app
    /// may ask to save first); the stream ending then closes this one. While the remote window cannot be reached
    /// (reconnecting, locked), only this window closes. Option-clicking another window's close button would close all
    /// of DeskMelt's windows; this one stays.
    func windowShouldClose(_ sender: NSWindow) -> Bool {
        let event = NSApp.currentEvent
        let isOptionClick = event.map { [.leftMouseDown, .leftMouseUp].contains($0.type) && $0.modifierFlags.contains(.option) } ?? false
        if isOptionClick, let clicked = event?.window, clicked !== sender { return false }
        // The remote close is asked for after AppKit has its answer: whatever the connection does with it must not close
        // this window inside `windowShouldClose` (review of f1bbcef..f1c51b2, 2026-12-04).
        return shouldStopViewing(isOptionClick: isOptionClick) { DispatchQueue.main.async { [weak self] in self?.closeRemote() } }
    }

    /// True when the close button only stops viewing; otherwise `closeRemote` (by default `closeRemote()` at once) asks
    /// the remote window to close.
    private func shouldStopViewing(isOptionClick: Bool, closeRemote: (() -> Void)? = nil) -> Bool {
        let action = WindowCloseAction.resolve(requested: ClientSettings.shared.closeButtonAction, isReachable: canCloseRemote,
                                               isForced: isOptionClick)
        guard action == .closeRemote else { return true }
        if let closeRemote { closeRemote() } else { self.closeRemote() }
        return false
    }

    /// The remote window can be reached: not a display, not locked or reconnecting.
    private var canCloseRemote: Bool { !isDisplay && status == nil && onCloseRemote != nil }

    /// Asks the remote window to close (its app may ask to save first); the stream ending then closes this one. False
    /// when it cannot be reached: a display, or the remote window is locked or reconnecting.
    @discardableResult
    func closeRemote() -> Bool {
        guard canCloseRemote, let onCloseRemote else { return false }
        onCloseRemote()
        return true
    }

    func windowDidBecomeKey(_ notification: Notification) {
        applyLocalInputPolicy()
        applyOptions()
        RemoteWindowOptions.shared.becameKey(self)
        onFocus?()
        guard let onInput else { return }
        KeyboardForwarder.shared.attach(owner: self, isDisplay: isDisplay, remapRules: keyRemapRules, sink: onInput)
        // Game controllers follow the keys, with the profile of the window's app (a dialog's parent).
        GamepadForwarder.shared.attach(owner: self, window: windowOptionsOwner.remoteWindow, output: gamepadOutput,
                                       pointer: gamepadPointer, sink: onInput)
    }

    /// Where the pad's clicks and wheel act in this window (G-97).
    private var gamepadPointer: () -> NormalizedPoint? {
        { [weak contentView] in contentView?.gamepadPointerPosition() }
    }

    func windowDidResignKey(_ notification: Notification) {
        contentView.cancelRemoteClosePress()
        // Once the key window has settled: a dialog of this window taking over must not ghost it.
        DispatchQueue.main.async { [weak self] in self?.applyOptions() }
        // Another remote window taking over publishes its own state in `windowDidBecomeKey`.
        RemoteWindowOptions.shared.publish(from: nil)
        KeyboardForwarder.shared.detach(owner: self)
        GamepadForwarder.shared.detach(owner: self)
        RemoteMenuBuilder.shared.uninstall(owner: self)
    }

    func windowDidResize(_ notification: Notification) {
        guard let window, !isApplyingRemoteState, !isDisplay else { return }
        // Dragging an edge sends at most every `resizeSendInterval` (the end is sent by windowDidEndLiveResize);
        // zooming, tiling and other one-step changes are sent at once.
        if window.inLiveResize {
            guard Date().timeIntervalSince(lastResizeSent) >= Self.resizeSendInterval else { return }
        }
        lastResizeSent = Date()
        onResize?(window.contentRect(forFrameRect: window.frame).size)
    }

    func windowDidEndLiveResize(_ notification: Notification) {
        guard let window, !isDisplay else { return }
        lastResizeSent = Date()
        onResize?(window.contentRect(forFrameRect: window.frame).size)
    }

    /// A window is shown when any part of it is visible and it is not minimized; the minimized state is looked at itself, not
    /// left to what `occlusionState` says of a window in the Dock.
    static func activity(for occlusionState: NSWindow.OcclusionState, isMiniaturized: Bool = false) -> StreamActivity {
        !isMiniaturized && occlusionState.contains(.visible) ? .active : .suspended
    }

    func windowDidChangeOcclusionState(_ notification: Notification) {
        updateActivity()
    }

    private func updateActivity() {
        // A dialog follows its window: the server applies the window's activity to it.
        guard let window, parentStreamID == nil else { return }
        let newActivity = Self.activity(for: window.occlusionState, isMiniaturized: window.isMiniaturized)
        guard newActivity != activity else { return }
        activity = newActivity
        onActivityChange?(newActivity)
    }

    func windowDidMiniaturize(_ notification: Notification) {
        updateActivity()
        sendMinimize(true)
    }

    func windowDidDeminiaturize(_ notification: Notification) {
        updateActivity()
        sendMinimize(false)
    }

    private func sendMinimize(_ isMinimized: Bool) {
        guard !isApplyingRemoteMinimize, !isDisplay,
              minimizeState.request(isMinimized, at: Date.timeIntervalSinceReferenceDate) else { return }
        onMinimize?(isMinimized)
    }

    func windowDidChangeBackingProperties(_ notification: Notification) {
        contentView.cancelRemoteClosePress()
        onDisplayScaleChange?(displayScale)
    }

    /// Keeps the controller (and with it the window and view) alive until the current event has been handled:
    /// windows are also closed from code (reconnect timeouts, the server closing a window) while AppKit may be
    /// delivering mouse events to them.
    override func close() {
        super.close()
        let retained = self
        DispatchQueue.main.async { withExtendedLifetime(retained) {} }
    }

    func windowWillClose(_ notification: Notification) {
        let parent = parentController
        DispatchQueue.main.async { [weak parent] in parent?.applyOptions() }
        contentView.tearDown()
        KeyboardForwarder.shared.detach(owner: self)
        GamepadForwarder.shared.detach(owner: self)
        RemoteMenuBuilder.shared.uninstall(owner: self)
        DockProxyManager.shared.unregister(self)
        RemoteWindowOptions.shared.closed(self)
        onClose?()
    }
}

/// A child window without a title bar. Borderless windows cannot become key by default, but a dialog's keys go to it.
private final class UntitledWindow: NSWindow {
    override var canBecomeKey: Bool { true }
    override var canBecomeMain: Bool { true }
}

/// The hint of the first remote window (G-76, `OnboardingHint.windowFirstOpen`): a popover at the top of the window that
/// points to the DeskMelt menu and opens the shortcut sheet. Shown once, then remembered in `ClientSettings.seenHints`.
@MainActor
enum RemoteWindowHint {
    private static var popover: NSPopover?

    static var isSuppressed: Bool {
        let process = ProcessInfo.processInfo
        return process.arguments.contains(OnboardingRule.suppressArgument) || process.environment["XCTestConfigurationFilePath"] != nil
    }

    static func showIfNeeded(over controller: RemoteWindowController) {
        let settings = ClientSettings.shared
        guard !isSuppressed, popover == nil,
              let hint = OnboardingRule.hint(for: .windowOpened, seenHints: settings.seenHints) else { return }
        // Once the window has its place on the screen. The hint counts as seen only when it is shown: a window closed
        // within this time leaves it for the next one.
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.6) { [weak controller] in
            guard Self.popover == nil, let view = controller?.window?.contentView, controller?.window?.isVisible == true,
                  OnboardingRule.hint(for: .windowOpened, seenHints: settings.seenHints) == hint else { return }
            settings.seenHints = OnboardingRule.marking(hint, seen: settings.seenHints)
            let popover = NSPopover()
            popover.behavior = .transient
            popover.contentViewController = NSHostingController(rootView: HintCallout(hint: hint, onShowShortcuts: {
                Self.popover?.close()
                DockProxyManager.shared.commands.showShortcuts()
            }, onDismiss: { Self.popover?.close() }))
            popover.delegate = PopoverCloser.shared
            Self.popover = popover
            let y = view.isFlipped ? view.bounds.minY + 24 : view.bounds.maxY - 24
            popover.show(relativeTo: NSRect(x: view.bounds.midX - 1, y: y - 1, width: 2, height: 2), of: view, preferredEdge: .minY)
        }
    }

    @MainActor private final class PopoverCloser: NSObject, NSPopoverDelegate {
        static let shared = PopoverCloser()
        func popoverDidClose(_ notification: Notification) {
            RemoteWindowHint.popover = nil
        }
    }
}

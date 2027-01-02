@preconcurrency import AVFoundation
import DMClient
import DMFileTransfer
import DMInput
import DMLocalization
import DMProtocol
import Observation
import UIKit

/// One remote window on this device, the counterpart of the Mac's `RemoteWindowController`. `HostConnection` drives
/// it; `WindowStage` decides when it is on screen and `StageView` shows its canvas and state.
@MainActor @Observable
final class RemoteSurface: RemoteWindowSession {
    /// Size changes of the stage are sent at most this often (rotation and Split View report several sizes). A stage
    /// smaller than `RemoteSizeLedger.minimumStage` asks for nothing.
    private static let resizeDelay = RemoteSizeLedger.settleDelay

    private(set) var streamID: UInt32
    let parentStreamID: UInt32?
    /// A Mac server's child window with a title bar of its own (a settings window, an Open panel): it gets a stage of its
    /// own instead of floating over its window (`ChildStage`, I-60). Decided when its stream starts; with the controls only
    /// (I-72) every child floats.
    private(set) var isStaged: Bool
    private(set) var remoteWindow: WindowInfo
    let hostName: String
    let hostKey: String
    /// Names the remote computer in the window options.
    let serverPlatform: ServerPlatform
    private(set) var status: WindowStatus?
    /// The status has Open Entire Screen beside its own button (M-20: the lock screen on the main display).
    private(set) var canOpenDisplay = false
    private(set) var overlay = OverlayContent()
    private(set) var showsStatistics = true
    private(set) var statisticsCorner: OverlayCorner = .bottomLeading
    private(set) var children: [RemoteSurface] = []
    /// Changes when the video moves on the stage; the window buttons and the dialogs are placed after it.
    private(set) var layoutRevision = 0
    /// Whether the video is zoomed in from showing the whole window; the menu's Show Whole Window follows it. Only a change
    /// of this is observed (the layout revision changes with every move of the video).
    private(set) var isZoomedIn = false
    var sizeMode: WindowSizeMode {
        didSet {
            guard sizeMode != oldValue else { return }
            canvas.sizeMode = sizeMode
            switch sizeMode {
            case .keep: restoreRemoteSize()
            // The stage's size does not change, so the canvas would not report it again.
            case .fit: fitToStage()
            }
        }
    }

    @ObservationIgnored let canvas: RemoteCanvasView
    @ObservationIgnored private(set) weak var parent: RemoteSurface?
    /// A child that floats (not `isStaged`): the stage it floats over, chosen when it opened (`WindowStage.add`). Its
    /// parent's, or a child of its parent's on a stage of its own that was shown then: the server makes every child of
    /// a window its window's, even a menu of that window's settings window.
    @ObservationIgnored weak var overlayHost: RemoteSurface?
    /// The settings window it floated over before the controls had the screen to themselves (`WindowStage.enterControlsOnly`).
    @ObservationIgnored weak var stagedHost: RemoteSurface?
    @ObservationIgnored private weak var stage: WindowStage?
    /// What was asked of the remote window's size and what to restore when it stops being sized for this device. The
    /// last size asked is not repeated, so a remote window that cannot shrink does not cause a loop.
    @ObservationIgnored private var sizes: RemoteSizeLedger
    /// Fits again when the app becomes active: sizes seen while it was not are not sent.
    @ObservationIgnored private var activationObserver: NSObjectProtocol?
    @ObservationIgnored private var resizeTask: Task<Void, Never>?
    @ObservationIgnored private var isClosed = false
    @ObservationIgnored private var isRemoteMinimized = false

    private(set) var isDropTargeted = false
    let transferList = TransferList()
    @ObservationIgnored private let outgoingStaging = OutgoingStagingStore()
    @ObservationIgnored var onClose: (() -> Void)?
    @ObservationIgnored var onFocus: (() -> Void)?
    @ObservationIgnored var onInput: ((InputEvent) -> Void)? {
        didSet { canvas.onInput = onInput }
    }
    @ObservationIgnored var onResize: ((CGSize) -> Void)?
    @ObservationIgnored var onMinimize: ((Bool) -> Void)?
    /// What the stage does with the window (`WindowStage.updateActivities`): shown, behind another window or the server
    /// list, or the app is in the background. Bound again after a reconnect: a window that is not shown says so again.
    @ObservationIgnored var onActivityChange: ((StreamActivity) -> Void)? {
        didSet { if activity != .active { onActivityChange?(activity) } }
    }
    private(set) var activity = StreamActivity.active
    /// Whether this window has told the server its activity. A child starts with its window's on the server, whatever
    /// it is here, so a child that is told its own (`WindowStage.updateActivities`) always tells the first one.
    @ObservationIgnored private(set) var hasToldActivity = false
    @ObservationIgnored var onDisplayScaleChange: ((Double) -> Void)?
    @ObservationIgnored var onUnlock: ((String) -> Void)?
    @ObservationIgnored var onStatusAction: (() -> Void)?
    @ObservationIgnored var onElevatedConsent: (() -> Void)?
    /// Bound again after a reconnect: a keyboard that is still up asks for the caret on the new stream.
    @ObservationIgnored var onCaretTracking: ((Bool) -> Void)? {
        didSet { if canvas.obscuredBottom > 0 { onCaretTracking?(true) } }
    }
    @ObservationIgnored var onCloseRemote: (() -> Void)?
    @ObservationIgnored var onScreenshotRequest: ((@escaping (Result<URL, ScreenshotError>) -> Void) -> Void)?
    @ObservationIgnored var onFileDrop: (([URL], NormalizedPoint) -> Void)?
    @ObservationIgnored var onCancelTransfer: ((UInt32) -> Void)?
    /// Invalidates a picture taken from an earlier stream or connection state.
    @ObservationIgnored private(set) var pictureRevision: UInt64 = 0
    /// Sends game controllers to this window as controllers (protocol 19); nil while the server has no virtual one.
    /// A new stream after a reconnect brings a new one.
    @ObservationIgnored var gamepadOutput: GamepadOutput? {
        didSet { if gamepadOutput != oldValue { stage?.gamepadOutputChanged(of: self) } }
    }

    var windowID: UInt32 { remoteWindow.windowID }
    var displayScale: Double {
        let scale = canvas.traitCollection.displayScale
        return Double(scale > 0 ? scale : UITraitCollection.current.displayScale)
    }
    var isOpen: Bool { !isClosed }
    var isKey: Bool { stage?.keySurface === self }
    var takesFocusAfterReconnect: Bool { isKey && stage?.isAppInBackground != true }
    var videoRenderer: AVSampleBufferVideoRenderer { canvas.videoView.displayLayer.sampleBufferRenderer }
    var title: String { remoteWindow.title.isEmpty ? remoteWindow.appName : remoteWindow.title }

    init(started: StreamStarted, hostName: String, hostKey: String, serverPlatform: ServerPlatform = .macOS, stage: WindowStage,
         sizeMode: WindowSizeMode) {
        streamID = started.streamID
        parentStreamID = started.parentStreamID
        isStaged = stage.controlled?.hostKey != hostKey
            && ChildStage.isStaged(isChild: started.parentStreamID != nil, isDisplay: started.window.isDisplay,
                                   closeButtonOrigin: started.window.closeButtonOrigin)
        remoteWindow = started.window
        self.hostName = hostName
        self.hostKey = hostKey
        self.serverPlatform = serverPlatform
        self.stage = stage
        sizes = RemoteSizeLedger(initial: started.window.frame.size)
        // Dialogs keep their size: they float over their parent. A display cannot be resized either.
        let sizeMode = started.parentStreamID == nil && !started.window.isDisplay ? sizeMode : .keep
        self.sizeMode = sizeMode
        canvas = RemoteCanvasView(sizeMode: sizeMode)
        canvas.videoView.videoAspectSize = started.window.frame.size
        canvas.remoteSize = started.window.frame.size
        canvas.onSizeChange = { [weak self] size in self?.stageSizeChanged(size) }
        // The key palette's modifiers go on the keys of a hardware keyboard too, as on the keys of the text bar (I-40).
        canvas.videoView.keyboard.paletteModifiersForPress = { [weak self] in self?.stage?.keyPalette.modifiers(adding: 0) ?? 0 }
        canvas.videoView.keyboard.heldPaletteModifiers = { [weak self] in self?.stage?.keyPalette.latch.lockedFlags ?? 0 }
        // Whether the keyboard is a Japanese one decides what the grave accent position is (I-42).
        canvas.videoView.keyboard.layoutDetector = stage.keyboardLayoutDetector
        canvas.videoView.keyboard.keyboardLayout = stage.keyboardLayout
        canvas.videoView.keyboard.keyboardIdentified = stage.keyboardIdentified
        // The user's key remapping rules for this server's platform (I-44).
        canvas.videoView.keyboard.remapRules = { [weak stage, serverPlatform] in stage?.keyRemapRules(serverPlatform) ?? [] }
        canvas.videoView.keyboard.serverPlatform = serverPlatform.rawValue
        // From here on the keyboard type is the attached keyboard's again.
        canvas.videoView.keyboard.onPress = { [weak stage] in stage?.screenKeyboard.noteHardwareKey() }
        canvas.softModifiers = { [weak stage] in stage?.softPointerModifiers ?? 0 }
        // The window buttons and the dialogs follow the video (zoom, pan, the keyboard shift).
        canvas.onVideoFrameChange = { [weak self] in
            guard let self else { return }
            layoutRevision &+= 1
            let isZoomedIn = canvas.canResetZoom
            if isZoomedIn != self.isZoomedIn { self.isZoomedIn = isZoomedIn }
        }
        canvas.onNavigatorVisibilityChange = { [weak self] in self?.layoutRevision &+= 1 }
        canvas.takesClick = { [weak self] position in self?.takeRemoteCloseClick(at: position) ?? false }
        // While the keyboard covers the window, the server tells where the caret is, so that it stays in view.
        canvas.onCoveredChange = { [weak self] isCovered in
            guard let self else { return }
            if !isCovered { canvas.caretRect = nil }
            onCaretTracking?(isCovered)
        }
        if started.parentStreamID != nil, !isStaged {
            floatOverWindow()
        } else {
            showsOverlays()
        }
        canvas.remotePointsPerFingerPoint = { [weak self] in self?.isControlled == true ? ControlFollow.remotePointsPerFingerPoint : nil }
        canvas.neighborAreas = { [weak self] in
            guard let self, isControlled, remoteWindow.isDisplay else { return [] }
            return self.stage?.controlled?.displaysBeside(windowID: windowID) ?? []
        }
        activationObserver = NotificationCenter.default.addObserver(forName: UIScene.didActivateNotification, object: nil,
                                                                     queue: .main) { [weak self] _ in
            MainActor.assumeIsolated {
                self?.fitToStage()
                // The focus system restarts with the scene: the keys of the window in front must find their way again.
                if let self, self.stage?.keySurface === self { self.keyInputModeChanged() }
            }
        }
        canvas.onTouch = { [weak self] in
            guard let self else { return }
            self.stage?.focus(self)
            self.keyInputModeChanged()
        }
        canvas.onThreeFingerSwipeUp = { [weak self] in
            guard let self, let stage = self.stage else { return }
            stage.focus(self)
            stage.onWidgetGesture?()
        }
        canvas.canAcceptFileDrop = { [weak self] in self?.onFileDrop != nil }
        canvas.onDropTargetChange = { [weak self] isTargeted in self?.isDropTargeted = isTargeted }
        canvas.onDropFiles = { [weak self] items, position in self?.dropFiles(items, at: position) }
    }

    // MARK: RemoteWindowSession

    func present() {
        stage?.add(self)
    }

    func close() {
        guard !isClosed else { return }
        pictureRevision &+= 1
        isDropTargeted = false
        if parent == nil { outgoingStaging.removeAll() }
        restoreRemoteSize()
        isClosed = true
        resizeTask?.cancel()
        activationObserver.map(NotificationCenter.default.removeObserver)
        activationObserver = nil
        stage?.remove(self)
        onClose?()
    }

    func attach(to parent: any RemoteWindowSession) {
        self.parent = parent as? RemoteSurface
    }

    func rebind(to started: StreamStarted) {
        pictureRevision &+= 1
        streamID = started.streamID
        stage?.onClientMenusChanged?()
        showStatus(nil)
        apply(WindowChanged(streamID: started.streamID, window: started.window, isMinimized: isRemoteMinimized))
        // The window may have another size now (the server was restarted, or it was resized while we were away),
        // and the stage's size has not changed, so the canvas would not ask for a fit by itself.
        sizes.reconnected()
        fitToStage()
        if isKey, !takesFocusAfterReconnect { stage?.isFocusPending = true }
    }

    func apply(_ change: WindowChanged) {
        remoteWindow = change.window
        sizes.remoteChanged(to: change.window.frame.size)
        isRemoteMinimized = change.isMinimized
        canvas.videoView.videoAspectSize = change.window.frame.size
        canvas.remoteSize = change.window.frame.size
        // A window being viewed here should not stay minimized there. With the controls only it is the other client's to say.
        if change.isMinimized, !isControlled, stage?.current === stageSurface { onMinimize?(false) }
    }

    func beginWindowDrag() {
        // There is no local window to move; the server has already put the remote window back.
    }

    func showStatus(_ status: WindowStatus?) {
        showStatus(status, canOpenDisplay: false)
    }

    func showStatus(_ status: WindowStatus?, canOpenDisplay: Bool) {
        if status != nil, status != self.status {
            pictureRevision &+= 1
        }
        self.status = status
        self.canOpenDisplay = canOpenDisplay
        stage?.onClientMenusChanged?()
    }

    func show(_ overlay: OverlayContent) {
        self.overlay = overlay
    }

    func setCursor(_ cursor: CursorImage) {
        canvas.videoView.setCursorImage(UIImage(data: cursor.png)?.cgImage, size: cursor.size, hotSpot: cursor.hotSpot)
    }

    func setRemotePointer(_ position: NormalizedPoint?) {
        guard let position else {
            canvas.showRemotePointer(nil)
            return
        }
        let host = stageSurface
        if isControlled || canvas.touchMode == .trackpad {
            // The cursor goes on from there. A dialog has none of its own.
            host.canvas.takeCursor(to: position, in: host === self ? nil : canvas)
        } else {
            canvas.showRemotePointer(position)
        }
        if !isControlled { host.canvas.reveal(position, in: canvas) }
    }

    func setStatisticsVisible(_ isVisible: Bool) {
        showsStatistics = isVisible
    }

    func setStatisticsCorner(_ corner: OverlayCorner) {
        statisticsCorner = corner
    }

    func showCaret(_ rect: CGRect?, fontSize: Double?) {
        canvas.caretRect = rect
    }

    // MARK: Stage

    /// The controls work this window and nothing of it is shown (`WindowStage.controlled`).
    private var isControlled: Bool { stage?.isControlled(self) ?? false }

    /// A child without a stage of its own.
    func floatOverWindow() {
        isStaged = false
        canvas.accessibilityIdentifier = "RemoteDialog"
        canvas.floatsOverWindow = true
    }

    /// Whether this child floats only because its window was worked with the controls alone.
    var isStageDue: Bool {
        !isStaged && ChildStage.isStaged(isChild: parentStreamID != nil, isDisplay: remoteWindow.isDisplay,
                                         closeButtonOrigin: remoteWindow.closeButtonOrigin)
    }

    /// The child gets its own stage (back).
    func standOnStage() {
        isStaged = true
        overlayHost = nil
        canvas.accessibilityIdentifier = "RemoteCanvas"
        canvas.floatsOverWindow = false
        showsOverlays()
    }

    /// The cursor goes over the dialogs that float over this window.
    private func showsOverlays() {
        canvas.overlayCanvases = { [weak self] in self?.children.map(\.canvas) ?? [] }
    }

    func addChild(_ child: RemoteSurface) {
        if !children.contains(where: { $0 === child }) { children.append(child) }
        refreshCursorAfterLayout()
    }

    func removeChild(_ child: RemoteSurface) {
        children.removeAll { $0 === child }
        refreshCursorAfterLayout()
    }

    /// The trackpad cursor follows a dialog that came or went under it, once the dialog's canvas is laid out.
    private func refreshCursorAfterLayout() {
        DispatchQueue.main.async { [weak self] in self?.canvas.refreshCursorOverDialogs() }
    }

    func didBecomeKey() {
        takeFocus()
        keyInputModeChanged()
        if isRemoteMinimized { onMinimize?(false) }
    }

    /// The server brings the window to the front; only once the app is back when nobody works in it now.
    func takeFocus() {
        if stage?.isAppInBackground == true { stage?.isFocusPending = true } else { onFocus?() }
    }

    /// Keys come to the video view in keys mode; in text mode the text field keeps them.
    func keyInputModeChanged() {
        canvas.videoView.wantsKeyboardFocus = stage?.keyInputMode == .keys
    }

    /// Where the pointer last was in this window (touches, the iPad pointer, the trackpad cursor), or nil.
    var pointerPosition: NormalizedPoint? { canvas.pointerPosition }

    /// Input from outside the canvas (the text field, the key palette).
    func send(_ event: InputEvent) {
        onInput?(event)
    }

    /// Tells the server how much of the stream is used; nothing is sent when it stays as it is, unless `force` (the
    /// server has just given this child its window's) or a child has not told it yet. True when it was sent.
    @discardableResult
    func setActivity(_ newActivity: StreamActivity, force: Bool = false) -> Bool {
        guard force || newActivity != activity || (parent != nil && !hasToldActivity) else { return false }
        activity = newActivity
        hasToldActivity = true
        onActivityChange?(newActivity)
        return true
    }

    /// The window whose stage this one is shown on: itself, unless it is a child floating over another.
    var stageSurface: RemoteSurface {
        if parent == nil || isStaged { return self }
        return overlayHost ?? parent ?? self
    }

    /// The window that stands for the app: menus, the key palette, the switcher's group (an Open panel's service has an
    /// app of its own).
    var appSurface: RemoteSurface { parent ?? self }

    /// The window with its children's transfers: a child's go to its window's list.
    var transferSurface: RemoteSurface { parent ?? self }

    /// The statistics overlay is shown on windows of their own and on children with a stage of their own.
    var showsOwnStatistics: Bool { parentStreamID == nil || isStaged }

    func didResignKey() {
        canvas.videoView.wantsKeyboardFocus = false
        stage?.menus.uninstall(owner: self)
    }

    /// What the Close Button setting says (`ClientSettings.closeButtonAction`); set by the platform.
    @ObservationIgnored var closeButtonAction: () -> CloseButtonAction = { .stopViewing }

    /// A click of the trackpad's cursor on a Windows window's own close button, or on the one drawn over a Mac window's or
    /// dialog's sharing indicator (I-60, `MacCloseButton`), follows the Close Button setting, as a touch on it does
    /// (`StageView.windowButtons`) and as a click on the Mac and Windows clients does (review R4). True when it was on the
    /// button.
    func takeRemoteCloseClick(at position: NormalizedPoint) -> Bool {
        // With the controls only there is nothing to stop viewing: the click goes to the remote button.
        if isControlled { return false }
        let size = remoteWindow.frame.size
        let point = CGPoint(x: position.x * size.width, y: position.y * size.height)
        let isOnButton = if let bounds = RemoteCloseButton.target(bounds: remoteWindow.closeButtonBounds, windowSize: size,
                                                                  serverPlatform: serverPlatform, isDisplay: remoteWindow.isDisplay,
                                                                  isChild: parentStreamID != nil) {
            bounds.contains(point)
        } else {
            !remoteWindow.isDisplay && MacCloseButton.contains(point, origin: remoteWindow.closeButtonOrigin)
        }
        guard isOnButton else { return false }
        // A window that cannot be reached now (reconnecting, locked) only stops being viewed, as on the other clients.
        switch WindowCloseAction.resolve(requested: closeButtonAction(), isReachable: status == nil, isForced: false) {
        case .closeRemote: closeOnRemote()
        case .stopViewing: close()
        }
        return true
    }

    /// Closes the window on the remote Mac (its own close button is covered by macOS's sharing indicator).
    /// The stream ends when it is gone, which closes this surface.
    func closeOnRemote() {
        onCloseRemote?()
    }

    /// Minimizes the window on the remote Mac and stops viewing it (a window on the stage is never left minimized).
    func minimizeOnRemote() {
        restoreRemoteSize()
        onMinimize?(true)
        close()
    }

    func unlock(password: String) {
        onUnlock?(password)
    }

    func showTransfer(_ update: FileTransferUpdate?) {
        let target = parent ?? self
        target.displayTransfer(update) { [weak self] in
            if let update { self?.onCancelTransfer?(update.transferID) }
        }
    }

    func finishFileDrop(_ urls: [URL]) {
        (parent ?? self).outgoingStaging.finishBatch(containing: urls)
    }

    func sendPickedFiles(_ urls: [URL]) {
        guard !urls.isEmpty, onFileDrop != nil else { return }
        let fallbackName = urls.first?.lastPathComponent ?? ""
        let count = urls.count
        let root = OutgoingFileStaging.defaultRoot
        Task.detached(priority: .userInitiated) {
            FileStaging.removeStale(in: root)
            let result = Result { try OutgoingFileStaging.copyPickedItems(urls, in: root) }
            await MainActor.run { [weak self] in
                guard let self else {
                    if case .success(let batch) = result { try? FileManager.default.removeItem(at: batch.batchFolder) }
                    return
                }
                switch result {
                case .success(let batch):
                    self.sendStagedFiles(batch.stagedURLs, stagingFolder: batch.batchFolder, at: NormalizedPoint(x: 0.5, y: 0.5))
                    if batch.failedCount > 0 {
                        self.showFileFailure(name: fallbackName, itemCount: batch.failedCount,
                                             reason: L10n.text("The selected files could not be read."),
                                             at: NormalizedPoint(x: 0.5, y: 0.5))
                    }
                case .failure:
                    self.showFileFailure(name: fallbackName, itemCount: count,
                                         reason: L10n.text("The selected files could not be read."),
                                         at: NormalizedPoint(x: 0.5, y: 0.5))
                }
            }
        }
    }

    func reportFilePickerFailure(_ reason: String) {
        showFileFailure(name: "", itemCount: 0, reason: reason, at: NormalizedPoint(x: 0.5, y: 0.5))
    }

    func dropFiles(_ items: [UIDragItem], at position: NormalizedPoint) {
        guard !items.isEmpty, onFileDrop != nil else { return }
        let itemCount = items.count
        let suggestedName = items.first?.itemProvider.suggestedName ?? ""
        RemoteFileDrop.stage(items) { [weak self] result in
            guard let self else {
                if case .success(let batch) = result { try? FileManager.default.removeItem(at: batch.batchFolder) }
                return
            }
            switch result {
            case .success(let batch):
                self.sendStagedFiles(batch.urls, stagingFolder: batch.batchFolder, at: position)
                if batch.failedCount > 0 {
                    self.showFileFailure(name: suggestedName, itemCount: batch.failedCount,
                                         reason: batch.firstError?.localizedDescription ?? L10n.text("The selected files could not be read."),
                                         at: position)
                }
            case .failure(let error):
                self.showFileFailure(name: suggestedName, itemCount: itemCount,
                                     reason: error.localizedDescription, at: position)
            }
        }
    }

    private func sendStagedFiles(_ urls: [URL], stagingFolder: URL, at position: NormalizedPoint) {
        guard !isClosed, let onFileDrop else {
            try? FileManager.default.removeItem(at: stagingFolder)
            return
        }
        let target = parent ?? self
        target.outgoingStaging.register(folder: stagingFolder, urls: urls)
        onFileDrop(urls, position)
    }

    private func showFileFailure(name: String, itemCount: Int, reason: String, at position: NormalizedPoint) {
        guard !isClosed else { return }
        showTransfer(FileTransferUpdate(
            transferID: 0, direction: .sending, purpose: .drop(streamID: streamID, position: position),
            name: name, itemCount: itemCount, totalBytes: 0, doneBytes: 0, phase: .failed(reason)))
    }

    private func displayTransfer(_ update: FileTransferUpdate?, cancel: @escaping () -> Void) {
        guard let update else {
            transferList.removeAll()
            return
        }
        transferList.show(update, cancel: cancel)
    }

    /// Fit mode asks again for the stage's current size (after switching to fit or to a new stream).
    func fitToStage() {
        stageSizeChanged(canvas.bounds.size)
    }

    /// Asks the server to make the remote window as large as the stage (fit mode), once the size has settled. What is
    /// asked is the stage's size when the delay is over, not the one that started it, and only while the app is active
    /// (the scene's size is in flux while it goes to the background or comes back; it fits again when it is active).
    private func stageSizeChanged(_ size: CGSize) {
        guard sizeMode == .fit, parentStreamID == nil, !remoteWindow.isDisplay, size.width >= 1, size.height >= 1, !isControlled else { return }
        resizeTask?.cancel()
        resizeTask = Task { [weak self] in
            try? await Task.sleep(for: Self.resizeDelay)
            // While reconnecting the stream is the old one: the fit is asked for again once there is a new stream (`rebind`).
            guard !Task.isCancelled, let self, !self.isClosed, self.isSceneActive, self.status != .reconnecting, !self.isControlled else { return }
            let stage = self.canvas.bounds.size
            guard let size = self.sizes.request(fitting: stage) else { return }
            self.onResize?(size)
        }
    }

    /// Whether the scene is in the foreground and taking input (a canvas that is not on a window yet counts as active).
    private var isSceneActive: Bool {
        canvas.window?.windowScene.map { $0.activationState == .foregroundActive } ?? true
    }

    private func restoreRemoteSize() {
        resizeTask?.cancel()
        // The size is the business of the client that shows the window.
        if isControlled { return }
        if let size = sizes.restore() { onResize?(size) }
    }
}

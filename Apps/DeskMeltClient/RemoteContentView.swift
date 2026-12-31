import AppKit
@preconcurrency import AVFoundation
import DMClient
import DMClientUI
import DMFileTransfer
import DMInput
import DMLocalization
import DMProtocol
import SwiftUI

/// The receivers of a drag and the files their source has written so far, reported from the queue it calls back on.
private final class PromisedFiles: @unchecked Sendable {
    private let receivers: [NSFilePromiseReceiver]
    private let collector = PromisedFileCollector()

    init(receivers: [NSFilePromiseReceiver]) { self.receivers = receivers }

    /// The files when this report was the last one expected. A receiver may report several files (legacy promises), so
    /// the number comes from what the receivers name now, not from how many there are.
    func record(_ url: URL?) -> [URL]? {
        let expected = receivers.reduce(0) { $0 + max($1.fileNames.count, 1) }
        return collector.record(url, expected: expected)
    }
}

/// Shows a remote window's video and statistics, and forwards mouse input.
/// Keys normally come from `KeyboardForwarder`; the view forwards them itself only when the tap is unavailable.
/// The view also covers the (transparent) local title bar: dragging in that strip moves the local window,
/// a click without dragging goes to the remote title bar. Drags in other areas that move the remote window (Chrome's
/// tab strip, toolbars) are handed back by the server (`beginWindowDrag`) and move the local window too.
final class RemoteContentView: NSView {
    /// Height of a standard title bar; drags starting here move the local window.
    private static let titleBarHeight: CGFloat = 28
    /// Where the close, minimize and zoom buttons are; the local ones take their clicks (`RemoteWindowController`),
    /// the rest of this corner goes to the remote window.
    private static let windowButtonsWidth: CGFloat = 80
    private static let dragThreshold: CGFloat = 3
    /// How long after a quick drag the server's `beginWindowDrag` still moves the window by that drag.
    private static let lateWindowDragInterval: TimeInterval = 0.5

    let displayLayer = AVSampleBufferDisplayLayer()
    var onInput: ((InputEvent) -> Void)? {
        // Mouse tracking exists only while there is somewhere to send input.
        didSet { if window != nil { updateTrackingAreas() } }
    }
    /// Size (or just aspect ratio) of the remote window. The video is fitted into the view keeping this aspect,
    /// so mouse positions are taken relative to the video, not to bars around it.
    var videoAspectSize: CGSize = .zero {
        didSet {
            if videoAspectSize != oldValue {
                cancelRemoteClosePress()
                if videoCanvasSize != nil { updateVideoLayer() }
                placeRemotePointer()
            }
        }
    }
    /// Set when the video is larger than the window (`StreamStarted.videoCanvasSize`, in the points of the remote
    /// window): the window shows the top-left `videoAspectSize` of it, at the scale that fits that into the view,
    /// and the rest is cut off. The server keeps encoding the same picture size while the content (the IME's
    /// candidates) changes size, so nothing is scaled or re-centred as the size changes.
    var videoCanvasSize: CGSize? {
        didSet {
            if videoCanvasSize != oldValue {
                cancelRemoteClosePress()
                updateVideoLayer()
                placeRemotePointer()
            }
        }
    }
    /// Verified Windows close-button rectangle, relative to the remote window's top-left in DIPs.
    /// Nil preserves remote input. The controller enables this only for individual top-level Windows windows.
    var remoteCloseButtonBounds: CGRect? {
        didSet { if remoteCloseButtonBounds != oldValue { cancelRemoteClosePress() } }
    }
    var onRemoteCloseButton: ((NSEvent.ModifierFlags) -> Void)?
    /// Nil means the remote owns the press; false retains both edges after a local press was cancelled.
    private var remoteClosePress: Bool?
    private var forwardedMouseButtons: Set<Int> = []
    /// Where the pointer last was over the picture, for the game controllers' clicks and wheel (G-97).
    private var lastPointerPosition: NormalizedPoint?
    /// Whether drags in the top `titleBarHeight` points move this window (off for displays, whose top is the remote
    /// menu bar, and for windows of other systems, whose title bar is in the video).
    var hasTitleBarStrip = true {
        didSet { positionStatistics() }
    }
    /// The server's cursor shape, shown while the pointer is over the video.
    var remoteCursor: NSCursor? {
        didSet {
            window?.invalidateCursorRects(for: self)
            remotePointerLayer.cursor = remoteCursor
            placeRemotePointer()
        }
    }
    /// Where the server's pointer is while another client moves it (G-118), until this Mac's own pointer does something here.
    var remotePointer: NormalizedPoint? {
        get { remotePointerLayer.pointer }
        set {
            guard newValue != remotePointerLayer.pointer else { return }
            remotePointerLayer.pointer = newValue
            placeRemotePointer()
        }
    }
    private let remotePointerLayer = RemotePointerLayer()
    var isStatisticsVisible = true {
        didSet { updateStatisticsVisibility() }
    }
    var statisticsCorner: OverlayCorner = .bottomLeading {
        didSet { positionStatistics() }
    }
    /// Files were dropped on the video (protocol 16); nil refuses drops.
    var onFileDrop: (([URL], NormalizedPoint) -> Void)? {
        didSet {
            if onFileDrop == nil { unregisterDraggedTypes() } else {
                registerForDraggedTypes([.fileURL] + NSFilePromiseReceiver.readableDraggedTypes.map { NSPasteboard.PasteboardType($0) })
            }
        }
    }
    var onCancelTransfer: ((UInt32) -> Void)?
    /// Files are pulled out of the remote window (protocol 16): the pointer left the video during a forwarded drag;
    /// the drag was dropped locally; the local drag ended without a drop.
    var onDragOutProbe: ((NormalizedPoint) -> Void)?
    var onDragOutRequest: ((UInt32) -> Void)?
    var onDragOutEnd: ((UInt32) -> Void)?
    /// Whether this press has asked the server about its drag already (once per press), and the last drag event, which
    /// a local drag session needs to begin.
    private var hasProbedDragOut = false
    private var lastDragEvent: NSEvent?
    /// The local drag that carries files pulled out of the remote window; kept until the next one (the promises hold
    /// their delegate weakly).
    private var dragOut: DragOutSession?
    /// Typing goes through this Mac's input method (`LocalInputMethod.swift`).
    var isLocalInputEnabled = false {
        didSet {
            guard isLocalInputEnabled != oldValue else { return }
            if !isLocalInputEnabled {
                // The overridden getter is already nil while disabled.
                super.inputContext?.discardMarkedText()
                clearMarkedText()
            }
        }
    }
    /// The remote caret in the remote window's points (top-left origin); the text being composed is shown there.
    var remoteCaret: CGRect? {
        didSet { if markedText != nil { positionMarkedText() } }
    }
    /// The size of the remote text at the caret, in the remote window's points (nil: unknown, guessed from the line).
    var remoteFontSize: CGFloat?
    var markedText: NSAttributedString?
    var markedSelection = NSRange(location: 0, length: 0)
    /// The keys whose last press went to this Mac's input method (`keyDown` without the event tap): their releases are not
    /// sent either, as the tap's `pressedKeys` does (M-34, 2026-12-07: without Accessibility the releases alone reached the server).
    private var keysPressedForLocalInput = Set<UInt16>()
    /// The keys whose last press went to the remote window. A press decides where its repeats and its release go: the
    /// modifiers or the composing state may change while the key is held (review 2026-12-08: ⌃ let go during a repeat
    /// sent the rest to the input method, and the remote press was never released).
    private var keysPressedForRemote = Set<UInt16>()
    let markedTextView = MarkedTextView()
    /// Opens the unlock sheet from the lock message.
    var onUnlockRequest: (() -> Void)?
    /// The button of a message (the OK of `WindowStatus.inputBlocked`, the Open Entire Screen of `.systemDialog`).
    var onStatusAction: (() -> Void)?
    /// The Allow of a message that asks for consent (`WindowStatus.asksForConsent`).
    var onElevatedConsent: (() -> Void)?
    private var overlayContent = OverlayContent()
    /// Statistics never take the mouse, which keeps going to the remote window.
    private let overlayView = PassthroughHostingView(rootView: StatisticsOverlay(content: OverlayContent()))
    /// A message in the middle (reconnecting, locked); its button takes clicks while it is shown.
    private let statusView = NSHostingView(rootView: AnyView(EmptyView()))
    private var statusContent: StatusOverlay?
    private let borderView = BorderView()
    /// Progress of the file transfers, bottom centre, one row each; the view is as big as its rows (nothing when there
    /// are none), so it takes clicks only where a row is.
    private let transferList = TransferList()
    private lazy var transferView = NSHostingView(rootView: TransferListView(list: transferList))
    private var borderColor: NSColor?
    private var pendingTitleBarDown: NSEvent?
    private var isDraggingWindow = false
    /// Pointer (screen coordinates) and window origin when a left mouse-down was forwarded, until the button is up.
    private var forwardedLeftDown: (mouse: NSPoint, windowOrigin: NSPoint)?
    /// The server handed the current drag over; the next drag event starts moving the window.
    private var isWindowDragRequested = false
    /// Where a quick forwarded drag would have put the window, for a `beginWindowDrag` arriving after the release.
    private var releasedDrag: (windowOrigin: NSPoint, time: Date)?

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        wantsLayer = true
        layer?.backgroundColor = NSColor.black.cgColor

        displayLayer.videoGravity = .resizeAspect
        displayLayer.frame = bounds
        displayLayer.autoresizingMask = [.layerWidthSizable, .layerHeightSizable]
        layer?.addSublayer(displayLayer)
        layer?.addSublayer(remotePointerLayer)

        overlayView.autoresizingMask = [.maxXMargin, .maxYMargin]
        overlayView.isHidden = true
        addSubview(overlayView)

        markedTextView.isHidden = true
        addSubview(markedTextView)

        statusView.autoresizingMask = [.minXMargin, .maxXMargin, .minYMargin, .maxYMargin]
        statusView.isHidden = true
        addSubview(statusView)

        borderView.frame = bounds
        borderView.autoresizingMask = [.width, .height]
        borderView.wantsLayer = true
        borderView.isHidden = true
        addSubview(borderView)

        transferView.translatesAutoresizingMaskIntoConstraints = false
        addSubview(transferView)
        NSLayoutConstraint.activate([
            transferView.centerXAnchor.constraint(equalTo: centerXAnchor),
            transferView.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -16),
        ])
    }

    override func setFrameSize(_ newSize: NSSize) {
        if newSize != frame.size { cancelRemoteClosePress() }
        super.setFrameSize(newSize)
        if markedText != nil { positionMarkedText() }
        if videoCanvasSize != nil { updateVideoLayer() }
        placeRemotePointer()
        placeStatus()
    }

    private func placeRemotePointer() {
        remotePointerLayer.place(in: videoRect, windowSize: videoAspectSize, contentsScale: window?.backingScaleFactor ?? 2)
    }

    override func setBoundsSize(_ newSize: NSSize) {
        if newSize != bounds.size { cancelRemoteClosePress() }
        super.setBoundsSize(newSize)
    }

    /// Places `displayLayer` for `videoCanvasSize`, or back to filling the view. Without animation: the picture and
    /// the window change size together, and an animated layer would lag behind.
    private func updateVideoLayer() {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        guard let canvas = videoCanvasSize, videoAspectSize.width > 0, videoAspectSize.height > 0 else {
            displayLayer.autoresizingMask = [.layerWidthSizable, .layerHeightSizable]
            displayLayer.frame = bounds
            layer?.masksToBounds = false
            return
        }
        let scale = min(bounds.width / videoAspectSize.width, bounds.height / videoAspectSize.height)
        let size = CGSize(width: canvas.width * scale, height: canvas.height * scale)
        displayLayer.autoresizingMask = []
        displayLayer.frame = CGRect(x: 0, y: bounds.height - size.height, width: size.width, height: size.height)
        layer?.masksToBounds = true
    }

    /// `canOpenDisplay`: Open Entire Screen beside Unlock… while the lock screen is on the main display (M-20).
    func showStatus(_ status: WindowStatus?, canOpenDisplay: Bool = false) {
        guard let status else {
            statusContent = nil
            statusView.isHidden = true
            statusView.rootView = AnyView(EmptyView())
            return
        }
        let kind: StatusOverlay.Kind = switch status {
        case .reconnecting: .reconnecting
        case .locked, .lockedAtServer: .locked
        case .sessionInactive, .inputBlocked, .secureDesktopAtServer, .systemDialog, .elevatedWindowConsent, .elevatedPromptConsent,
             .elevatedPromptOnDisplay: .other
        }
        let action: (title: String, perform: () -> Void)? = switch status {
        case .locked: (L10n.text("Unlock…"), { [weak self] in self?.onUnlockRequest?() })
        case .inputBlocked: (L10n.text("OK"), { [weak self] in self?.onStatusAction?() })
        case .elevatedWindowConsent, .elevatedPromptConsent: (L10n.text("Allow"), { [weak self] in self?.onElevatedConsent?() })
        case .systemDialog: (L10n.text("Open Entire Screen"), { [weak self] in self?.onStatusAction?() })
        case .elevatedPromptOnDisplay where canOpenDisplay: (L10n.text("Open Entire Screen"), { [weak self] in self?.onStatusAction?() })
        default: nil
        }
        let secondaryAction: (title: String, perform: () -> Void)? = switch status {
        case .locked where canOpenDisplay: (L10n.text("Open Entire Screen"), { [weak self] in self?.onStatusAction?() })
        case .elevatedWindowConsent: (L10n.text("Not Now"), { [weak self] in self?.onStatusAction?() })
        default: nil
        }
        statusContent = StatusOverlay(text: status.message, kind: kind, action: action, secondaryAction: secondaryAction)
        placeStatus()
        statusView.isHidden = false
    }

    /// Centres the message; in a window narrower than the card the card gets the window's width and its text wraps.
    private func placeStatus() {
        guard let statusContent else { return }
        statusView.rootView = AnyView(statusContent.padding(24))
        var size = statusView.fittingSize
        if size.width > bounds.width {
            statusView.rootView = AnyView(statusContent.padding(24).frame(width: bounds.width))
            size = statusView.fittingSize
        }
        statusView.frame = CGRect(x: (bounds.width - size.width) / 2, y: (bounds.height - size.height) / 2,
                                  width: size.width, height: size.height)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    override var acceptsFirstResponder: Bool { true }

    /// Window moves are decided by `mouseDown` (title bar strip only), not by AppKit.
    override var mouseDownCanMoveWindow: Bool { false }

    /// The first click on an inactive window also goes to the remote window, as with local windows.
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    /// Tracking areas do not retain their owner: once this view leaves its window they must be gone, or AppKit can
    /// still deliver `mouseMoved` to a released view.
    override func viewWillMove(toWindow newWindow: NSWindow?) {
        super.viewWillMove(toWindow: newWindow)
        if newWindow == nil { tearDown() }
    }

    /// Stops delivering input: removes tracking and cursor areas and the input sink.
    func tearDown() {
        resetRemoteCloseInput()
        trackingAreas.forEach(removeTrackingArea)
        window?.invalidateCursorRects(for: self)
        onInput = nil
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        trackingAreas.forEach(removeTrackingArea)
        guard window != nil, onInput != nil else { return }
        addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseMoved, .activeInKeyWindow, .inVisibleRect],
                                       owner: self, userInfo: nil))
    }

    override func resetCursorRects() {
        addCursorRect(videoRect, cursor: remoteCursor ?? .arrow)
    }

    // MARK: File drops

    private func hasFiles(_ sender: any NSDraggingInfo) -> Bool {
        let pasteboard = sender.draggingPasteboard
        return pasteboard.canReadObject(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true])
            || pasteboard.canReadObject(forClasses: [NSFilePromiseReceiver.self], options: nil)
    }

    override func draggingEntered(_ sender: any NSDraggingInfo) -> NSDragOperation {
        onFileDrop != nil && hasFiles(sender) ? .copy : []
    }

    override func draggingUpdated(_ sender: any NSDraggingInfo) -> NSDragOperation {
        onFileDrop != nil && hasFiles(sender) ? .copy : []
    }

    override func performDragOperation(_ sender: any NSDraggingInfo) -> Bool {
        guard let onFileDrop else { return false }
        // Files pulled out of another remote window: their progress belongs on this window from now on.
        (sender.draggingSource as? DragOutSession)?.destination = self
        let pasteboard = sender.draggingPasteboard
        let position = position(ofViewPoint: convert(sender.draggingLocation, from: nil))
        let urls = pasteboard.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL] ?? []
        if !urls.isEmpty {
            onFileDrop(urls, position)
            return true
        }
        // Files that do not exist yet (Mail attachments, Photos): the source writes them here first.
        guard let receivers = pasteboard.readObjects(forClasses: [NSFilePromiseReceiver.self], options: nil) as? [NSFilePromiseReceiver],
              !receivers.isEmpty else { return false }
        receivePromisedFiles(receivers) { onFileDrop($0, position) }
        return true
    }

    private func receivePromisedFiles(_ receivers: [NSFilePromiseReceiver], completion: @escaping @MainActor ([URL]) -> Void) {
        let caches = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first ?? FileManager.default.temporaryDirectory
        let root = caches.appending(path: "DeskMelt/Outgoing", directoryHint: .isDirectory)
        DispatchQueue.global(qos: .utility).async { FileStaging.removeStale(in: root) }
        guard let folder = try? FileStaging.makeDirectory(in: root, name: UUID().uuidString) else { return }
        let queue = OperationQueue()
        queue.qualityOfService = .userInitiated
        let received = PromisedFiles(receivers: receivers)
        for receiver in receivers {
            // Called on `queue`, not on the main actor: `@Sendable` keeps the closure from inheriting this view's isolation
            // (which made the runtime stop the app for running on the wrong queue).
            receiver.receivePromisedFiles(atDestination: folder, options: [:], operationQueue: queue) { @Sendable url, error in
                guard let urls = received.record(error == nil ? url : nil) else { return }
                DispatchQueue.main.async { MainActor.assumeIsolated { completion(urls) } }
            }
        }
    }

    // MARK: File transfer progress

    func showTransfer(_ update: FileTransferUpdate?) {
        if let update, case .dragOut(let dragID) = update.purpose, let session = dragOut, session.dragID == dragID,
           let destination = session.destination, destination !== self {
            // Cancelling still goes to this window's server, whose transfer it is.
            transferList.remove(transferOf: update)
            destination.showTransfer(update) { [weak self] in self?.onCancelTransfer?(update.transferID) }
            return
        }
        showTransfer(update) { [weak self] in
            if let update { self?.onCancelTransfer?(update.transferID) }
        }
    }

    private func showTransfer(_ update: FileTransferUpdate?, cancel: @escaping () -> Void) {
        guard let update else {
            transferList.removeAll()
            return
        }
        transferList.show(update, cancel: cancel)
    }

    func showOverlay(_ content: OverlayContent) {
        overlayContent = content
        overlayView.rootView = StatisticsOverlay(content: content)
        positionStatistics()
        updateStatisticsVisibility()
    }

    private func positionStatistics() {
        let size = overlayView.fittingSize
        let topInset = hasTitleBarStrip ? Self.titleBarHeight : 0
        let x = statisticsCorner.isLeading ? 8 : bounds.width - size.width - 8
        let y = statisticsCorner.isTop ? bounds.height - size.height - 8 - topInset : 8
        overlayView.frame = CGRect(x: x, y: y, width: size.width, height: size.height)
        overlayView.autoresizingMask = [statisticsCorner.isLeading ? .maxXMargin : .minXMargin,
                                       statisticsCorner.isTop ? .minYMargin : .maxYMargin]
    }

    private func updateStatisticsVisibility() {
        overlayView.isHidden = !isStatisticsVisible || overlayContent.lines.isEmpty
    }

    func setBorder(color: NSColor?, cornerRadius: CGFloat, maskedCorners: CACornerMask) {
        borderColor = color
        borderView.layer?.borderWidth = 2
        borderView.layer?.cornerRadius = cornerRadius
        borderView.layer?.maskedCorners = maskedCorners
        updateBorderColor()
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        updateBorderColor()
    }

    private func updateBorderColor() {
        borderView.isHidden = borderColor == nil
        effectiveAppearance.performAsCurrentDrawingAppearance {
            borderView.layer?.borderColor = borderColor?.cgColor
        }
    }

    // MARK: Mouse

    override func mouseMoved(with event: NSEvent) {
        notePointer(event)
        onInput?(.mouseMove(position: position(event), modifiers: modifiers(event)))
    }

    override func mouseDown(with event: NSEvent) {
        remoteClosePress = nil
        // A new left press means the previous one is over, even if its release never reached this view (a window drag
        // handed over to this window, a pulled-out file drag). A stale left hold would hand every later click on the
        // image's close button to the remote window, which then closes.
        forwardedMouseButtons.remove(MouseButton.left.rawValue)
        if forwardedMouseButtons.isEmpty, onRemoteCloseButton != nil, isInRemoteCloseButton(event) {
            remoteClosePress = true
            return
        }
        isDraggingWindow = false
        isWindowDragRequested = false
        hasProbedDragOut = false
        KeyboardForwarder.shared.isPaused = false // a local drag of pulled-out files that never reported its end
        if event.clickCount == 1, isInTitleBarStrip(event) {
            pendingTitleBarDown = event
            return
        }
        forwardedLeftDown = window.map { (NSEvent.mouseLocation, $0.frame.origin) }
        send(.left, down: true, event)
    }

    override func mouseUp(with event: NSEvent) {
        if let armed = remoteClosePress {
            remoteClosePress = nil
            if armed, isInRemoteCloseButton(event) { onRemoteCloseButton?(event.modifierFlags) }
            return
        }
        if let down = forwardedLeftDown, !isDraggingWindow {
            if isWindowDragRequested {
                // Handed over, but the pointer did not move again before the release.
                window?.setFrameOrigin(draggedWindowOrigin(down))
            } else {
                releasedDrag = (draggedWindowOrigin(down), Date())
            }
        }
        forwardedLeftDown = nil
        isWindowDragRequested = false
        if isDraggingWindow {
            // The local window was moved; the remote window never saw a mouse-down.
            isDraggingWindow = false
            return
        }
        if let down = pendingTitleBarDown {
            // No drag happened: it was a click on the remote title bar.
            pendingTitleBarDown = nil
            send(.left, down: true, down)
        }
        send(.left, down: false, event)
    }

    override func mouseDragged(with event: NSEvent) {
        if remoteClosePress != nil {
            if !isInRemoteCloseButton(event) { cancelRemoteClosePress() }
            return
        }
        if let down = pendingTitleBarDown {
            let start = down.locationInWindow
            let now = event.locationInWindow
            if hypot(now.x - start.x, now.y - start.y) >= Self.dragThreshold {
                pendingTitleBarDown = nil
                isDraggingWindow = true
                window?.performDrag(with: event)
            }
            return
        }
        if isWindowDragRequested, let down = forwardedLeftDown {
            // The server already released the button: catch up with the pointer, then move like a title bar drag.
            // The release of this press goes to the local drag, never to the remote window.
            isWindowDragRequested = false
            isDraggingWindow = true
            forwardedMouseButtons.remove(MouseButton.left.rawValue)
            window?.setFrameOrigin(draggedWindowOrigin(down))
            window?.performDrag(with: event)
            return
        }
        guard !isDraggingWindow else { return }
        drag(.left, event)
        probeDragOutIfLeft(event)
    }

    /// The first time a forwarded drag leaves the video, asks the server whether it carries files. The drag keeps
    /// being forwarded meanwhile; if files come, `dragOutOffered` takes the mouse over with a local drag.
    private func probeDragOutIfLeft(_ event: NSEvent) {
        guard forwardedLeftDown != nil, !hasProbedDragOut, let onDragOutProbe else { return }
        let point = convert(event.locationInWindow, from: nil)
        guard !bounds.contains(point) else { return }
        hasProbedDragOut = true
        lastDragEvent = event
        onDragOutProbe(position(ofViewPoint: point))
    }

    // MARK: Dragging files out

    /// The server's answer to the probe: the files the remote drag holds, or nil when it holds none.
    func dragOutOffered(dragID: UInt32, items: [FileItem]?) {
        guard let items, let event = lastDragEvent else { return }
        // The button may have been let go while the question travelled; then the remote drag has ended by itself.
        guard NSEvent.pressedMouseButtons & 1 != 0, forwardedLeftDown != nil else {
            onDragOutEnd?(dragID)
            return
        }
        let session = DragOutSession(
            dragID: dragID, items: items,
            onRequest: { [weak self] in self?.onDragOutRequest?(dragID) },
            onEnd: { [weak self] in self?.onDragOutEnd?(dragID) },
            onFinished: { KeyboardForwarder.shared.isPaused = false })
        guard !session.entries.isEmpty else {
            onDragOutEnd?(dragID)
            return
        }
        dragOut = session
        // The rest of this press belongs to the local drag: its release is not sent, the server waits for the drop.
        forwardedLeftDown = nil
        forwardedMouseButtons.remove(MouseButton.left.rawValue)
        let origin = convert(event.locationInWindow, from: nil)
        let draggingItems = zip(session.providers(), session.entries).enumerated().map { index, pair in
            let item = NSDraggingItem(pasteboardWriter: pair.0)
            let offset = CGFloat(index) * 6
            item.setDraggingFrame(NSRect(x: origin.x - 24 + offset, y: origin.y - 24 - offset, width: 48, height: 48),
                                  contents: session.icon(for: pair.1))
            return item
        }
        // Escape cancels the local drag: it must not be taken for the remote Mac while this drag runs.
        KeyboardForwarder.shared.isPaused = true
        beginDraggingSession(with: draggingItems, event: event, source: session)
    }

    /// The files of a pulled-out drag arrived; the promises waiting for them write them where the user dropped.
    func dragOutArrived(dragID: UInt32, urls: [URL]) {
        if dragOut?.dragID == dragID { dragOut?.arrived(urls: urls) }
    }

    /// The remote app started moving its window under the forwarded drag (a draggable area of its own, such as
    /// Chrome's tab strip). The server has put it back; the drag moves this window instead.
    func beginWindowDrag() {
        if forwardedLeftDown != nil {
            isWindowDragRequested = true
        } else if let releasedDrag, Date().timeIntervalSince(releasedDrag.time) < Self.lateWindowDragInterval {
            // The drag ended before the message arrived.
            self.releasedDrag = nil
            window?.setFrameOrigin(releasedDrag.windowOrigin)
        }
    }

    private func draggedWindowOrigin(_ down: (mouse: NSPoint, windowOrigin: NSPoint)) -> NSPoint {
        let mouse = NSEvent.mouseLocation
        return NSPoint(x: down.windowOrigin.x + mouse.x - down.mouse.x, y: down.windowOrigin.y + mouse.y - down.mouse.y)
    }

    private func isInTitleBarStrip(_ event: NSEvent) -> Bool {
        guard hasTitleBarStrip else { return false }
        let point = convert(event.locationInWindow, from: nil)
        let distanceFromTop = isFlipped ? point.y : bounds.height - point.y
        return distanceFromTop < Self.titleBarHeight && point.x > Self.windowButtonsWidth
    }
    override func rightMouseDown(with event: NSEvent) { send(.right, down: true, event) }
    override func rightMouseUp(with event: NSEvent) { send(.right, down: false, event) }
    override func rightMouseDragged(with event: NSEvent) { drag(.right, event) }
    override func otherMouseDown(with event: NSEvent) { send(.other, down: true, event) }
    override func otherMouseUp(with event: NSEvent) { send(.other, down: false, event) }
    override func otherMouseDragged(with event: NSEvent) { drag(.other, event) }

    override func scrollWheel(with event: NSEvent) {
        guard let cgEvent = event.cgEvent else { return }
        notePointer(event)
        let isContinuous = event.hasPreciseScrollingDeltas
        let deltaY = isContinuous ? cgEvent.getIntegerValueField(.scrollWheelEventPointDeltaAxis1)
            : cgEvent.getIntegerValueField(.scrollWheelEventDeltaAxis1)
        let deltaX = isContinuous ? cgEvent.getIntegerValueField(.scrollWheelEventPointDeltaAxis2)
            : cgEvent.getIntegerValueField(.scrollWheelEventDeltaAxis2)
        onInput?(.scroll(Scroll(
            position: position(event), deltaX: Int32(clamping: deltaX), deltaY: Int32(clamping: deltaY),
            isContinuous: isContinuous,
            scrollPhase: cgEvent.getIntegerValueField(.scrollWheelEventScrollPhase),
            momentumPhase: cgEvent.getIntegerValueField(.scrollWheelEventMomentumPhase),
            modifiers: modifiers(event))))
    }

    private func send(_ button: MouseButton, down: Bool, _ event: NSEvent) {
        if down {
            cancelRemoteClosePress()
            forwardedMouseButtons.insert(button.rawValue)
        } else {
            forwardedMouseButtons.remove(button.rawValue)
        }
        notePointer(event)
        let position = position(event)
        onInput?(down
            ? .mouseDown(button: button, position: position, clickCount: event.clickCount, modifiers: modifiers(event))
            : .mouseUp(button: button, position: position, clickCount: event.clickCount, modifiers: modifiers(event)))
    }

    private func drag(_ button: MouseButton, _ event: NSEvent) {
        notePointer(event)
        onInput?(.mouseDrag(button: button, position: position(event), modifiers: modifiers(event)))
    }

    /// Where a game controller's clicks and wheel act in this window (G-97, as the Windows client): the pointer while it
    /// is over the picture, else where it last was over it; nil before it has been (the controller then uses the
    /// middle). The pointer is read now too, since the window may have become key without it moving; not where another
    /// window covers this one, which would not have told this view of the pointer either.
    func gamepadPointerPosition() -> NormalizedPoint? {
        if let window, NSWindow.windowNumber(at: NSEvent.mouseLocation, belowWindowWithWindowNumber: 0) == window.windowNumber {
            notePointer(atViewPoint: convert(window.mouseLocationOutsideOfEventStream, from: nil))
        }
        return lastPointerPosition
    }

    private func notePointer(_ event: NSEvent) {
        remotePointer = nil
        notePointer(atViewPoint: convert(event.locationInWindow, from: nil))
    }

    /// A point outside the picture (letterbox, a drag past the edge) keeps the last one inside.
    private func notePointer(atViewPoint point: NSPoint) {
        guard videoRect.contains(point) else { return }
        lastPointerPosition = position(ofViewPoint: point)
    }

    private func position(_ event: NSEvent) -> NormalizedPoint {
        position(ofViewPoint: convert(event.locationInWindow, from: nil))
    }

    private func position(ofViewPoint point: NSPoint) -> NormalizedPoint {
        let video = videoRect
        return CoordinateMapper.normalize(CGPoint(x: point.x - video.minX, y: point.y - video.minY), in: video.size,
                                          isFlipped: isFlipped)
    }

    /// Where `displayLayer` draws the video (`resizeAspect`); with a canvas the view is the video's part that is shown.
    private var videoRect: CGRect {
        guard videoCanvasSize == nil, videoAspectSize.width > 0, videoAspectSize.height > 0 else { return bounds }
        return AVMakeRect(aspectRatio: videoAspectSize, insideRect: bounds)
    }

    /// Cancels the action while retaining ownership of its matching mouse-up (never leaks a lone remote edge).
    func cancelRemoteClosePress() {
        if remoteClosePress != nil { remoteClosePress = false }
    }

    /// A new stream must not inherit remote button holds; still consume a locally owned mouse-up after rebind.
    func resetRemoteCloseInput() {
        cancelRemoteClosePress()
        forwardedMouseButtons.removeAll()
    }

    private func isInRemoteCloseButton(_ event: NSEvent) -> Bool {
        // The window controller gives bounds only to a window that has a button to take over (a top-level window of a
        // Windows server, `updateRemoteCloseButton`); the shared rule checks and clips them (G-83 F, P-close-button).
        guard let clipped = RemoteCloseButton.target(bounds: remoteCloseButtonBounds, windowSize: videoAspectSize,
                                                     serverPlatform: .windows, isDisplay: false, isChild: false) else { return false }
        let video = videoRect
        let point = convert(event.locationInWindow, from: nil)
        guard video.width > 0, video.height > 0, video.contains(point) else { return false }
        let x = (point.x - video.minX) / video.width * videoAspectSize.width
        let y = (isFlipped ? point.y - video.minY : video.maxY - point.y) / video.height * videoAspectSize.height
        return clipped.contains(CGPoint(x: x, y: y))
    }

    private func modifiers(_ event: NSEvent) -> UInt64 {
        UInt64(event.modifierFlags.rawValue)
    }

    // MARK: Keys (fallback without the event tap: Kana/Eisu do not arrive and switch the local input source)

    override func keyDown(with event: NSEvent) {
        if goesToLocalInput(event) {
            keysPressedForLocalInput.insert(event.keyCode)
            keysPressedForRemote.remove(event.keyCode)
            interpretKeyEvents([event])
            return
        }
        // A press that goes on decides its own release: an input-method press whose release never came is forgotten here.
        keysPressedForLocalInput.remove(event.keyCode)
        guard !KeyboardForwarder.shared.isCapturing else { return }
        keysPressedForRemote.insert(event.keyCode)
        onInput?(.key(keyCode: event.keyCode, isDown: true, isRepeat: event.isARepeat, modifiers: modifiers(event)))
    }

    /// Where a press goes: a repeat goes where its first press went, a new press as `takesKeyForLocalInput` says.
    private func goesToLocalInput(_ event: NSEvent) -> Bool {
        if event.isARepeat {
            if keysPressedForLocalInput.contains(event.keyCode) { return true }
            if keysPressedForRemote.contains(event.keyCode) { return false }
        }
        return takesKeyForLocalInput(keyCode: event.keyCode, modifiers: modifiers(event))
    }

    override func keyUp(with event: NSEvent) {
        // The release goes where the press went: the input method had it, so the server never saw the key down.
        if keysPressedForLocalInput.remove(event.keyCode) != nil { return }
        // Only the release of a press this view sent: a release with no press here was never down on the server (its press
        // went to the tap, which releases what it holds when the window stops being key, or came before this window was key).
        guard keysPressedForRemote.remove(event.keyCode) != nil else { return }
        onInput?(.key(keyCode: event.keyCode, isDown: false, isRepeat: false, modifiers: modifiers(event)))
    }

    /// Only while the mode is on: otherwise the view takes no part in text input.
    override var inputContext: NSTextInputContext? {
        isLocalInputEnabled ? super.inputContext : nil
    }

    func clearMarkedText() {
        markedText = nil
        markedSelection = NSRange(location: 0, length: 0)
        markedTextView.isHidden = true
        markedTextView.text = NSAttributedString()
    }

    /// Puts the box of the text being composed on the remote caret (bottom left when it is not known), inside the view.
    func positionMarkedText() {
        guard let markedText else { return }
        let caret = caretRectInView() ?? NSRect(x: 24, y: 24, width: 1, height: 18)
        let lineHeight = min(max(caret.height, 14), 64)
        markedTextView.lineHeight = lineHeight
        // The server's font size where it knows it (M-43: lines with extra spacing made the guess too big); otherwise
        // the remote line's height is taken as about 1.3 times its font size.
        let fontSize = remoteFontSize.flatMap { size in videoScale().map { size * $0 } } ?? lineHeight / 1.3
        markedTextView.text = styledMarkedText(markedText, fontSize: min(max(fontSize, 9), 64))
        let size = markedTextView.intrinsicContentSize
        let x = min(max(caret.minX, 0), max(bounds.width - size.width, 0))
        let y = min(max(caret.midY - size.height / 2, 0), max(bounds.height - size.height, 0))
        markedTextView.frame = NSRect(origin: NSPoint(x: x, y: y), size: size)
        markedTextView.isHidden = false
    }

    /// This view's points per remote point.
    private func videoScale() -> CGFloat? {
        guard videoAspectSize.width > 0, videoAspectSize.height > 0 else { return nil }
        return min(bounds.width / videoAspectSize.width, bounds.height / videoAspectSize.height)
    }

    /// `remoteCaret` in this view's coordinates, following the video's scale and place.
    private func caretRectInView() -> NSRect? {
        guard let caret = remoteCaret, let scale = videoScale() else { return nil }
        let video = CGSize(width: videoAspectSize.width * scale, height: videoAspectSize.height * scale)
        let origin = videoCanvasSize == nil
            ? CGPoint(x: (bounds.width - video.width) / 2, y: (bounds.height - video.height) / 2)
            : CGPoint(x: 0, y: bounds.height - video.height)
        // The view is not flipped; the caret's y runs down from the video's top.
        return NSRect(x: origin.x + caret.minX * scale, y: origin.y + video.height - caret.maxY * scale,
                      width: max(caret.width * scale, 1), height: caret.height * scale)
    }

    override func flagsChanged(with event: NSEvent) {
        guard !KeyboardForwarder.shared.isCapturing else { return }
        // The Globe key stays on this Mac (G-63), and a change that names no modifier key is not sent (G-88), as in the key taps.
        guard KeyForwardingPolicy.sendsModifierChange(keyCode: event.keyCode) else { return }
        onInput?(.flagsChanged(keyCode: event.keyCode, modifiers: modifiers(event)))
    }

    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        guard window?.isKeyWindow == true, !KeyboardForwarder.shared.isCapturing,
              !KeyForwardingPolicy.isReserved(keyCode: event.keyCode, modifiers: modifiers(event)) else { return false }
        keyDown(with: event)
        return true
    }
}

/// A hosting view that lets every click through to the view below it.
private final class PassthroughHostingView<Content: View>: NSHostingView<Content> {
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
}

/// The border is visual only; mouse events keep reaching the remote canvas beneath it.
private final class BorderView: NSView {
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
}

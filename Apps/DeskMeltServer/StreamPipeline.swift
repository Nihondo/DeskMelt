import CoreVideo
import DMLocalization
import DMProtocol
import DMTransport
import DMVideo
import Foundation
import os
@preconcurrency import ScreenCaptureKit
import Synchronization

/// Capture → encode → send for one window (or display), plus following the window as it moves, resizes, changes tabs or closes.
/// State is confined to `queue`, which is also the capture queue.
final class StreamPipeline: @unchecked Sendable {
    typealias Sender = @Sendable (WireMessage, _ completion: @escaping @Sendable (Bool) -> Void) -> Void

    /// Frames being encoded or waiting for the network. New frames are skipped beyond this,
    /// so a slow link shows a lower frame rate instead of a growing delay.
    private static let maxFramesEncoding = 2
    /// A still screen is re-sent once at high quality after this long without changes.
    private static let refineDelay: TimeInterval = 0.35
    /// A frame that looked unchanged by its dirty rectangles is compared as a whole this long after: the rectangles can
    /// leave out part of a change, and the next capture may not come until the window changes again.
    private static let settleDelay: TimeInterval = 0.12
    /// After the last input to the window, its picture is fetched again (apart from the stream) at these delays, to catch
    /// a change the stream showed late; see `WindowCaptureSession.captureNow`. Counted from the latest input, so that a
    /// held key (an input every 30 ms or so) does not fetch at every repeat, and the end of the change is caught soon.
    private static let freshChecksAfterInput: [TimeInterval] = [0.03, 0.1, 0.25, 0.6]
    /// Only a virtual machine's display was seen showing a window late (2026-11-17: mac-vm late, mac-server not), so the
    /// extra captures are made only there (`kern.hv_vmm_present`).
    private static let checksFreshPictures: Bool = {
        var value: Int32 = 0
        var size = MemoryLayout<Int32>.size
        return sysctlbyname("kern.hv_vmm_present", &value, &size, nil, 0) == 0 && value == 1
    }()
    private static let captureLog = Logger(subsystem: "com.dmng.deskmelt.DeskMeltServer", category: "capture")
    /// A size change recreates the encoder and sends a key frame, so live resizing is applied at most this often.
    private static let resizeInterval: TimeInterval = 0.15
    /// Follow-up filter refresh after a sheet or a window appears: on first ⌘S, `openAndSavePanelService` may not yet be
    /// on screen when `kAXSheetCreatedNotification` arrives, and a dialog inside the window may not be either (G-93).
    /// A window that has just taken the focus may be listed by Accessibility only about 0.4 s later (Finder's ⌘N,
    /// G-100), hence the second one.
    private static let filterFollowUpDelays: [TimeInterval] = [0.2, 0.6]
    /// Counts `refreshFilterNowAndLater` calls (on `queue`).
    private var filterFollowUpGeneration: UInt64 = 0

    let streamID: UInt32
    let parentStreamID: UInt32?
    private(set) var encoding: EncodingProfile
    /// What the client asked for: a size the low-latency encoder could not take does not keep the next size from it.
    private let requestsLowLatency: Bool
    /// `encoding` as the client asked for it, for a child stream of this one: a size of this window that the low-latency
    /// encoder could not take does not take it from the child (review 2b84075..88e8c73, agy R14).
    var requestedEncoding: EncodingProfile {
        var requested = encoding
        requested.lowLatency = requestsLowLatency
        return requested
    }
    private let queue: DispatchQueue
    private let send: Sender
    /// A window of the app was created or got the focus (G-99): the session decides whether to open it.
    private let onChildWindow: @Sendable (CGWindowID, UserOpenedWindowRule.Trigger) -> Void
    /// The stream shows another window now: a native tab was switched.
    private let onWindowSwitch: @Sendable (WindowInfo) -> Void
    private let onEnded: @Sendable (String) -> Void
    private let currentWindow: Mutex<WindowInfo>
    private var capture: WindowCaptureSession?
    private var encoder: VideoEncoder?
    private var tracker: WindowTracker?
    private var needsKeyFrame = true
    private var framesEncoding = 0
    /// Frames sent but not yet acknowledged by the client. Limiting them (rather than waiting for TCP to take the
    /// data) keeps frames from piling up in the send buffer when the network slows down.
    private var acks = AckTracker()
    /// The most recent frame, kept to re-send it sharper once the screen stays still.
    private var latestFrame: (pixelBuffer: CVPixelBuffer, captureTime: UInt64)?
    /// The frame last handed to the encoder; new frames are compared with it.
    private var lastSent: CVPixelBuffer?
    /// The window's rounded corners in frames of the current size (M-08), made again when the size changes.
    private var cornerMask: CornerMask?
    /// When a frame of this size last showed no corner to fill (a square or maximized window): such a frame is read again
    /// at most once a second, not for every frame (review 2b84075..88e8c73, agy R6).
    private var squareCorners: (width: Int, height: Int, at: TimeInterval)?
    /// Possibly changed pixels of frames that were skipped (encoder or network busy) since `lastSent`.
    private var pendingRegion = CGRect.null
    private var isRefined = true
    private var refineGeneration = 0
    private var isSettleScheduled = false
    private var freshGeneration = 0
    /// Replaced in `init` once the encoder (and so the resolution's recommended rate) exists.
    private var bitrate = BitrateController(maximumBitRate: BitrateController.minimumBitRate)
    private var frameSequence: UInt32 = 0
    private var isMinimized = false
    /// What the client asked for with `setStreamActivity`. A minimized window is suspended whatever it asked.
    private var requestedActivity = StreamActivity.active
    /// When the last frame went to the encoder; a background stream waits `StreamActivity.backgroundFrameInterval` after it.
    private var lastSentAt = Date.distantPast
    private var isStopped = false
    private var captureStartWatch = CaptureStartWatch()
    private var isResizeScheduled = false
    private var lastResize = Date.distantPast
    private var statsTimer: DispatchSourceTimer?
    private var stats = Counters()
    private var scaleController: CaptureScaleController
    /// The server-side cap: the server display's scale, lowered to 1 on Intel Macs (`EncodingProfile.scale`).
    private let serverScaleLimit: Double
    private let preferences: Mutex<(clientScale: Double, priority: StreamPriority)>

    /// Client preferences, inherited by streams for this window's dialogs. Safe from any thread.
    var clientScale: Double { preferences.withLock { $0.clientScale } }
    var priority: StreamPriority { preferences.withLock { $0.priority } }

    /// Accumulated between two `serverStats` messages.
    private struct Counters {
        var start = Date()
        var captured = 0
        var skipped = 0
        var sent = 0
        var encodeTotal = 0.0
        var encodeMax = 0.0
        var encoded = 0
        var changedAreaTotal = 0.0
        var unchanged = 0
        /// Frames the dirty rectangles called unchanged but that differed from the last one sent.
        var recovered = 0
        var lastDirtyUnion: CGRect?
        var lastDirtyCount = 0
    }

    /// The window the stream shows now; it changes when a native tab is switched. Safe from any thread.
    var window: WindowInfo { currentWindow.withLock { $0 } }

    private let presence = Mutex(WindowPresence())
    /// The window is being closed or is minimized (`WindowPresence`, G-109). Safe from any thread.
    var hasLeftTheScreen: Bool { presence.withLock { $0.hasLeftTheScreen } }

    init(streamID: UInt32, parentStreamID: UInt32? = nil, source: StreamSource, content: SCShareableContent,
         encoding: EncodingProfile, clientScale: Double, priority: StreamPriority, videoLimit: VideoSizeLimit? = nil,
         includesOwnApps: Bool = false, send: @escaping Sender, onChildWindow: @escaping @Sendable (CGWindowID, UserOpenedWindowRule.Trigger) -> Void,
         onWindowSwitch: @escaping @Sendable (WindowInfo) -> Void = { _ in },
         onEnded: @escaping @Sendable (String) -> Void) throws {
        self.streamID = streamID
        self.parentStreamID = parentStreamID
        self.encoding = encoding
        requestsLowLatency = encoding.lowLatency
        self.send = send
        self.onChildWindow = onChildWindow
        self.onWindowSwitch = onWindowSwitch
        self.onEnded = onEnded
        currentWindow = Mutex(source.info)
        queue = DispatchQueue(label: "DeskMelt.stream.\(streamID)", qos: .userInteractive)
        preferences = Mutex((clientScale, priority))
        let displayScale = switch source {
        case .window(let window): WindowCaptureSession.displayScale(of: window, in: content)
        case .display(let display, _): WindowCaptureSession.displayScale(of: display)
        }
        serverScaleLimit = encoding.scale == .native ? displayScale : 1
        scaleController = CaptureScaleController(limit: min(serverScaleLimit, clientScale), priority: priority,
                                                 frameRate: encoding.maxFrameRate, nativeScale: displayScale)

        let frameHandler: WindowCaptureSession.FrameHandler = { [weak self] pixelBuffer, captureTime, changedRegion, dirtyUnion, dirtyCount in
            self?.stats.lastDirtyUnion = dirtyUnion
            self?.stats.lastDirtyCount = dirtyCount
            self?.handleFrame(pixelBuffer, captureTime: captureTime, changedRegion: changedRegion)
        }
        let stopHandler: WindowCaptureSession.StopHandler = { [weak self] error in self?.end(reason: error.clientDescription) }
        let capture = switch source {
        case .window(let window):
            try WindowCaptureSession(window: window, content: content, scale: scaleController.scale, videoLimit: videoLimit,
                                     frameRate: encoding.maxFrameRate, queue: queue, frameHandler: frameHandler, stopHandler: stopHandler)
        case .display(let display, _):
            try WindowCaptureSession(display: display, content: content, scale: scaleController.scale, videoLimit: videoLimit,
                                     frameRate: encoding.maxFrameRate, queue: queue, includesOwnApps: includesOwnApps, frameHandler: frameHandler, stopHandler: stopHandler)
        }
        // Created up front so that `streamStarted` reports the encoding actually in use (low-latency may fall back).
        let encoder = try VideoEncoder(configuration: .init(
            codec: encoding.codec, lowLatency: encoding.lowLatency, width: capture.pixelSize.width,
            height: capture.pixelSize.height, frameRate: encoding.maxFrameRate))
        self.encoding.lowLatency = encoder.configuration.lowLatency
        Self.logEncoderChoice(encoder, streamID: streamID)
        bitrate = BitrateController(maximumBitRate: encoder.configuration.bitRate)
        self.capture = capture
        self.encoder = encoder
    }

    func start() async throws -> StreamStarted {
        try await capture?.start()
        let initial = window
        let (tracker, closeButtonOrigin) = await MainActor.run {
            // A display has nothing to follow: no moves, title, buttons or windows of its own.
            let tracker = initial.isDisplay ? nil : WindowTracker(windowID: initial.windowID, processID: initial.processID,
                                                                  frameHint: initial.frame) {
                [weak self] event in
                guard let self else { return }
                queue.async { self.handle(event) }
            }
            // A window past the screen's edge is black there and cannot be clicked there (M-24).
            tracker?.bringOnScreen()
            return (tracker, tracker?.closeButtonOrigin)
        }
        // The client lines its own window buttons up with the remote ones.
        currentWindow.withLock { $0.closeButtonOrigin = closeButtonOrigin }
        Logger(subsystem: "com.dmng.deskmelt.DeskMeltServer", category: "session")
            .info("stream \(self.streamID) window \(initial.windowID): close button at \(String(describing: closeButtonOrigin), privacy: .public)")
        let info = window
        queue.async { [self] in
            self.tracker = tracker
            startStatsTimer()
            watchCaptureStart()
        }
        return StreamStarted(streamID: streamID, window: info, encoding: encoding, parentStreamID: parentStreamID)
    }

    /// Ends a stream whose capture never delivers a sample (`CaptureStartWatch`, G-81), instead of leaving the client a black
    /// window. Runs on the queue until the first sample.
    private func watchCaptureStart() {
        guard !isStopped, let capture else { return }
        let session = SessionMonitor.current(includesSystemDialog: false)
        let canCapture = !session.isScreenLocked && session.isOnConsole && CGDisplayIsAsleep(CGMainDisplayID()) == 0
        switch captureStartWatch.check(hasDeliveredSample: capture.hasDeliveredSample, canCapture: canCapture,
                                       now: ProcessInfo.processInfo.systemUptime) {
        case .delivered:
            break
        case .waiting:
            queue.asyncAfter(deadline: .now() + CaptureStartWatch.checkInterval) { [weak self] in self?.watchCaptureStart() }
        case .failed:
            Self.captureLog.error("stream \(self.streamID): no sample within \(CaptureStartWatch.timeout, privacy: .public) s of starting the capture (replayd may be out of file descriptors)")
            end(reason: L10n.text("No picture came for this window: the remote Mac's screen capture did not start. Restarting the remote Mac fixes this."))
        }
    }

    func acknowledge(_ frameSequence: UInt32) {
        queue.async { [self] in acks.didAcknowledge(frameSequence, at: ProcessInfo.processInfo.systemUptime) }
    }

    /// How long a requested key frame waits for the next captured frame before the latest picture is encoded instead.
    private static let keyFrameFallbackDelay: TimeInterval = 0.15

    func requestKeyFrame() {
        queue.async { [self] in
            needsKeyFrame = true
            Self.captureLog.info("stream \(self.streamID): key frame requested")
            // A window that is captured as it changes makes the key frame from its next frame within a few milliseconds
            // (`handleFrame` skips the unchanged check while one is due); only when no frame comes is the latest picture used.
            queue.asyncAfter(deadline: .now() + Self.keyFrameFallbackDelay) { [weak self] in self?.sendKeyFrameFromLatest() }
        }
    }

    /// A window that is not captured while it does not change (seen on a virtual machine's display) delivers no new frame, so
    /// the key frame that was asked for would never be made (the client's decoder held its last picture back, or failed, and
    /// the window stayed black): the latest captured picture is encoded as the key frame. It carries the current time, as the
    /// Windows server's does: its own capture time would show as seconds of delay. A key frame that already went out, or no
    /// picture captured yet, makes this unnecessary or impossible.
    private func sendKeyFrameFromLatest(attempt: Int = 0) {
        guard !isStopped, needsKeyFrame, let frame = latestFrame, let encoder = encoder(for: frame.pixelBuffer) else { return }
        let captureTime = HostClock.now()
        if submit(frame.pixelBuffer, captureTime: captureTime, to: encoder, isRefinement: false) {
            // The only line that says the fallback (not the next captured frame) answered the request (G-52).
            Self.captureLog.info("stream \(self.streamID): no frame came after the key frame request, the latest picture was sent as the key frame (attempt \(attempt + 1))")
            latestFrame = (frame.pixelBuffer, captureTime)
            didSend(frame.pixelBuffer)
        } else if attempt < 20 {
            // Encoder or network busy: try again shortly, for as long as the key frame is still due.
            queue.asyncAfter(deadline: .now() + 0.1) { [weak self] in self?.sendKeyFrameFromLatest(attempt: attempt + 1) }
        }
    }

    /// One lossless picture of what the stream shows (`WindowCaptureSession.screenshot`).
    func screenshot(completion: @escaping @Sendable (Result<CGImage, Error>) -> Void) {
        queue.async { [self] in
            guard let capture else { return completion(.failure(ScreenshotFile.Failure.notShared)) }
            capture.screenshot(completion: completion)
        }
    }

    func resize(to size: CGSize) {
        queue.async { [self] in
            guard let tracker else { return }
            Task { @MainActor in tracker.resize(to: size) }
        }
    }

    func setMinimized(_ isMinimized: Bool) {
        queue.async { [self] in
            guard let tracker, isMinimized != self.isMinimized else { return }
            Task { @MainActor in tracker.setMinimized(isMinimized) }
        }
    }

    /// Presses the window's close button (the app may ask to save first); the stream ends when the window is gone.
    func closeWindow() {
        queue.async { [self] in
            guard let tracker else { return }
            Task { @MainActor in tracker.pressCloseButton() }
        }
    }

    func stop() {
        queue.async { [self] in
            isStopped = true
            tearDown()
        }
    }

    /// The client window moved to a display with another scale, or the user changed the priority.
    func setPreferences(clientScale: Double, priority: StreamPriority) {
        preferences.withLock { $0 = (clientScale, priority) }
        queue.async { [self] in
            if scaleController.setLimit(min(serverScaleLimit, clientScale), priority: priority) {
                capture?.setScale(scaleController.scale)
            }
            // Low quality halves the ceiling; leaving it, the rate climbs back as the network allows.
            if let configuration = encoder?.configuration {
                let previous = bitrate.bitRate
                bitrate.setMaximum(maximumBitRate(width: configuration.width, height: configuration.height, priority: priority))
                if bitrate.bitRate != previous { encoder?.setBitRate(bitrate.bitRate) }
            }
        }
    }

    /// The client shows the window, keeps it in the background, or is not watching (`setStreamActivity`).
    func setActivity(_ activity: StreamActivity) {
        queue.async { [self] in
            let previous = effectiveActivity
            requestedActivity = activity
            activityDidChange(from: previous)
        }
    }

    /// What the stream does now: the client's request, except that a minimized window sends nothing.
    private var effectiveActivity: StreamActivity { requestedActivity.effective(isMinimized: isMinimized) }

    private func activityDidChange(from previous: StreamActivity) {
        let current = effectiveActivity
        guard current != previous, !isStopped else { return }
        Self.captureLog.info("stream \(self.streamID): activity \(previous.rawValue, privacy: .public) -> \(current.rawValue, privacy: .public) (asked \(self.requestedActivity.rawValue, privacy: .public), minimized \(self.isMinimized, privacy: .public))")
        capture?.setMinimumFrameInterval(current.captureInterval)
        guard current == .active else { return }
        capture?.refreshFilterIfPending()
        // Back on the stage: what changed meanwhile goes out at once, and a picture that stayed as it was is sharpened again.
        scheduleSettleCheck()
        if !isRefined {
            refineGeneration += 1
            let generation = refineGeneration
            queue.asyncAfter(deadline: .now() + Self.refineDelay) { [weak self] in self?.refine(generation: generation) }
        }
    }

    /// Whether a captured frame is kept for later instead of being encoded. A key frame that was asked for (or the first
    /// one of the stream) always goes out. Holding a frame is like skipping one for a busy encoder: the reference chain stays
    /// intact, so nothing special is needed when the stream goes back to `active`.
    private func holdsFrames() -> Bool {
        effectiveActivity.holdsFrame(secondsSinceLastSent: Date().timeIntervalSince(lastSentAt), needsKeyFrame: needsKeyFrame)
    }

    /// A dialog or panel of this window now has its own stream; keep it out of this one.
    func excludeWindow(_ windowID: CGWindowID) {
        queue.async { [self] in capture?.excludeWindow(windowID) }
    }

    /// Draws a window that had a stream of its own in this window's picture again (its stream ended).
    func includeWindow(_ windowID: CGWindowID) {
        queue.async { [self] in capture?.includeWindow(windowID) }
    }

    // MARK: Window changes

    private func handle(_ event: WindowTrackerEvent) {
        guard !isStopped else { return }
        presence.withLock { $0.note(event) }
        switch event {
        case .frame(let frame):
            let previous = window.frame
            currentWindow.withLock { $0.frame = frame }
            if frame.size == previous.size {
                capture?.update(frame: frame)
            } else {
                scheduleResize()
            }
        case .title(let title):
            currentWindow.withLock { $0.title = title }
            sendWindowChanged()
        case .minimized(let isMinimized):
            let previous = effectiveActivity
            self.isMinimized = isMinimized
            activityDidChange(from: previous)
            if !isMinimized { capture?.refreshFilterIfPending() }
            sendWindowChanged()
        case .retargeted(let windowID, let frame, let title):
            currentWindow.withLock {
                $0.windowID = windowID
                $0.frame = frame
                $0.title = title
            }
            capture?.setTarget(windowID: windowID)
            capture?.update(frame: frame)
            sendWindowChanged()
            onWindowSwitch(window)
        case .closing:
            break
        case .closed:
            end(reason: L10n.text("The window was closed."))
        case .windowCreated(let windowID):
            onChildWindow(windowID, .created)
            refreshFilterNowAndLater()
        case .otherWindowFocused(let windowID):
            onChildWindow(windowID, .focused)
            // Finder's ⌘N window comes with no window-created notification, only this one; when the focus left this
            // window its filter was made before Accessibility listed the new window, which was then drawn here as an
            // untitled normal-layer window over this one (G-100, 2026-12-16).
            refreshFilterNowAndLater()
        case .sheetCreated:
            refreshFilterNowAndLater()
        case .focused(let isFocused):
            capture?.setFocused(isFocused)
        }
    }

    /// Refreshes the filter now and again after each of `filterFollowUpDelays`: a new sheet's or dialog's window may not
    /// be on screen yet when its notification arrives, and the filter lists only on-screen windows (G-87, G-93); a new
    /// window may not be in Accessibility's list yet, and an unlisted window over this one is drawn here (G-100).
    /// Several notifications in a row (the focus moving, a window created) keep only the latest one's follow-ups.
    private func refreshFilterNowAndLater() {
        capture?.refreshFilter()
        filterFollowUpGeneration &+= 1
        let generation = filterFollowUpGeneration
        for delay in Self.filterFollowUpDelays {
            queue.asyncAfter(deadline: .now() + delay) { [weak self] in
                guard let self, !self.isStopped, self.filterFollowUpGeneration == generation else { return }
                self.capture?.refreshFilter()
            }
        }
    }

    private func scheduleResize() {
        guard !isResizeScheduled else { return }
        isResizeScheduled = true
        let wait = max(0, Self.resizeInterval - Date().timeIntervalSince(lastResize))
        queue.asyncAfter(deadline: .now() + wait) { [self] in
            isResizeScheduled = false
            guard !isStopped else { return }
            lastResize = Date()
            capture?.update(frame: window.frame)
            sendWindowChanged()
        }
    }

    private func sendWindowChanged() {
        send(.control(.windowChanged(WindowChanged(streamID: streamID, window: window, isMinimized: isMinimized)))) { _ in }
    }

    // MARK: Frames

    private func handleFrame(_ pixelBuffer: CVPixelBuffer, captureTime: UInt64, changedRegion: CGRect) {
        guard !isStopped, let encoder = encoder(for: pixelBuffer) else { return }
        squareOffCorners(pixelBuffer)
        let frameArea = Double(CVPixelBufferGetWidth(pixelBuffer) * CVPixelBufferGetHeight(pixelBuffer))
        stats.captured += 1
        stats.changedAreaTotal += Double(changedRegion.width * changedRegion.height) / max(frameArea, 1)
        latestFrame = (pixelBuffer, captureTime)
        // ScreenCaptureKit keeps delivering frames of a still window, and its dirty rectangles can cover pixels that
        // did not change; compare with the frame last sent before encoding anything.
        let region = pendingRegion.union(changedRegion)
        if holdsFrames() {
            let whole = CGRect(x: 0, y: 0, width: CVPixelBufferGetWidth(pixelBuffer), height: CVPixelBufferGetHeight(pixelBuffer))
            pendingRegion = (region.isNull || region.isEmpty) ? whole : region
            return
        }
        if !needsKeyFrame, let lastSent {
            if FrameDiff.isUnchanged(pixelBuffer, lastSent, reportedRegion: region) {
                stats.unchanged += 1
                pendingRegion = .null
                scheduleSettleCheck()
                return
            }
            if region.isNull || region.isEmpty {
                // Reported as nothing, and it differs: the rectangles cannot be trusted.
                stats.recovered += 1
                Self.captureLog.info("stream \(self.streamID): a frame changed with no dirty rectangle")
            }
        }
        guard submit(pixelBuffer, captureTime: captureTime, to: encoder, isRefinement: false) else {
            let whole = CGRect(x: 0, y: 0, width: CVPixelBufferGetWidth(pixelBuffer), height: CVPixelBufferGetHeight(pixelBuffer))
            pendingRegion = (region.isNull || region.isEmpty) ? whole : region
            return
        }
        didSend(pixelBuffer)
    }

    /// Input was sent to the window: whatever it changes is checked for on the screen itself, not only in the stream.
    /// Safe from any thread.
    func noteInput() {
        guard Self.checksFreshPictures else { return }
        queue.async { [self] in
            guard !isStopped else { return }
            // A later input starts the checks again from itself.
            freshGeneration += 1
            let generation = freshGeneration
            for delay in Self.freshChecksAfterInput {
                queue.asyncAfter(deadline: .now() + delay) { [self] in
                    if generation == freshGeneration { checkFresh(generation: generation) }
                }
            }
        }
    }

    private func checkFresh(generation: Int) {
        guard !isStopped, effectiveActivity == .active, let capture, let lastSent else { return }
        let basis = ObjectIdentifier(lastSent)
        capture.captureNow { [weak self] pixelBuffer in
            guard let self, let pixelBuffer else { return }
            queue.async { self.handleFresh(pixelBuffer, generation: generation, basis: basis) }
        }
    }

    /// The window as it is now: sent when it differs from the last frame sent, whatever the stream said. Ignored when
    /// another input or a frame sent while the capture was in flight overtook it.
    private func handleFresh(_ pixelBuffer: CVPixelBuffer, generation: Int, basis: ObjectIdentifier) {
        guard !isStopped, generation == freshGeneration, !needsKeyFrame,
              let lastSent, ObjectIdentifier(lastSent) == basis, let encoder = encoder(for: pixelBuffer) else { return }
        squareOffCorners(pixelBuffer)
        let whole = CGRect(x: 0, y: 0, width: CVPixelBufferGetWidth(pixelBuffer), height: CVPixelBufferGetHeight(pixelBuffer))
        guard !FrameDiff.isEqual(pixelBuffer, lastSent, in: whole) else { return }
        let captureTime = HostClock.now()
        latestFrame = (pixelBuffer, captureTime)
        if submit(pixelBuffer, captureTime: captureTime, to: encoder, isRefinement: false) {
            stats.recovered += 1
            Self.captureLog.info("stream \(self.streamID): the screen differed from the last frame sent, which the stream had not shown")
            didSend(pixelBuffer)
        } else {
            scheduleSettleCheck()
        }
    }

    /// ScreenCaptureKit leaves its black background outside a window's rounded corners; a client whose windows have a
    /// smaller radius (macOS 26 shown on macOS 27, an iPad) would show it. Each new frame's corners take the color just
    /// inside them before it is compared or encoded (M-08). Not for an entire screen.
    private func squareOffCorners(_ pixelBuffer: CVPixelBuffer) {
        let window = self.window
        guard !window.isDisplay, window.frame.width > 0 else { return }
        if cornerMask?.matches(pixelBuffer) != true {
            let width = CVPixelBufferGetWidth(pixelBuffer), height = CVPixelBufferGetHeight(pixelBuffer)
            let now = ProcessInfo.processInfo.systemUptime
            if let square = squareCorners, square.width == width, square.height == height, now - square.at < 1 { return }
            cornerMask = CornerMask(pixelBuffer, pixelsPerPoint: Double(width) / window.frame.width)
            squareCorners = cornerMask == nil ? (width, height, now) : nil
        }
        cornerMask?.fill(pixelBuffer)
    }

    /// A frame went to the encoder: later frames are compared with it, and a still screen is refined after a while.
    private func didSend(_ pixelBuffer: CVPixelBuffer) {
        lastSent = pixelBuffer
        lastSentAt = Date()
        pendingRegion = .null
        isRefined = false
        refineGeneration += 1
        let generation = refineGeneration
        queue.asyncAfter(deadline: .now() + Self.refineDelay) { [weak self] in self?.refine(generation: generation) }
    }

    /// Once the frames have been judged unchanged for a moment, compares the latest one with the last sent as a whole and
    /// sends it if it differs. At most one check waits at a time: a still window delivers frames all the time, and a
    /// check that each of them put off would never run.
    private func scheduleSettleCheck() {
        guard !isSettleScheduled else { return }
        isSettleScheduled = true
        queue.asyncAfter(deadline: .now() + Self.settleDelay) { [weak self] in self?.settle() }
    }

    private func settle() {
        isSettleScheduled = false
        guard !isStopped, effectiveActivity == .active, !needsKeyFrame, let encoder, let frame = latestFrame, let lastSent else { return }
        let whole = CGRect(x: 0, y: 0, width: CVPixelBufferGetWidth(frame.pixelBuffer), height: CVPixelBufferGetHeight(frame.pixelBuffer))
        guard !FrameDiff.isEqual(frame.pixelBuffer, lastSent, in: whole) else { return }
        // The dirty rectangles left out part of a change; nothing newer has come to carry it.
        if submit(frame.pixelBuffer, captureTime: frame.captureTime, to: encoder, isRefinement: false) {
            stats.recovered += 1
            Self.captureLog.info("stream \(self.streamID): a frame differed from the last sent after its dirty rectangles said not")
            didSend(frame.pixelBuffer)
        } else {
            // Encoder or network busy: try again shortly.
            scheduleSettleCheck()
        }
    }

    /// Re-sends the latest frame once at high quality when the screen has stayed still: the extra bits sharpen
    /// text that was blurred while it was changing.
    private func refine(generation: Int) {
        // Not while the stream is in the background: nobody sees the sharper picture, and it is sent again on the way back.
        guard generation == refineGeneration, !isRefined, !isStopped, effectiveActivity == .active,
              let encoder, let frame = latestFrame else { return }
        if submit(frame.pixelBuffer, captureTime: frame.captureTime, to: encoder, isRefinement: true) {
            isRefined = true
            lastSent = frame.pixelBuffer
            pendingRegion = .null
        } else {
            // Encoder or network busy: try again shortly, unless the screen changes meanwhile.
            queue.asyncAfter(deadline: .now() + 0.1) { [weak self] in self?.refine(generation: generation) }
        }
    }

    /// Encodes a frame unless the encoder or the network is busy. Skipping before encoding keeps the reference chain
    /// intact, so no key frame is needed afterwards. Returns false when the frame was skipped.
    private func submit(_ pixelBuffer: CVPixelBuffer, captureTime: UInt64, to encoder: VideoEncoder, isRefinement: Bool) -> Bool {
        acks.expire(at: ProcessInfo.processInfo.systemUptime)
        guard framesEncoding < Self.maxFramesEncoding, acks.unacknowledged < acks.limit(frameRate: encoding.maxFrameRate) else {
            stats.skipped += 1
            return false
        }
        let forceKeyFrame = needsKeyFrame
        needsKeyFrame = false
        framesEncoding += 1
        if isRefinement { encoder.setRefining(true) }
        let submitted = Date()
        encoder.encode(pixelBuffer, captureTime: captureTime, forceKeyFrame: forceKeyFrame) { [weak self] result in
            let milliseconds = Date().timeIntervalSince(submitted) * 1000
            guard let self else { return }
            queue.async {
                if isRefinement { encoder.setRefining(false) }
                self.didEncode(result, milliseconds: milliseconds, isRefinement: isRefinement)
            }
        }
        return true
    }

    private func startStatsTimer() {
        let timer = DispatchSource.makeTimerSource(queue: queue)
        timer.schedule(deadline: .now() + 1, repeating: 1)
        timer.setEventHandler { [weak self] in self?.sendStats() }
        timer.resume()
        statsTimer = timer
    }

    /// Samples the color just right of macOS's sharing indicator (which covers the window buttons), so that clients
    /// can hide the indicator behind their own buttons with it; sends it when it changed.
    private func updateButtonBackground() {
        guard let origin = window.closeButtonOrigin, let (buffer, _) = latestFrame, window.frame.width > 0 else { return }
        // The indicator spans about 12 pt beyond the outer buttons (16 pt each, 23 pt apart).
        let point = CGPoint(x: origin.x + 8 + 46 + 18, y: origin.y + 8)
        let pixelsPerPoint = Double(CVPixelBufferGetWidth(buffer)) / window.frame.width
        guard let color = FrameColor.color(in: buffer, at: CGPoint(x: point.x * pixelsPerPoint, y: point.y * pixelsPerPoint)),
              window.buttonBackground.map({ color.differs(from: $0) }) ?? true else { return }
        currentWindow.withLock { $0.buttonBackground = color }
        sendWindowChanged()
    }

    private func sendStats() {
        guard !isStopped else { return }
        updateButtonBackground()
        let current = stats
        stats = Counters()
        let averageEncode = current.encoded > 0 ? current.encodeTotal / Double(current.encoded) : 0
        if scaleController.update(averageEncodeMilliseconds: averageEncode, encodedFrames: current.encoded) {
            capture?.setScale(scaleController.scale)
        }
        let queueDelay = acks.takeQueueDelay(at: ProcessInfo.processInfo.systemUptime)
        if bitrate.update(queueDelayMilliseconds: queueDelay) {
            encoder?.setBitRate(bitrate.bitRate)
        }
        let size = capture?.pixelSize ?? (width: 0, height: 0)
        send(.control(.serverStats(ServerStreamStats(
            streamID: streamID, interval: Date().timeIntervalSince(current.start), capturedFrames: current.captured,
            skippedFrames: current.skipped, sentFrames: current.sent,
            averageEncodeMilliseconds: averageEncode, maxEncodeMilliseconds: current.encodeMax,
            changedArea: current.captured > 0 ? current.changedAreaTotal / Double(current.captured) : 0,
            pixelWidth: size.width, pixelHeight: size.height, scale: scaleController.scale, bitRate: bitrate.bitRate,
            baseRoundTripMilliseconds: acks.baseRoundTrip.map { $0 * 1000 }, queueDelayMilliseconds: queueDelay,
            unchangedFrames: current.unchanged, lastDirtyUnion: current.lastDirtyUnion, lastDirtyCount: current.lastDirtyCount,
            sourceRect: capture?.sourceRect)))) { _ in }
    }

    /// Recreates the encoder when the capture size changed (window resized).
    private func encoder(for pixelBuffer: CVPixelBuffer) -> VideoEncoder? {
        let width = CVPixelBufferGetWidth(pixelBuffer)
        let height = CVPixelBufferGetHeight(pixelBuffer)
        if let encoder, encoder.configuration.width == width, encoder.configuration.height == height {
            return encoder
        }
        // The ceiling follows the resolution; the network-adapted rate carries over.
        bitrate.setMaximum(maximumBitRate(width: width, height: height, priority: priority))
        encoder = try? VideoEncoder(configuration: .init(
            codec: encoding.codec, lowLatency: requestsLowLatency, width: width, height: height,
            frameRate: encoding.maxFrameRate, bitRate: bitrate.bitRate))
        if let encoder { Self.logEncoderChoice(encoder, streamID: streamID) }
        needsKeyFrame = true
        return encoder
    }

    /// Says when the hardware encoder could not take the size (G-92).
    private static func logEncoderChoice(_ encoder: VideoEncoder, streamID: UInt32) {
        let configuration = encoder.configuration
        guard configuration.isSoftware else { return }
        captureLog.notice("stream \(streamID): no hardware encoder takes \(configuration.width)x\(configuration.height); using the software encoder")
    }

    private func maximumBitRate(width: Int, height: Int, priority: StreamPriority) -> Int {
        BitrateController.maximum(recommended: VideoEncoder.Configuration.recommendedBitRate(
            codec: encoding.codec, width: width, height: height, frameRate: encoding.maxFrameRate), priority: priority)
    }

    private func didEncode(_ result: Result<EncodedFrame, Error>?, milliseconds: Double, isRefinement: Bool) {
        stats.encoded += 1
        stats.encodeTotal += milliseconds
        stats.encodeMax = max(stats.encodeMax, milliseconds)
        framesEncoding -= 1
        guard !isStopped, case .success(let frame) = result else {
            if case .failure = result { needsKeyFrame = true }
            return
        }
        frameSequence &+= 1
        stats.sent += 1
        // A refinement is no sample of the path's queueing delay (W-23).
        acks.didSend(frameSequence, at: ProcessInfo.processInfo.systemUptime, bytes: frame.data.count, isSample: !isRefinement)
        send(.video(VideoPacket(streamID: streamID, frameSequence: frameSequence, frame: frame))) { _ in }
    }

    private func end(reason: String) {
        queue.async { [self] in
            guard !isStopped else { return }
            isStopped = true
            tearDown()
            onEnded(reason)
        }
    }

    private func tearDown() {
        statsTimer?.cancel()
        statsTimer = nil
        capture?.stop()
        capture = nil
        encoder = nil
        if let tracker {
            Task { @MainActor in tracker.stop() }
        }
        tracker = nil
    }
}

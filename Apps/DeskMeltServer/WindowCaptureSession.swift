import CoreMedia
import DMProtocol
import DMVideo
import Foundation
import os
@preconcurrency import ScreenCaptureKit

/// Captures the area of a window from its display, drawing only related apps (the window's app, input methods,
/// the file panel service). Unlike `SCContentFilter(desktopIndependentWindow:)` this includes IME candidate lists
/// and file panels (Phase 0 S1), and unrelated apps never cover the window. The area follows the window through
/// `update(frame:)`. Other windows of the same app are left out (see `exceptedWindows`). While another window of
/// the app has the focus, only this window and its sheets are drawn, so that menus and popovers opened from that
/// window do not show up here (see `isFocused`).
/// State is confined to the queue passed to `init`, which also receives the frames.
final class WindowCaptureSession: NSObject, SCStreamOutput, SCStreamDelegate, @unchecked Sendable {
    /// `changedRegion`: pixels that may differ from the previous frame (empty when ScreenCaptureKit reports no change,
    /// the whole frame when it reports nothing). `dirtyUnion` / `dirtyCount`: the reported rectangles (diagnostics).
    typealias FrameHandler = (CVPixelBuffer, _ captureTime: UInt64, _ changedRegion: CGRect, _ dirtyUnion: CGRect?, _ dirtyCount: Int) -> Void
    typealias StopHandler = (Error) -> Void

    private let processID: pid_t
    /// Requested pixels per point; the display's own scale is the upper bound.
    private var scale: Double
    /// The largest picture the client's decoder takes (`Hello.maxVideoWidth` / `maxVideoHeight`); the frames are scaled
    /// down into it, whatever the window's size and `scale` are. Nil: no limit.
    private let videoLimit: VideoSizeLimit?
    private let frameRate: Int
    /// Frames come at most this often instead of at `frameRate` (a stream nobody is looking at); nil: at `frameRate`.
    private var frameIntervalOverride: TimeInterval?
    private let queue: DispatchQueue
    private let frameHandler: FrameHandler
    private let stopHandler: StopHandler
    private var stream: SCStream?
    /// What the stream draws now, for `screenshot`.
    private var filter: SCContentFilter
    private var display: SCDisplay
    private var pointPixelScale: CGFloat
    private var windowFrame: CGRect
    private var targetWindowID: CGWindowID
    /// Windows shown by a stream of their own (dialogs and panels opened as child windows on the client).
    private var separatelyStreamedWindowIDs: Set<CGWindowID> = []
    /// Whether this window is the app's focused window. Only then are the app's popups (menus, popovers, IME
    /// candidates) drawn; they are new windows, so they can only be kept out by listing the windows to draw.
    private var isFocused = true
    private static let logger = Logger(subsystem: "com.dmng.deskmelt", category: "capture")
    /// Captures the whole display instead of a window (no app, nothing to follow).
    private let isDisplay: Bool
    private let includesOwnApps: Bool
    /// ScreenCaptureKit delivered a sample of any status (G-81: none comes when replayd has run out of file descriptors).
    /// Read on the capture queue.
    private(set) var hasDeliveredSample = false
    /// The order of `refreshFilter()` lookups: drops out-of-order completions and those after `stop()`, and remembers a
    /// refresh deferred while the window or app was off-screen. Read and changed on the capture queue.
    private var filterRefresh = FilterRefreshState()

    convenience init(window: SCWindow, content: SCShareableContent, scale: Double, videoLimit: VideoSizeLimit? = nil,
                     frameRate: Int, queue: DispatchQueue, frameHandler: @escaping FrameHandler, stopHandler: @escaping StopHandler) throws {
        guard let processID = window.owningApplication?.processID,
              let display = WindowCatalog.display(containing: window.frame, in: content) else {
            throw WindowCatalogError.windowNotFound(window.windowID)
        }
        let filter = Self.filter(display: display, processID: processID,
                                 exceptedWindows: Self.exceptedWindows(in: content, processID: processID, target: window.windowID,
                                                                       targetFrame: window.frame, separatelyStreamed: []),
                                 content: content)
        try self.init(filter: filter, display: display, frame: window.frame, targetWindowID: window.windowID,
                      processID: processID, isDisplay: false, scale: scale, videoLimit: videoLimit, frameRate: frameRate, queue: queue,
                      frameHandler: frameHandler, stopHandler: stopHandler)
    }

    /// Captures everything on the display (excluding DeskMelt's own windows unless `includesOwnApps` is true).
    convenience init(display: SCDisplay, content: SCShareableContent, scale: Double, videoLimit: VideoSizeLimit? = nil,
                     frameRate: Int, queue: DispatchQueue,
                     includesOwnApps: Bool = false, frameHandler: @escaping FrameHandler, stopHandler: @escaping StopHandler) throws {
        try self.init(filter: WindowCatalog.displayFilter(display, in: content, excludesOwnApps: !includesOwnApps),
                      display: display, frame: display.frame, targetWindowID: 0, processID: 0, isDisplay: true,
                      includesOwnApps: includesOwnApps, scale: scale, videoLimit: videoLimit, frameRate: frameRate, queue: queue,
                      frameHandler: frameHandler, stopHandler: stopHandler)
    }

    private init(filter: SCContentFilter, display: SCDisplay, frame: CGRect, targetWindowID: CGWindowID, processID: pid_t,
                 isDisplay: Bool, includesOwnApps: Bool = false, scale: Double, videoLimit: VideoSizeLimit?, frameRate: Int,
                 queue: DispatchQueue,
                 frameHandler: @escaping FrameHandler, stopHandler: @escaping StopHandler) throws {
        self.processID = processID
        self.isDisplay = isDisplay
        self.includesOwnApps = includesOwnApps
        self.scale = scale
        self.videoLimit = videoLimit
        self.frameRate = frameRate
        self.queue = queue
        self.frameHandler = frameHandler
        self.stopHandler = stopHandler
        self.display = display
        windowFrame = frame
        self.targetWindowID = targetWindowID
        pointPixelScale = CGFloat(filter.pointPixelScale)
        self.filter = filter
        super.init()

        let stream = SCStream(filter: filter, configuration: configuration(), delegate: self)
        try stream.addStreamOutput(self, type: .screen, sampleHandlerQueue: queue)
        self.stream = stream
    }

    /// Size of the frames for the current window size. Encoders want even dimensions for 4:2:0.
    var pixelSize: (width: Int, height: Int) {
        let geometry = geometry
        return (geometry.width, geometry.height)
    }

    /// The captured area aligned to the output pixels: origin on the pixel grid and size exactly the (even) frame
    /// size, trimming at most a pixel instead of scaling. Scaling 1649 points into 1648 pixels blurred text and made
    /// ScreenCaptureKit report the whole frame as changed on every frame.
    private var geometry: (sourceRect: CGRect, width: Int, height: Int) {
        let factor = min(CGFloat(scale), pointPixelScale)
        return geometry(factor: videoLimit?.limitedFactor(factor, forPointSize: windowFrame.size) ?? factor)
    }

    private func geometry(factor: CGFloat) -> (sourceRect: CGRect, width: Int, height: Int) {
        let local = windowFrame.offsetBy(dx: -display.frame.minX, dy: -display.frame.minY)
        let width = max(2, Int((local.width * factor).rounded(.down)) & ~1)
        let height = max(2, Int((local.height * factor).rounded(.down)) & ~1)
        let x = (local.minX * factor).rounded() / factor
        let y = (local.minY * factor).rounded() / factor
        return (CGRect(x: x, y: y, width: CGFloat(width) / factor, height: CGFloat(height) / factor), width, height)
    }

    func start() async throws {
        try await stream?.startCapture()
    }

    func stop() {
        filterRefresh.stop()
        stream?.stopCapture(completionHandler: nil)
        stream = nil
    }

    /// One picture of the captured area as it is on screen now, without compression and at the display's own
    /// resolution whatever the stream's scale is. Call on the capture queue; `completion` runs on another queue.
    func screenshot(completion: @escaping @Sendable (Result<CGImage, Error>) -> Void) {
        let area = geometry(factor: pointPixelScale)
        let configuration = SCStreamConfiguration()
        configuration.sourceRect = area.sourceRect
        configuration.width = area.width
        configuration.height = area.height
        configuration.pixelFormat = kCVPixelFormatType_32BGRA
        configuration.showsCursor = false
        let filter = filter
        Task {
            do {
                completion(.success(try await SCScreenshotManager.captureImage(contentFilter: filter, configuration: configuration)))
            } catch {
                completion(.failure(error))
            }
        }
    }

    /// A frame of the captured area as it is now, in the stream's format and size, taken apart from the stream: the
    /// stream's latest frame can show the window one change behind (a virtual machine's display showed a selection that
    /// grew only when the next change came). Call on the capture queue; `completion` runs on another queue.
    func captureNow(completion: @escaping @Sendable (CVPixelBuffer?) -> Void) {
        let configuration = configuration()
        let filter = filter
        Task {
            let sample = try? await SCScreenshotManager.captureSampleBuffer(contentFilter: filter, configuration: configuration)
            completion(sample.flatMap { CMSampleBufferGetImageBuffer($0) })
        }
    }

    /// Follows a moved or resized window. Call on the capture queue.
    func update(frame: CGRect) {
        windowFrame = frame
        if display.frame.contains(CGPoint(x: frame.midX, y: frame.midY)) {
            stream?.updateConfiguration(configuration(), completionHandler: nil)
            refreshFilterIfPending()
        } else {
            refreshFilter()
        }
    }

    /// Pixels per point of the display the window is on (2 for Retina).
    static func displayScale(of window: SCWindow, in content: SCShareableContent) -> Double {
        guard let display = WindowCatalog.display(containing: window.frame, in: content) else { return 1 }
        return displayScale(of: display)
    }

    static func displayScale(of display: SCDisplay) -> Double {
        Double(SCContentFilter(display: display, excludingWindows: []).pointPixelScale)
    }

    /// The captured area in the display's points (diagnostics).
    var sourceRect: CGRect { geometry.sourceRect }

    /// Changes the capture scale; the frames change size, so the pipeline restarts its encoder. Call on the capture queue.
    func setScale(_ scale: Double) {
        self.scale = scale
        stream?.updateConfiguration(configuration(), completionHandler: nil)
    }

    /// Delivers frames at most this often, or at the stream's own frame rate again (nil). Call on the capture queue.
    func setMinimumFrameInterval(_ interval: TimeInterval?) {
        guard interval != frameIntervalOverride else { return }
        frameIntervalOverride = interval
        stream?.updateConfiguration(configuration(), completionHandler: nil)
    }

    /// The stream now shows another window at the same place (native tab switch). Call on the capture queue.
    func setTarget(windowID: CGWindowID) {
        targetWindowID = windowID
        refreshFilter()
    }

    /// Call on the capture queue.
    func setFocused(_ isFocused: Bool) {
        guard isFocused != self.isFocused || filterRefresh.isPending else { return }
        self.isFocused = isFocused
        refreshFilter()
    }

    /// Leaves a window out because it has a stream of its own. Call on the capture queue.
    func excludeWindow(_ windowID: CGWindowID) {
        separatelyStreamedWindowIDs.insert(windowID)
        refreshFilter()
    }

    /// Draws a window left out by `excludeWindow` again: its own stream ended. Call on the capture queue.
    func includeWindow(_ windowID: CGWindowID) {
        guard separatelyStreamedWindowIDs.remove(windowID) != nil else { return }
        refreshFilter()
    }

    enum FilterRefreshDecision: Equatable {
        case apply
        case deferUntilOnScreen
    }

    /// The order of filter lookups (G-87): which completion still counts, and when a window that is back on screen looks
    /// again. A value, so that the order is tested without ScreenCaptureKit.
    struct FilterRefreshState: Equatable {
        private(set) var generation = 0
        private(set) var isInFlight = false
        /// A refresh was deferred because the window or app was off-screen (or the lookup failed).
        private(set) var isPending = false
        /// The window or app came back while a lookup ran: that lookup may have listed it off screen (review of G-87).
        private var cameBackDuringLookup = false

        /// A lookup starts; returns its generation.
        mutating func begin() -> Int {
            generation += 1
            isInFlight = true
            isPending = false
            cameBackDuringLookup = false
            return generation
        }

        /// The lookup of `generation` finished. False when its result no longer counts (a newer one started, or stopped).
        mutating func finish(_ generation: Int) -> Bool {
            guard generation == self.generation, isInFlight else { return false }
            isInFlight = false
            return true
        }

        /// The finished lookup could not be applied: it waits for the window. True when the window came back during the
        /// lookup, so that it looks again at once.
        mutating func deferUntilBack() -> Bool {
            isPending = true
            return cameBackDuringLookup
        }

        /// The window or app is back on screen. True when a deferred refresh should run now; while a lookup runs it is
        /// only noted, for `deferUntilBack`.
        mutating func cameBack() -> Bool {
            if isInFlight {
                cameBackDuringLookup = true
                return false
            }
            return isPending
        }

        mutating func stop() {
            generation += 1
            isInFlight = false
            isPending = false
            cameBackDuringLookup = false
        }
    }

    /// Whether an on-screen `SCShareableContent` snapshot has enough of the target to replace the stream's filter.
    /// While a window is minimized, hidden or on another Space it is absent from the on-screen list: applying that
    /// snapshot would replace the filter with an empty window or app list and leave the stream blank on return.
    static func filterRefreshDecision(isDisplay: Bool, isFocused: Bool, processID: pid_t, targetWindowID: CGWindowID,
                                      applicationPIDs: [pid_t], windowIDs: [CGWindowID]) -> FilterRefreshDecision {
        if isDisplay { return .apply }
        if isFocused {
            return applicationPIDs.contains(processID) ? .apply : .deferUntilOnScreen
        }
        return windowIDs.contains(targetWindowID) ? .apply : .deferUntilOnScreen
    }

    /// Picks up apps that started after the stream (e.g. the file panel service on the first ⌘S), new windows of the
    /// app that must be left out, and display changes. Uses `onScreenWindowsOnly: true` so listing off-screen windows
    /// cannot block replayd for seconds when macOS accumulates hidden windows (G-79). Call on the capture queue.
    func refreshFilter() {
        let generation = filterRefresh.begin()
        Task { [weak self] in
            guard let self else { return }
            let content = try? await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true)
            queue.async {
                guard self.filterRefresh.finish(generation) else { return }
                let isApplied = content.map { self.apply($0) } ?? false
                // The window came back while this lookup ran, which may have listed it off screen: look once more.
                if !isApplied, self.filterRefresh.deferUntilBack() { self.refreshFilter() }
            }
        }
    }

    /// The window or app is back on screen: re-runs a filter refresh that was deferred while it was off-screen. A lookup
    /// that is running is left to finish (restarting it on every move could keep it from ever finishing); if its list
    /// misses the window, it looks again. Call on the capture queue.
    func refreshFilterIfPending() {
        guard filterRefresh.cameBack() else { return }
        refreshFilter()
    }

    /// Replaces the stream's filter with one made from `content`. False when the window, its app or its display is not
    /// in the on-screen list: the refresh waits until it is back.
    private func apply(_ content: SCShareableContent) -> Bool {
        guard let stream else { return true }
        guard let display = WindowCatalog.display(containing: windowFrame, in: content) else { return false }
        let related = isDisplay ? [] : WindowCatalog.relatedApps(forProcessID: processID, in: content)
        let included = (!isDisplay && !isFocused) ? windowAndSheets(in: content) : []
        guard Self.filterRefreshDecision(
            isDisplay: isDisplay, isFocused: isFocused, processID: processID, targetWindowID: targetWindowID,
            applicationPIDs: related.map(\.processID), windowIDs: included.map(\.windowID)
        ) == .apply else { return false }
        self.display = display
        let excepted = (!isDisplay && isFocused)
            ? Self.exceptedWindows(in: content, processID: processID, target: targetWindowID,
                                   targetFrame: windowFrame, separatelyStreamed: separatelyStreamedWindowIDs)
            : []
        let filter: SCContentFilter
        if isDisplay {
            filter = WindowCatalog.displayFilter(display, in: content, excludesOwnApps: !includesOwnApps)
        } else if isFocused {
            filter = SCContentFilter(display: display, including: related, exceptingWindows: excepted)
        } else {
            filter = SCContentFilter(display: display, including: included)
        }
        if !isDisplay {
            let appWindows = content.windows.filter { $0.owningApplication?.processID == processID && $0.windowLayer == 0 }
                .map { String($0.windowID) }.joined(separator: " ")
            let chosen = (isFocused ? excepted : included).map { String($0.windowID) }.joined(separator: " ")
            Self.logger.debug("filter of window \(self.targetWindowID, privacy: .public): focused \(self.isFocused, privacy: .public), app windows [\(appWindows, privacy: .public)], \(self.isFocused ? "left out" : "drawn", privacy: .public) [\(chosen, privacy: .public)]")
        }
        pointPixelScale = CGFloat(filter.pointPixelScale)
        self.filter = filter
        stream.updateContentFilter(filter, completionHandler: nil)
        stream.updateConfiguration(configuration(), completionHandler: nil)
        return true
    }

    private static func filter(display: SCDisplay, processID: pid_t, exceptedWindows: [SCWindow],
                               content: SCShareableContent) -> SCContentFilter {
        SCContentFilter(display: display, including: WindowCatalog.relatedApps(forProcessID: processID, in: content),
                        exceptingWindows: exceptedWindows)
    }

    /// The window, what is attached to it (its sheets, its dialogs and panels inside it, Finder's title bar buttons:
    /// `attachedOwners`), the app's dialogs and panels inside it (`drawsOverTarget`) and file panel service windows over
    /// it, for drawing while another window of the app (or such a dialog) has the focus.
    private func windowAndSheets(in content: SCShareableContent) -> [SCWindow] {
        let topLevel = AXWindowController.topLevelKinds(processID: processID)
        let owners = Self.attachedOwners(processID: processID, topLevel: topLevel)
        let isDrawnByItself = { (window: SCWindow) -> Bool in
            if window.windowID == self.targetWindowID { return true }
            if self.separatelyStreamedWindowIDs.contains(window.windowID) { return false }
            if let kind = topLevel[window.windowID] {
                return Self.drawsOverTarget(layer: window.windowLayer, frame: window.frame, kind: kind, targetFrame: self.windowFrame)
            }
            return window.windowLayer == 0 && window.frame.intersects(self.windowFrame)
        }
        let byID = Dictionary(content.windows.map { ($0.windowID, $0) }, uniquingKeysWith: { first, _ in first })
        return content.windows.filter { window in
            if window.owningApplication?.processID == processID {
                if window.windowID == targetWindowID { return true }
                if separatelyStreamedWindowIDs.contains(window.windowID) { return false }
                // Attached to a window: drawn with it (G-100: Finder's title bar buttons of another window, listed by
                // Accessibility as small windows, brought that whole window into this one's picture).
                if owners[window.windowID] != nil {
                    let owner = Self.rootOwner(of: window.windowID, owners: owners,
                                               stoppingAt: separatelyStreamedWindowIDs.union([targetWindowID]))
                    return owner == targetWindowID || byID[owner].map(isDrawnByItself) == true
                }
                return isDrawnByItself(window)
            }
            return window.owningApplication?.bundleIdentifier.hasSuffix(".openAndSavePanelService") == true
                && window.frame.intersects(windowFrame)
        }
    }

    /// Windows of the same app that would otherwise show up in this window's area: those streamed separately, and the
    /// app's other top-level windows on the normal layer that are windows of their own (other documents), but not its
    /// dialogs and panels inside this window (`drawsOverTarget`), with what is attached to those left out too
    /// (`attachedOwners`).
    /// Sheets (save panels) are not top-level windows in Accessibility, so they stay. Deciding by position does not work:
    /// a sheet that has just been created is still sliding out of the title bar. Menus, popovers and IME candidate
    /// lists are on higher layers and stay as well.
    private static func exceptedWindows(in content: SCShareableContent, processID: pid_t, target: CGWindowID, targetFrame: CGRect,
                                        separatelyStreamed: Set<CGWindowID>) -> [SCWindow] {
        let topLevel = AXWindowController.topLevelKinds(processID: processID)
        let owners = attachedOwners(processID: processID, topLevel: topLevel)
        let isLeftOutByItself = { (window: SCWindow) -> Bool in
            guard window.windowID != target else { return false }
            if separatelyStreamed.contains(window.windowID) { return true }
            guard window.windowLayer == 0, let kind = topLevel[window.windowID] else { return false }
            return !drawsOverTarget(layer: window.windowLayer, frame: window.frame, kind: kind, targetFrame: targetFrame)
        }
        let appWindows = content.windows.filter { $0.owningApplication?.processID == processID }
        let leftOutByItself = Set(appWindows.filter(isLeftOutByItself).map(\.windowID))
        return appWindows.filter { window in
            guard window.windowID != target else { return false }
            if separatelyStreamed.contains(window.windowID) { return true }
            if owners[window.windowID] != nil {
                let owner = rootOwner(of: window.windowID, owners: owners, stoppingAt: separatelyStreamed.union([target]))
                return owner != target && leftOutByItself.contains(owner)
            }
            return leftOutByItself.contains(window.windowID)
        }
    }

    /// The window a window is attached to in the end: Finder's title bar buttons of a dialog that is itself attached to
    /// another window go with that window. Stops at a window in `stops` (the stream's own window, one streamed by itself).
    /// Each step goes to a larger window, so the chain ends.
    static func rootOwner(of windowID: CGWindowID, owners: [CGWindowID: CGWindowID], stoppingAt stops: Set<CGWindowID>) -> CGWindowID {
        var current = windowID
        for _ in 0..<owners.count {
            guard !stops.contains(current), let next = owners[current] else { break }
            current = next
        }
        return current
    }

    /// The window each of the app's normal-layer windows is attached to, if any: the nearest larger window behind it
    /// that holds it whole (a dialog or panel inside its window, Finder's title bar buttons on macOS 27, which come and
    /// go and which Accessibility lists as small windows titled "Window"), or for a window Accessibility does not list
    /// (a sheet, which may still be sliding out of the title bar), the nearest larger one behind it that it overlaps.
    /// The window server keeps an attached window just in front of its own.
    /// A window Accessibility knows as one of its own (`WindowCatalog.isChildWindow` false: a document window) is never
    /// attached, even when it lies inside a larger one.
    private static func attachedOwners(processID: pid_t, topLevel: [CGWindowID: AXWindowController.Kind]) -> [CGWindowID: CGWindowID] {
        let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
        let frontToBack: [AppWindow] = list.compactMap { info in
            guard (info[kCGWindowOwnerPID as String] as? Int).map(pid_t.init) == processID,
                  (info[kCGWindowLayer as String] as? Int) == 0,
                  let number = info[kCGWindowNumber as String] as? Int,
                  let bounds = info[kCGWindowBounds as String] as? NSDictionary,
                  let frame = CGRect(dictionaryRepresentation: bounds as CFDictionary) else { return nil }
            let id = CGWindowID(number)
            let kind = topLevel[id]
            return AppWindow(id: id, frame: frame, isListed: kind != nil, isOfItsOwn: kind.map { !WindowCatalog.isChildWindow($0) } ?? false)
        }
        let owners = attachedOwners(frontToBack: frontToBack)
        let order = frontToBack.map { "\($0.id)\($0.isListed ? "" : "*")@\(Int($0.frame.minX)),\(Int($0.frame.minY)),\(Int($0.frame.width))x\(Int($0.frame.height))" }
            .joined(separator: " ")
        let attached = owners.map { "\($0.key)->\($0.value)" }.sorted().joined(separator: " ")
        logger.debug("windows of pid \(processID, privacy: .public) front to back (* not in Accessibility): \(order, privacy: .public); attached \(attached, privacy: .public)")
        return owners
    }

    /// One of the app's normal-layer windows as `attachedOwners` sees it.
    struct AppWindow: Equatable {
        var id: CGWindowID
        var frame: CGRect
        /// Accessibility lists it as a window.
        var isListed: Bool
        /// Accessibility knows it as a window of its own (a document window).
        var isOfItsOwn = false
    }

    /// `attachedOwners(processID:topLevel:)` on a list of the app's normal-layer windows, front to back.
    static func attachedOwners(frontToBack windows: [AppWindow]) -> [CGWindowID: CGWindowID] {
        var owners: [CGWindowID: CGWindowID] = [:]
        for (index, window) in windows.enumerated() where !window.isOfItsOwn {
            let area = window.frame.width * window.frame.height
            let behind = windows[(index + 1)...].filter { $0.frame.width * $0.frame.height > area }
            if let holder = behind.first(where: { $0.frame.contains(window.frame) }) {
                owners[window.id] = holder.id
            } else if !window.isListed, let overlapped = behind.first(where: { $0.frame.intersects(window.frame) }) {
                owners[window.id] = overlapped.id
            }
        }
        return owners
    }

    /// Whether a top-level window of the app is drawn in the stream of `targetFrame`'s window: a dialog, alert or panel
    /// (what would be a child stream if it reached outside, `WindowCatalog.isChildWindow`) that lies inside it. G-93: an
    /// app-modal dialog in the middle of a large window (`display dialog`, layer 8 when it appears) was drawn nowhere —
    /// no child stream, as it does not reach outside, and left out of the parent as a top-level window.
    static func drawsOverTarget(layer: Int, frame: CGRect, kind: AXWindowController.Kind, targetFrame: CGRect) -> Bool {
        (0..<20).contains(layer) && WindowCatalog.isChildWindow(kind)
            && !ChildDialogRule.reachesOutside(frame, owner: targetFrame)
    }

    private func configuration() -> SCStreamConfiguration {
        let configuration = SCStreamConfiguration()
        // sourceRect is in the display's own point space.
        configuration.sourceRect = geometry.sourceRect
        configuration.width = pixelSize.width
        configuration.height = pixelSize.height
        configuration.pixelFormat = kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange
        // sRGB (BT.709 primaries) through the BT.709 matrix, which the encoder declares in the stream (W-20 / G-91).
        // Left alone, the capture is in the display's colour space: on a Display P3 iMac pure sRGB green came out as
        // (123, 250, 77) and looked washed out on the client.
        configuration.colorSpaceName = CGColorSpace.sRGB
        configuration.colorMatrix = CGDisplayStream.yCbCrMatrix_ITU_R_709_2
        configuration.minimumFrameInterval = frameIntervalOverride.map { CMTime(seconds: $0, preferredTimescale: 1000) }
            ?? CMTime(value: 1, timescale: CMTimeScale(frameRate))
        // Two frames can be in the encoder; the pipeline keeps the latest frame (to re-send a still screen sharper)
        // and the last sent one (to compare against).
        configuration.queueDepth = 6
        configuration.showsCursor = false
        return configuration
    }

    func stream(_ stream: SCStream, didOutputSampleBuffer sampleBuffer: CMSampleBuffer, of type: SCStreamOutputType) {
        hasDeliveredSample = true
        guard type == .screen,
              let attachments = CMSampleBufferGetSampleAttachmentsArray(sampleBuffer, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]],
              let info = attachments.first,
              let rawStatus = info[.status] as? Int,
              SCFrameStatus(rawValue: rawStatus) == .complete,
              let pixelBuffer = CMSampleBufferGetImageBuffer(sampleBuffer) else { return }
        let bounds = CGRect(x: 0, y: 0, width: CVPixelBufferGetWidth(pixelBuffer), height: CVPixelBufferGetHeight(pixelBuffer))
        var dirtyRects: [CGRect] = []
        let changedRegion: CGRect
        if let rects = info[.dirtyRects] as? [NSDictionary] {
            dirtyRects = rects.compactMap { CGRect(dictionaryRepresentation: $0 as CFDictionary) }
            // Points or pixels is unverified on Retina, so cover the rectangles scaled to pixels as well.
            let factor = max(1, bounds.width / max(sourceRect.width, 1))
            changedRegion = dirtyRects.reduce(CGRect.null) { region, rect in
                region.union(rect).union(CGRect(x: rect.minX * factor, y: rect.minY * factor,
                                                width: rect.width * factor, height: rect.height * factor))
            }.intersection(bounds)
        } else {
            // Without dirty rectangles nothing is known about the change.
            changedRegion = bounds
        }
        let dirtyUnion = dirtyRects.dropFirst().reduce(dirtyRects.first) { $0?.union($1) }
        // Presentation times are on the host clock, the same time base as HostClock.
        let presentationTime = CMSampleBufferGetPresentationTimeStamp(sampleBuffer)
        let captureTime = UInt64(max(0, CMTimeConvertScale(presentationTime, timescale: 1_000_000_000, method: .default).value))
        frameHandler(pixelBuffer, captureTime, changedRegion.isNull ? .zero : changedRegion, dirtyUnion, dirtyRects.count)
    }

    func stream(_ stream: SCStream, didStopWithError error: Error) {
        stopHandler(error)
    }
}

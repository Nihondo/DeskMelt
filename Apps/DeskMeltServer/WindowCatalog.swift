import AppKit
@preconcurrency import ApplicationServices
import DMLocalization
import DMProtocol
import Foundation
import ImageIO
import os
@preconcurrency import ScreenCaptureKit
import UniformTypeIdentifiers

enum WindowCatalogError: LocalizedError {
    case windowNotFound(UInt32)
    case couldNotRestore(UInt32)
    case imageEncodingFailed

    var errorDescription: String? {
        switch self {
        case .windowNotFound(let id): L10n.text("Window \(String(id)) is no longer available.")
        case .couldNotRestore(let id): L10n.text("Window \(String(id)) could not be restored.")
        case .imageEncodingFailed: L10n.text("Could not encode the thumbnail.")
        }
    }
}

/// What a stream captures: one window, or a whole display offered as a window (`WindowInfo.isDisplay`).
enum StreamSource {
    case window(SCWindow)
    case display(SCDisplay, WindowInfo)

    var info: WindowInfo {
        switch self {
        case .window(let window): WindowCatalog.info(window)
        case .display(_, let info): info
        }
    }
}

/// Windows that clients may open, after the displays.
enum WindowCatalog {
    private static let logger = Logger(subsystem: "com.dmng.deskmelt.DeskMeltServer", category: "children")
    /// How long the list and the thumbnails take, and which apps are slow to answer the accessibility API: what a client
    /// waits for when it opens the window list. Read it with `log show --predicate 'category == "catalog"'`.
    private static let timingLogger = Logger(subsystem: "com.dmng.deskmelt.DeskMeltServer", category: "catalog")

    private static func milliseconds(since start: ContinuousClock.Instant) -> Int {
        Int((ContinuousClock.now - start) / .milliseconds(1))
    }

    static func list() async throws -> [WindowInfo] {
        let started = ContinuousClock.now
        let content = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true)
        let captureTime = milliseconds(since: started)
        let accessibilityStarted = ContinuousClock.now
        let minimized = await minimizedWindows()
        let accessibilityTime = milliseconds(since: accessibilityStarted)
        let minimizedIDs = Set(minimized.map(\.windowID))
        let windows = (content.windows.filter { isShareable($0) && !minimizedIDs.contains($0.windowID) }.map(info) + minimized)
            .sorted { ($0.appName, $0.title, $0.windowID) < ($1.appName, $1.title, $1.windowID) }
        let front = await MainActor.run { frontmostWindowID(among: Set(windows.map(\.windowID))) }
        let marked = windows.map { window -> WindowInfo in
            var window = window
            if window.windowID == front { window.isFrontmost = true }
            return window
        }
        let entries = await displays(in: content).map(\.info) + marked
        timingLogger.info("""
            list: \(milliseconds(since: started)) ms (ScreenCaptureKit \(captureTime) ms, minimized windows by accessibility \
            \(accessibilityTime) ms), \(entries.count) entries
            """)
        return entries
    }

    /// The topmost listed window of the frontmost app. The on-screen window list is ordered front to back; nil while
    /// DeskMelt itself is in front or the app has no listed window.
    @MainActor
    private static func frontmostWindowID(among listed: Set<UInt32>) -> UInt32? {
        guard let pid = NSWorkspace.shared.frontmostApplication?.processIdentifier,
              let entries = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]]
        else { return nil }
        for entry in entries {
            guard (entry[kCGWindowOwnerPID as String] as? Int32) == pid, (entry[kCGWindowLayer as String] as? Int) == 0,
                  let number = entry[kCGWindowNumber as String] as? UInt32, listed.contains(number) else { continue }
            return number
        }
        return nil
    }

    /// How long one answer of an app's accessibility API may take. An app that does not answer is skipped: asking every
    /// app in turn and waiting for each took 5 s for the window list on a Mac with 130 apps, 3.5 s of it for three apps.
    private static let accessibilityTimeout: Float = 0.25

    private struct ScanTarget: Sendable {
        let processID: pid_t
        let bundleID: String?
        let name: String
    }

    /// AX supplies minimized windows' IDs and frames without requiring SCK to enumerate or restore them. Every app is
    /// asked at the same time and none for longer than `accessibilityTimeout` per question.
    private static func minimizedWindows() async -> [WindowInfo] {
        guard AXWindowController.isTrusted else { return [] }
        let targets = await MainActor.run {
            NSWorkspace.shared.runningApplications.filter {
                $0.activationPolicy != .prohibited && !($0.bundleIdentifier.map { OwnApp.isOwn(appID: $0) } ?? false)
            }.map { ScanTarget(processID: $0.processIdentifier, bundleID: $0.bundleIdentifier, name: $0.localizedName ?? "") }
        }
        return await concurrentMap(targets) { minimizedWindows(of: $0) }.flatMap { $0 }
    }

    private static func minimizedWindows(of app: ScanTarget) -> [WindowInfo] {
        let started = ContinuousClock.now
        defer {
            let elapsed = milliseconds(since: started)
            if elapsed >= 100 {
                timingLogger.info("accessibility scan of \(app.bundleID ?? "?", privacy: .public) took \(elapsed) ms")
            }
        }
        return AXWindowController.windows(processID: app.processID, answeringWithin: accessibilityTimeout)
            .compactMap { window -> WindowInfo? in
                guard AXWindowController.role(of: window) == kAXWindowRole, AXWindowController.isMinimized(window),
                      let id = AXWindowController.windowID(of: window), let frame = AXWindowController.frame(of: window),
                      frame.width >= 50, frame.height >= 50 else { return nil }
                return WindowInfo(windowID: id, processID: app.processID, bundleID: app.bundleID, appName: app.name,
                                  title: AXWindowController.title(of: window), frame: frame, isMinimized: true)
            }
    }

    /// Only an explicit open restores a minimized window; catalog and thumbnail reads keep it minimized.
    static func openSource(_ windowID: UInt32) async throws -> (StreamSource, SCShareableContent) {
        guard let offered = try await list().first(where: { $0.windowID == windowID }) else {
            throw WindowCatalogError.windowNotFound(windowID)
        }
        guard offered.isMinimized == true else { return try await source(windowID) }
        let restored = await MainActor.run {
            guard SessionMonitor.current(includesSystemDialog: false).acceptsInput,
                  let window = AXWindowController.windows(processID: offered.processID).first(where: {
                      AXWindowController.windowID(of: $0) == windowID
                  }), AXWindowController.setMinimized(false, window: window) else { return false }
            AXWindowController.activate(processID: offered.processID, window: window)
            return true
        }
        guard restored else { throw WindowCatalogError.couldNotRestore(windowID) }
        // The minimize animation reports tiny intermediate frames. Wait for two equal snapshots before capture.
        try await Task.sleep(for: .milliseconds(150))
        var previousFrame: CGRect?
        for _ in 0..<20 {
            if let found = try? await source(windowID) {
                guard found.0.info.processID == offered.processID else { throw WindowCatalogError.windowNotFound(windowID) }
                let frame = found.0.info.frame
                if frame == previousFrame { return found }
                previousFrame = frame
            } else {
                previousFrame = nil
            }
            try await Task.sleep(for: .milliseconds(100))
        }
        throw WindowCatalogError.couldNotRestore(windowID)
    }

    /// The displays as windows, the main display first. Their window IDs follow this order, so they stay the same
    /// across reconnects while the displays do not change.
    static func displays(in content: SCShareableContent) async -> [(display: SCDisplay, info: WindowInfo)] {
        let mainID = CGMainDisplayID()
        let sorted = content.displays.sorted {
            ($0.displayID == mainID ? 0 : 1, $0.frame.minX, $0.frame.minY) < ($1.displayID == mainID ? 0 : 1, $1.frame.minX, $1.frame.minY)
        }
        let names = await MainActor.run {
            Dictionary(NSScreen.screens.compactMap { screen in
                (screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)
                    .map { ($0.uint32Value, screen.localizedName) }
            }, uniquingKeysWith: { first, _ in first })
        }
        return sorted.enumerated().map { index, display in
            (display, WindowInfo(windowID: WindowInfo.displayWindowID(index: index), processID: 0, bundleID: nil,
                                 appName: L10n.text("Entire Screen"), title: names[display.displayID] ?? L10n.text("Display \(index + 1)"),
                                 frame: display.frame, displayID: display.displayID))
        }
    }

    /// A display or a window that `list()` would offer.
    static func source(_ windowID: UInt32) async throws -> (StreamSource, SCShareableContent) {
        let content = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true)
        if let entry = await displays(in: content).first(where: { $0.info.windowID == windowID }) {
            return (.display(entry.display, entry.info), content)
        }
        let (window, windowContent) = try await window(windowID)
        return (.window(window), windowContent)
    }

    /// Looks the window up again so that its frame is current. Only windows that `list()` would offer are returned,
    /// so a client cannot capture other windows (such as DeskMelt's own) by guessing IDs.
    static func window(_ windowID: UInt32) async throws -> (SCWindow, SCShareableContent) {
        let content = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true)
        guard let window = content.windows.first(where: { $0.windowID == windowID }), isShareable(window) else {
            throw WindowCatalogError.windowNotFound(windowID)
        }
        return (window, content)
    }

    /// A new or newly focused window of a streamed app, as `UserOpenedWindowRule` needs it (G-99). Nil for what never
    /// opens: another app's window, a popup such as an IME candidate list (layer 20 and above) or a small indicator.
    struct AppWindowCandidate: @unchecked Sendable {
        let window: SCWindow
        let content: SCShareableContent
        /// Nil when Accessibility cannot tell (no permission, or a sheet, which is not one of the app's top-level windows).
        let kind: AXWindowController.Kind?
        /// One of the app's top-level windows in Accessibility (role AXWindow): not a sheet.
        let isTopLevel: Bool
        /// The app's focused window.
        let isFocused: Bool

        var isChild: Bool { WindowCatalog.isChildWindow(kind) }
        /// Offered in the window list (on the normal layer, not DeskMelt's), so a client may be told to open it.
        var isShareable: Bool { WindowCatalog.isShareable(window) }
    }

    static func appWindowCandidate(_ windowID: UInt32, processID: pid_t) async throws -> AppWindowCandidate? {
        let content = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true)
        guard let window = content.windows.first(where: { $0.windowID == windowID }),
              window.owningApplication?.processID == processID,
              (0..<20).contains(window.windowLayer),
              ChildDialogRule.isLargeEnough(window.frame.size) else { return nil }
        let kind = AXWindowController.topLevelKinds(processID: processID)[windowID]
        let focusedID = AXWindowController.focusedWindow(processID: processID).flatMap(AXWindowController.windowID(of:))
        return AppWindowCandidate(window: window, content: content,
                                  kind: kind ?? AXWindowController.kind(windowID: windowID, processID: processID, frameHint: window.frame),
                                  isTopLevel: kind != nil, isFocused: focusedID == windowID)
    }

    /// Whether a window of the parent's app is a part of the parent (a dialog, an alert, a panel, a settings or about
    /// window) and not a window of its own. Only a standard window whose minimize button can be pressed is of its own: that
    /// is what a document or browser window has. A settings window has a minimize button too, but a disabled one (G-99:
    /// Finder's, which was taken for a window of its own and shown nowhere). The subrole alone is not enough (Terminal
    /// reports some of its ordinary windows as dialogs, and a dialog can be a standard window). What cannot be read (no
    /// Accessibility permission) is a child, as it always was.
    static func isChildWindow(_ kind: AXWindowController.Kind?) -> Bool {
        guard let kind else { return true }
        return !(kind.subrole == kAXStandardWindowSubrole && kind.minimizeButton == .enabled)
    }

    /// Apps drawn into a stream: the window's own app, input methods and the Open/Save panel service,
    /// whose windows (candidate lists, file panels) belong to other processes or are not child windows.
    static func relatedApps(forProcessID processID: pid_t, in content: SCShareableContent) -> [SCRunningApplication] {
        content.applications.filter { app in
            let bundleID = app.bundleIdentifier
            return app.processID == processID || bundleID.contains(".inputmethod.") || bundleID.hasPrefix("com.apple.inputmethod")
                || bundleID.hasSuffix(".openAndSavePanelService")
        }
    }

    /// Apps whose sound a client hears for windows of `processIDs`. ScreenCaptureKit attributes the sound of helper
    /// processes to their app (S8: Safari and Chrome play from helpers, yet including the app alone captures it).
    static func audioApps(forProcessIDs processIDs: Set<pid_t>, in content: SCShareableContent) -> [SCRunningApplication] {
        content.applications.filter { processIDs.contains($0.processID) }
    }

    /// DeskMelt's own apps, left out of whole-Mac sound so that a client on the same Mac is not captured again.
    static func ownApps(in content: SCShareableContent) -> [SCRunningApplication] {
        content.applications.filter { OwnApp.isOwn(appID: $0.bundleIdentifier) }
    }

    static func display(containing frame: CGRect, in content: SCShareableContent) -> SCDisplay? {
        let center = CGPoint(x: frame.midX, y: frame.midY)
        return content.displays.first { $0.frame.contains(center) } ?? content.displays.first
    }

    /// Everything on the display except DeskMelt's own windows (unless `excludesOwnApps` is false).
    static func displayFilter(_ display: SCDisplay, in content: SCShareableContent, excludesOwnApps: Bool = true) -> SCContentFilter {
        SCContentFilter(display: display, excludingApplications: excludesOwnApps ? ownApps(in: content) : [], exceptingWindows: [])
    }

    static func thumbnail(of windowID: UInt32, maxPixelSize: Int) async throws -> Data {
        let started = ContinuousClock.now
        defer { timingLogger.info("thumbnail of window \(windowID): \(milliseconds(since: started)) ms") }
        let (source, content) = try await source(windowID)
        let frame = source.info.frame
        let scale = min(1, Double(maxPixelSize) / max(frame.width, frame.height, 1))
        let configuration = SCStreamConfiguration()
        configuration.width = max(1, Int(frame.width * scale))
        configuration.height = max(1, Int(frame.height * scale))
        configuration.showsCursor = false
        let filter: SCContentFilter
        switch source {
        case .window(let window):
            configuration.ignoreShadowsSingleWindow = true
            filter = SCContentFilter(desktopIndependentWindow: window)
        case .display(let display, _):
            filter = displayFilter(display, in: content)
        }
        let image = try await SCScreenshotManager.captureImage(contentFilter: filter, configuration: configuration)
        return try jpeg(image)
    }

    static func info(_ window: SCWindow) -> WindowInfo {
        WindowInfo(windowID: window.windowID, processID: window.owningApplication?.processID ?? 0,
                   bundleID: window.owningApplication?.bundleIdentifier,
                   appName: window.owningApplication?.applicationName ?? "", title: window.title ?? "",
                   frame: window.frame)
    }

    static func isShareable(_ window: SCWindow) -> Bool {
        guard window.windowLayer == 0, window.isOnScreen, window.frame.width >= 50, window.frame.height >= 50,
              let app = window.owningApplication else { return false }
        // Never offer DeskMelt's own windows: capturing the client on the same Mac would recurse.
        return !OwnApp.isOwn(appID: app.bundleIdentifier)
    }

    static func jpeg(_ image: CGImage) throws -> Data {
        let data = NSMutableData()
        guard let destination = CGImageDestinationCreateWithData(data, UTType.jpeg.identifier as CFString, 1, nil) else {
            throw WindowCatalogError.imageEncodingFailed
        }
        CGImageDestinationAddImage(destination, image, [kCGImageDestinationLossyCompressionQuality: 0.7] as CFDictionary)
        guard CGImageDestinationFinalize(destination) else { throw WindowCatalogError.imageEncodingFailed }
        return data as Data
    }
}

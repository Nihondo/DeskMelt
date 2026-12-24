@preconcurrency import ApplicationServices
import AppKit
import DMProtocol
import Foundation
import os
@preconcurrency import ScreenCaptureKit
import Synchronization

/// The widgets on this Mac's desktop (G-102, protocol 29), to look at from a client. Each widget is a window of its own
/// that Notification Center owns, just above the desktop icons; it is never offered in the window list or streamed.
/// Accessibility tells what it is: Notification Center's `AXWindows` may be empty, so the window is reached by a hit-test
/// at its centre, and its content group (`AXIdentifier` `widget-local:<bundle ID>:<extension>:<kind>`, the app's name as
/// its description) gives the identity and the visible content's frame (the window keeps a transparent margin around it).
/// The widgets cannot be pressed (Phase 0b, 2026-12-18): they show no accessibility action and ignore posted clicks.
enum WidgetCatalog {
    static let ownerBundleID = "com.apple.notificationcenterui"
    private static let logger = Logger(subsystem: "com.dmng.deskmelt.DeskMeltServer", category: "widgets")
    private static let axTimeout: Float = 0.5

    /// A listed widget and where its content is in its window (points from the window's top-left corner).
    struct Entry: Sendable, Equatable {
        var info: WidgetInfo
        var contentRect: CGRect
        /// The window's size when it was listed: `contentRect` is only right for a window of this size.
        var windowSize: CGSize
    }

    /// What accessibility told about one widget window, before the keys are made.
    struct Found: Sendable, Equatable {
        var windowID: UInt32
        var windowFrame: CGRect
        var windowTitle: String?
        var identifier: String
        var appName: String?
        /// The content's frame in global coordinates.
        var contentFrame: CGRect
    }

    // MARK: - Rules (no system calls)

    /// A desktop widget's window: Notification Center's, above the desktop icons and below normal windows, on screen.
    static func isWidgetWindow(bundleID: String?, layer: Int, isOnScreen: Bool, frame: CGRect) -> Bool {
        let desktopIcons = Int(CGWindowLevelForKey(.desktopIconWindow))
        return bundleID == ownerBundleID && isOnScreen && layer > desktopIcons && layer < 0
            && frame.width >= 50 && frame.height >= 50
    }

    /// The app of a `widget-local:` identifier; nil for anything else (an iPhone widget through iPhone Mirroring).
    static func bundleID(ofIdentifier identifier: String) -> String? {
        let parts = identifier.split(separator: ":", omittingEmptySubsequences: false)
        guard parts.count >= 3, parts[0] == "widget-local", !parts[1].isEmpty else { return nil }
        return String(parts[1])
    }

    /// The window's title, unless it is an internal identifier (`com.apple.weather::…`) or empty: then the app's name.
    static func title(windowTitle: String?, appName: String) -> String {
        guard let windowTitle, !windowTitle.isEmpty, !windowTitle.contains("::") else { return appName }
        return windowTitle
    }

    /// The listed widgets, top to bottom then left to right, with keys `<identifier>#<w>x<h>#<n>` (window size in points,
    /// n counting widgets of the same identifier and size in that order). Found widgets without a `widget-local:`
    /// identifier are left out.
    static func entries(from found: [Found]) -> [Entry] {
        let ordered = found.filter { bundleID(ofIdentifier: $0.identifier) != nil }.sorted {
            ($0.windowFrame.minY, $0.windowFrame.minX, $0.windowID) < ($1.windowFrame.minY, $1.windowFrame.minX, $1.windowID)
        }
        var counts: [String: Int] = [:]
        return ordered.map { widget in
            let size = "\(Int(widget.windowFrame.width.rounded()))x\(Int(widget.windowFrame.height.rounded()))"
            let base = "\(widget.identifier)#\(size)"
            counts[base, default: 0] += 1
            let bundleID = bundleID(ofIdentifier: widget.identifier) ?? ""
            let appName = widget.appName.flatMap { $0.isEmpty ? nil : $0 } ?? bundleID
            var content = widget.contentFrame.intersection(widget.windowFrame)
            if content.isNull || content.width < 1 || content.height < 1 { content = widget.windowFrame }
            let relative = content.offsetBy(dx: -widget.windowFrame.minX, dy: -widget.windowFrame.minY)
            let info = WidgetInfo(windowID: widget.windowID, key: "\(base)#\(counts[base]!)",
                                  title: title(windowTitle: widget.windowTitle, appName: appName), appName: appName,
                                  bundleID: bundleID, size: relative.size)
            return Entry(info: info, contentRect: relative, windowSize: widget.windowFrame.size)
        }
    }

    // MARK: - Listing

    /// The widgets on screen now. Empty without the Accessibility permission (nothing tells what a widget is then).
    static func list() async throws -> [Entry] {
        guard AXIsProcessTrusted() else { return [] }
        let content = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true)
        let windows = content.windows.filter {
            isWidgetWindow(bundleID: $0.owningApplication?.bundleIdentifier, layer: $0.windowLayer, isOnScreen: $0.isOnScreen,
                           frame: $0.frame)
        }
        guard let pid = windows.first?.owningApplication?.processID else { return [] }
        let items = windows.map { (windowID: $0.windowID, frame: $0.frame, title: $0.title) }
        // The accessibility reads wait for Notification Center, up to `axTimeout` each: on a thread of their own, so that
        // they hold up neither the cooperative pool nor the server's other work (review c31532d..09b174a, agy R7).
        let found: [Found] = await withCheckedContinuation { continuation in
            DispatchQueue.global(qos: .userInitiated).async {
                let app = AXUIElementCreateApplication(pid)
                AXUIElementSetMessagingTimeout(app, axTimeout)
                continuation.resume(returning: items.compactMap { item in
                    describe(windowID: item.windowID, frame: item.frame, title: item.title, app: app)
                })
            }
        }
        if found.count < windows.count {
            logger.info("widgets: \(windows.count - found.count, privacy: .public) of \(windows.count, privacy: .public) windows not readable")
        }
        return entries(from: found)
    }

    /// Reads one widget window through accessibility: a hit-test at its centre, up to the window with this ID, then down to
    /// the content group.
    private static func describe(windowID: UInt32, frame: CGRect, title: String?, app: AXUIElement) -> Found? {
        var hit: AXUIElement?
        guard AXUIElementCopyElementAtPosition(app, Float(frame.midX), Float(frame.midY), &hit) == .success, var current = hit
        else { return nil }
        var window: AXUIElement?
        for _ in 0..<20 {
            AXUIElementSetMessagingTimeout(current, axTimeout)
            if string(kAXRoleAttribute, of: current) == kAXWindowRole as String {
                if AXWindowController.windowID(of: current) == windowID { window = current }
                break
            }
            guard let parent = element(kAXParentAttribute, of: current) else { break }
            current = parent
        }
        guard let window else { return nil }
        for host in children(of: window) {
            for group in children(of: host) {
                guard let identifier = string(kAXIdentifierAttribute, of: group), identifier.hasPrefix("widget-local:") else {
                    continue
                }
                return Found(windowID: windowID, windowFrame: frame, windowTitle: title, identifier: identifier,
                             appName: string(kAXDescriptionAttribute, of: group),
                             contentFrame: AXWindowController.frame(of: group) ?? frame)
            }
        }
        return nil
    }

    private static func string(_ attribute: String, of element: AXUIElement) -> String? {
        var value: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, attribute as CFString, &value) == .success else { return nil }
        return value as? String
    }

    private static func element(_ attribute: String, of element: AXUIElement) -> AXUIElement? {
        var value: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, attribute as CFString, &value) == .success, let value,
              CFGetTypeID(value) == AXUIElementGetTypeID() else { return nil }
        return (value as! AXUIElement)
    }

    private static func children(of element: AXUIElement) -> [AXUIElement] {
        var value: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, kAXChildrenAttribute as CFString, &value) == .success else { return [] }
        let list = value as? [AXUIElement] ?? []
        list.forEach { AXUIElementSetMessagingTimeout($0, axTimeout) }
        return list
    }

    // MARK: - Pictures

    /// Whether a window of `size` is still the one listed at `listed`: a widget made larger or smaller since has its
    /// content elsewhere, so the listed `contentRect` would cut the wrong part (agy R19).
    static func keepsListedSize(_ size: CGSize, listed: CGSize) -> Bool {
        abs(size.width - listed.width) < 1 && abs(size.height - listed.height) < 1
    }

    /// Pictures of the content of `entries`, one per entry in its order (nil entries, widgets no longer on screen and
    /// widgets resized since the list give no picture), at most `scale` pixels per point and never above the display's
    /// own. One listing for the whole request, none when no entry was listed, and one capture for an ID named twice.
    static func pictures(of entries: [(windowID: UInt32, entry: Entry?)], scale: Double) async -> [WidgetPicture] {
        guard entries.contains(where: { $0.entry != nil }) else {
            return entries.map { WidgetPicture(windowID: $0.windowID, jpeg: nil) }
        }
        let content = try? await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true)
        var taken: [UInt32: Data?] = [:]
        var pictures: [WidgetPicture] = []
        for (windowID, entry) in entries {
            if let jpeg = taken[windowID] {
                pictures.append(WidgetPicture(windowID: windowID, jpeg: jpeg))
                continue
            }
            var jpeg: Data?
            if let entry, let window = content?.windows.first(where: { $0.windowID == windowID }),
               isWidgetWindow(bundleID: window.owningApplication?.bundleIdentifier, layer: window.windowLayer,
                              isOnScreen: window.isOnScreen, frame: window.frame),
               keepsListedSize(window.frame.size, listed: entry.windowSize) {
                jpeg = try? await picture(of: window, entry: entry, scale: scale)
            }
            taken[windowID] = jpeg
            pictures.append(WidgetPicture(windowID: windowID, jpeg: jpeg))
        }
        return pictures
    }

    private static func picture(of window: SCWindow, entry: Entry, scale: Double) async throws -> Data {
        let filter = SCContentFilter(desktopIndependentWindow: window)
        let pixels = max(0.25, min(Double(filter.pointPixelScale), scale.isFinite ? scale : 1))
        let rect = entry.contentRect
        let configuration = SCStreamConfiguration()
        configuration.sourceRect = rect
        configuration.width = max(1, Int((rect.width * pixels).rounded()))
        configuration.height = max(1, Int((rect.height * pixels).rounded()))
        configuration.showsCursor = false
        configuration.ignoreShadowsSingleWindow = true
        let image = try await SCScreenshotManager.captureImage(contentFilter: filter, configuration: configuration)
        return try WindowCatalog.jpeg(image)
    }
}

/// One client's widget list (G-102): the generation it was given and where each listed widget's content is.
final class WidgetBook: Sendable {
    private struct State {
        var generation: UInt32 = 0
        var entries: [UInt32: WidgetCatalog.Entry] = [:]
    }

    private let state = Mutex(State())

    /// Keeps a new list and gives it the next generation.
    func record(_ entries: [WidgetCatalog.Entry]) -> WidgetList {
        state.withLock { state in
            state.generation &+= 1
            state.entries = Dictionary(entries.map { ($0.info.windowID, $0) }, uniquingKeysWith: { first, _ in first })
            return WidgetList(generation: state.generation, widgets: entries.map(\.info))
        }
    }

    /// The current generation and, for a request of it, the listed entry of each window ID (nil for one not listed); for a
    /// request of another generation, no entries.
    func entries(for request: WidgetPictureRequest) -> (generation: UInt32, entries: [(windowID: UInt32, entry: WidgetCatalog.Entry?)]) {
        state.withLock { state in
            let isCurrent = request.generation == state.generation
            return (state.generation, request.windowIDs.prefix(WidgetPictureRequest.mostWindowIDs).map { ($0, isCurrent ? state.entries[$0] : nil) })
        }
    }
}

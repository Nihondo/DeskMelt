import AppKit
@preconcurrency import ApplicationServices
import Foundation

/// Accessibility operations on windows of other apps. Requires the Accessibility permission.
enum AXWindowController {
    private typealias GetWindowFunction = @convention(c) (AXUIElement, UnsafeMutablePointer<CGWindowID>) -> AXError

    /// `_AXUIElementGetWindow` maps an AX window to its CGWindowID. It is private but widely used by window managers;
    /// looked up at run time so that a missing symbol only disables the exact match.
    private static let getWindow: GetWindowFunction? = {
        guard let symbol = dlsym(UnsafeMutableRawPointer(bitPattern: -2), "_AXUIElementGetWindow") else { return nil }
        return unsafeBitCast(symbol, to: GetWindowFunction.self)
    }()

    static var isTrusted: Bool { AXIsProcessTrusted() }

    /// Shows the system prompt that leads to Privacy & Security › Accessibility.
    @discardableResult
    static func requestTrust() -> Bool {
        AXIsProcessTrustedWithOptions(["AXTrustedCheckOptionPrompt": true] as CFDictionary)
    }

    /// Finds the AX element of a window: by window ID when possible, otherwise by matching its frame.
    static func element(windowID: CGWindowID, processID: pid_t, frameHint: CGRect) -> AXUIElement? {
        let app = AXUIElementCreateApplication(processID)
        let windows = value(app, kAXWindowsAttribute, as: [AXUIElement].self) ?? []
        if let getWindow {
            for window in windows {
                var id: CGWindowID = 0
                if getWindow(window, &id) == .success, id == windowID { return window }
            }
        }
        // A sheet is listed by the system as a window of its own, but in Accessibility it is a child of its window.
        for window in windows {
            for sheet in sheets(of: window) {
                var id: CGWindowID = 0
                if let getWindow, getWindow(sheet, &id) == .success, id == windowID { return sheet }
                if frame(of: sheet) == frameHint { return sheet }
            }
        }
        return windows.first { frame(of: $0) == frameHint }
    }

    /// The sheets attached to a window (role AXSheet among its children).
    private static func sheets(of window: AXUIElement) -> [AXUIElement] {
        (value(window, kAXChildrenAttribute, as: [AXUIElement].self) ?? []).filter { role(of: $0) == kAXSheetRole }
    }

    static func windowID(of window: AXUIElement) -> CGWindowID? {
        var id: CGWindowID = 0
        guard let getWindow, getWindow(window, &id) == .success, id != 0 else { return nil }
        return id
    }

    /// The app's windows in Accessibility, sheets and panels included.
    static func windows(processID: pid_t) -> [AXUIElement] {
        value(AXUIElementCreateApplication(processID), kAXWindowsAttribute, as: [AXUIElement].self) ?? []
    }

    /// The app's windows, giving up on an app that does not answer within `seconds` (each question has that long, and the
    /// same limit holds for the windows returned). The system default is far longer, and an app that never answers (a web
    /// content process answers nothing after 1.5 s) would hold the caller up for as long.
    static func windows(processID: pid_t, answeringWithin seconds: Float) -> [AXUIElement] {
        let app = AXUIElementCreateApplication(processID)
        AXUIElementSetMessagingTimeout(app, seconds)
        let windows = value(app, kAXWindowsAttribute, as: [AXUIElement].self) ?? []
        windows.forEach { AXUIElementSetMessagingTimeout($0, seconds) }
        return windows
    }

    /// The app's top-level windows (role AXWindow) by ID, with what they are (`Kind`), read in one pass. Sheets are
    /// children of their window, not listed here. Empty without Accessibility permission.
    static func topLevelKinds(processID: pid_t) -> [CGWindowID: Kind] {
        let windows = value(AXUIElementCreateApplication(processID), kAXWindowsAttribute, as: [AXUIElement].self) ?? []
        var kinds: [CGWindowID: Kind] = [:]
        for window in windows where value(window, kAXRoleAttribute, as: String.self) == kAXWindowRole {
            guard let id = windowID(of: window) else { continue }
            kinds[id] = kind(of: window)
        }
        return kinds
    }

    static func role(of element: AXUIElement) -> String? {
        value(element, kAXRoleAttribute, as: String.self)
    }

    /// `AXStandardWindow` for a document or browser window, `AXDialog` for an alert or panel, `AXFloatingWindow`, …
    static func subrole(of element: AXUIElement) -> String? {
        value(element, kAXSubroleAttribute, as: String.self)
    }

    /// What Accessibility says of a window that is not offered as a window of its own: its subrole and its minimize
    /// button. Nil when it cannot be read (no Accessibility permission, or the window is not among the app's AX windows).
    struct Kind: Equatable {
        var subrole: String?
        var minimizeButton: MinimizeButton
    }

    /// A settings or about window has a minimize button that cannot be pressed (G-99: Finder's settings window); a
    /// document window's can. A button whose enabled state cannot be read counts as one that can be pressed.
    enum MinimizeButton: String, Equatable, Sendable {
        case none
        case disabled
        case enabled
    }

    static func kind(windowID: CGWindowID, processID: pid_t, frameHint: CGRect) -> Kind? {
        guard isTrusted, let window = element(windowID: windowID, processID: processID, frameHint: frameHint) else { return nil }
        return kind(of: window)
    }

    static func kind(of window: AXUIElement) -> Kind {
        Kind(subrole: subrole(of: window), minimizeButton: minimizeButton(of: window))
    }

    private static func minimizeButton(of window: AXUIElement) -> MinimizeButton {
        guard let button = value(window, kAXMinimizeButtonAttribute, as: AXUIElement.self) else { return .none }
        return value(button, kAXEnabledAttribute, as: Bool.self) == false ? .disabled : .enabled
    }

    static func parent(of element: AXUIElement) -> AXUIElement? {
        value(element, kAXParentAttribute, as: AXUIElement.self)
    }

    static func title(of window: AXUIElement) -> String {
        value(window, kAXTitleAttribute, as: String.self) ?? ""
    }

    static func focusedWindow(processID: pid_t) -> AXUIElement? {
        value(AXUIElementCreateApplication(processID), kAXFocusedWindowAttribute, as: AXUIElement.self)
    }

    @discardableResult
    static func setSize(_ size: CGSize, of window: AXUIElement) -> AXError {
        var size = size
        guard let value = AXValueCreate(.cgSize, &size) else { return .failure }
        return AXUIElementSetAttributeValue(window, kAXSizeAttribute as CFString, value)
    }

    @discardableResult
    static func setPosition(_ origin: CGPoint, of window: AXUIElement) -> AXError {
        var origin = origin
        guard let value = AXValueCreate(.cgPoint, &origin) else { return .failure }
        return AXUIElementSetAttributeValue(window, kAXPositionAttribute as CFString, value)
    }

    /// The close button's position from the window's top-left corner, or nil for windows without one.
    static func closeButtonOrigin(of window: AXUIElement) -> CGPoint? {
        guard let button = value(window, kAXCloseButtonAttribute, as: AXUIElement.self),
              let buttonFrame = frame(of: button), let windowFrame = frame(of: window) else { return nil }
        return CGPoint(x: buttonFrame.minX - windowFrame.minX, y: buttonFrame.minY - windowFrame.minY)
    }

    /// Presses the window's close button, as a click on it would; nothing happens for windows without one.
    static func pressCloseButton(of window: AXUIElement) {
        guard let button = value(window, kAXCloseButtonAttribute, as: AXUIElement.self) else { return }
        AXUIElementPerformAction(button, kAXPressAction as CFString)
    }

    static func isMinimized(_ window: AXUIElement) -> Bool {
        value(window, kAXMinimizedAttribute, as: Bool.self) ?? false
    }

    @discardableResult
    static func setMinimized(_ isMinimized: Bool, window: AXUIElement) -> Bool {
        AXUIElementSetAttributeValue(window, kAXMinimizedAttribute as CFString, isMinimized ? kCFBooleanTrue : kCFBooleanFalse) == .success
    }

    /// Window frame in global display coordinates (points, top-left origin).
    static func frame(of window: AXUIElement) -> CGRect? {
        guard let position = value(window, kAXPositionAttribute, as: AXValue.self),
              let size = value(window, kAXSizeAttribute, as: AXValue.self) else { return nil }
        var frame = CGRect.zero
        AXValueGetValue(position, .cgPoint, &frame.origin)
        AXValueGetValue(size, .cgSize, &frame.size)
        return frame
    }

    /// Brings the app and the window to the front and waits briefly until the app is frontmost.
    /// Setting `AXFrontmost` as well, because cooperative activation may ignore requests from a background app.
    static func activate(processID: pid_t, window: AXUIElement) {
        NSRunningApplication(processIdentifier: processID)?.activate()
        AXUIElementSetAttributeValue(AXUIElementCreateApplication(processID), kAXFrontmostAttribute as CFString, kCFBooleanTrue)
        AXUIElementPerformAction(window, kAXRaiseAction as CFString)
        AXUIElementSetAttributeValue(window, kAXMainAttribute as CFString, kCFBooleanTrue)
        for _ in 0..<20 where NSWorkspace.shared.frontmostApplication?.processIdentifier != processID {
            usleep(10_000)
        }
    }

    private static func value<T>(_ element: AXUIElement, _ attribute: String, as type: T.Type) -> T? {
        var value: AnyObject?
        guard AXUIElementCopyAttributeValue(element, attribute as CFString, &value) == .success else { return nil }
        return value as? T
    }
}

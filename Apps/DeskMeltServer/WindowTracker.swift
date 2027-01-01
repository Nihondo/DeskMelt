import AppKit
@preconcurrency import ApplicationServices
import DMProtocol
import os

enum WindowTrackerEvent: Sendable {
    case frame(CGRect)
    case title(String)
    case minimized(Bool)
    /// The stream now follows another window at the same place: a native tab was switched or closed.
    case retargeted(windowID: CGWindowID, frame: CGRect, title: String)
    /// The window was destroyed: `closed` or, for a native tab, `retargeted` follows once that is known (300 ms).
    case closing
    case closed
    /// Any new window of the app; the session decides whether it needs a stream of its own.
    case windowCreated(CGWindowID)
    /// The app's focus moved to another of its top-level windows, not at this window's place (a native tab there is
    /// followed instead): the session decides whether a client's operation brought it up (G-99, `UserOpenedWindowRule`).
    case otherWindowFocused(CGWindowID)
    /// A sheet appeared; its contents may come from a process (the file panel service) that just started.
    case sheetCreated
    /// Whether the window (or one of its sheets) is the app's focused window, i.e. the one menus,
    /// popovers and IME candidate lists belong to.
    case focused(Bool)
}

/// Whether a streamed window has left the screen: it is being closed or it is minimized. The window that comes to the
/// front then is the app's answer to losing this one, not a window the client's operation on it brought up (G-109: ⌘W or
/// ⌘M on a TextEdit document announced the next document, decided before the 300 ms wait for a native tab ended the
/// stream). Back when a native tab takes its place or the window is shown again.
struct WindowPresence: Equatable, Sendable {
    private(set) var hasLeftTheScreen = false

    mutating func note(_ event: WindowTrackerEvent) {
        switch event {
        case .closing, .closed:
            hasLeftTheScreen = true
        case .minimized(let isMinimized):
            hasLeftTheScreen = isMinimized
        case .retargeted:
            hasLeftTheScreen = false
        case .frame, .title, .windowCreated, .otherWindowFocused, .sheetCreated, .focused:
            break
        }
    }
}

/// Follows one window of another app through Accessibility notifications (Phase 0 S1: they arrive earlier than
/// changes in the window list, and the list also reports minimize and Mission Control animations as resizes).
/// Notifications are delivered on the main run loop.
@MainActor
final class WindowTracker {
    typealias Handler = @Sendable (WindowTrackerEvent) -> Void

    private static let windowNotifications = [
        kAXMovedNotification, kAXResizedNotification, kAXUIElementDestroyedNotification, kAXTitleChangedNotification,
        kAXWindowMiniaturizedNotification, kAXWindowDeminiaturizedNotification,
    ]
    private static let appNotifications = [
        kAXWindowCreatedNotification, kAXFocusedWindowChangedNotification, kAXMainWindowChangedNotification, kAXSheetCreatedNotification,
    ]
    /// How often a window that left the screen is checked for a native tab shown in its place.
    private static let hiddenTabCheckInterval: Duration = .milliseconds(250)
    /// After the focus moves to a window at the same place, how long to wait for this window to leave the screen.
    private static let tabSwitchChecks: [Duration] = [.milliseconds(50), .milliseconds(100), .milliseconds(250)]
    /// How often `resize(to:)` sets the position and the size of a window that did not get where it was asked to.
    private static let placeAttempts = 3
    /// How long the app gets to take a new position before the size is set (see `place(requested:)`).
    private static let settleAfterMove: Duration = .milliseconds(150)
    /// How long the window's frame must stay the same before a window that grew past the screen's edge is brought back.
    private static let settleAfterGrowth: Duration = .milliseconds(300)
    private static let logger = Logger(subsystem: "com.dmng.deskmelt", category: "window")

    private let processID: pid_t
    private let app: AXUIElement
    private let handler: Handler
    private var window: AXUIElement
    private var windowID: CGWindowID
    private var lastFrame: CGRect
    /// Where the window was before `resize(to:)` had to move it (FitPlacement.home); nil once it is back there or somebody
    /// else moved it.
    private var homeOrigin: CGPoint?
    /// The place `resize(to:)` moved the window to: a move to anywhere else is not ours.
    private var expectedOrigin: CGPoint?
    /// How many `place(requested:)` runs are in progress (a request that replaces one starts before the cancelled one has
    /// returned, so a count, not a flag). While one is, moves of the window are the app answering our own position and
    /// size calls (CotEditor puts the window back after a size): they do not make it somebody else's window.
    private var placingCount = 0
    /// The window's frame before the changes that have not settled yet (a size and a position change come one by one), and
    /// the check that runs once they have (G-120).
    private var frameBeforeChange: CGRect?
    private var growthCheck: Task<Void, Never>?
    private var observer: AXObserver?
    private var tabSwitchCheck: Task<Void, Never>?
    private var resizeTask: Task<Void, Never>?
    private var hiddenTabCheck: Task<Void, Never>?
    /// The app's process when the tracking began (nil if it was already gone).
    private var process: ProcessIdentity?
    /// Whether the app was once found missing from the running applications while its process ran (logged once).
    private var hasLoggedUnlistedProcess = false

    init?(windowID: CGWindowID, processID: pid_t, frameHint: CGRect, handler: @escaping Handler) {
        guard let window = AXWindowController.element(windowID: windowID, processID: processID, frameHint: frameHint) else { return nil }
        self.processID = processID
        self.app = AXUIElementCreateApplication(processID)
        self.handler = handler
        self.window = window
        self.windowID = windowID
        lastFrame = AXWindowController.frame(of: window) ?? frameHint

        var observer: AXObserver?
        let status = AXObserverCreate(processID, { _, element, notification, refcon in
            guard let refcon else { return }
            let tracker = Unmanaged<WindowTracker>.fromOpaque(refcon).takeUnretainedValue()
            MainActor.assumeIsolated { tracker.handle(element, notification as String) }
        }, &observer)
        guard status == .success, let observer else { return nil }
        self.observer = observer
        CFRunLoopAddSource(CFRunLoopGetMain(), AXObserverGetRunLoopSource(observer), .defaultMode)
        for notification in Self.appNotifications {
            AXObserverAddNotification(observer, app, notification as CFString, refcon)
        }
        observe(window)
        handler(.focused(isFocused(AXWindowController.focusedWindow(processID: processID))))
        process = ProcessIdentity(processID: processID)
        hiddenTabCheck = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: Self.hiddenTabCheckInterval)
                guard let self, self.observer != nil else { return }
                if self.hasAppQuit() {
                    return self.closeAfterAppQuit()
                }
                self.followHiddenTab()
            }
        }
    }

    /// Whether the window's app has quit. `NSRunningApplication` is only the cheap first look: it once answered nil for a
    /// VS Code that ran on (G-82), so the kernel's process table decides.
    private func hasAppQuit() -> Bool {
        guard NSRunningApplication(processIdentifier: processID) == nil else { return false }
        guard let process, process.isRunning else { return true }
        if !hasLoggedUnlistedProcess {
            hasLoggedUnlistedProcess = true
            Self.logger.notice("the app of window \(self.windowID, privacy: .public) (pid \(self.processID, privacy: .public)) is not a running application but its process runs: the stream goes on")
        }
        return false
    }

    /// An app that quits posts no "destroyed" for its windows, so the stream of one would go on capturing a window that is
    /// gone. On mac-vm (2026-11-30) TextEdit quit with two of its windows streamed: their streams ran on, and while they ran
    /// no new window stream of the server got a picture (replayd: "Cannot Enqueue on an invalid remoteQueue").
    private func closeAfterAppQuit() {
        Self.logger.notice("the app of window \(self.windowID, privacy: .public) (pid \(self.processID, privacy: .public)) quit: the stream ends")
        hiddenTabCheck?.cancel()
        unobserve(window)
        handler(.closed)
    }

    /// Must be called before the tracker is released: the observer holds an unretained pointer to it.
    func stop() {
        resizeTask?.cancel()
        cancelGrowthCheck()
        tabSwitchCheck?.cancel()
        hiddenTabCheck?.cancel()
        guard let observer else { return }
        unobserve(window)
        for notification in Self.appNotifications {
            AXObserverRemoveNotification(observer, app, notification as CFString)
        }
        CFRunLoopRemoveSource(CFRunLoopGetMain(), AXObserverGetRunLoopSource(observer), .defaultMode)
        self.observer = nil
    }

    /// Makes the window `size` (`resizeWindow`). A size the screen cannot hold at the window's place is reduced as a whole
    /// and the window moved (`FitPlacement`), so that the aspect ratio is the one asked for. A request that comes while an
    /// earlier one is still being placed replaces it.
    func resize(to size: CGSize) {
        resizeTask?.cancel()
        resizeTask = Task { [weak self] in await self?.place(requested: size) }
    }

    private func place(requested size: CGSize) async {
        placingCount += 1
        defer {
            placingCount -= 1
            // The last placement is over: a window that is not where it was put is somebody else's now.
            if placingCount == 0, let frame = AXWindowController.frame(of: window) { forgetHomeIfMoved(to: frame) }
        }
        guard let frame = AXWindowController.frame(of: window), let visible = Self.visibleArea(of: frame) else {
            Self.logger.info("resize \(NSStringFromSize(size), privacy: .public): the frame or the screen is unknown, the size is set where the window is")
            AXWindowController.setSize(FitPlacement.atLeastMinimum(size), of: window)
            return
        }
        let placed = FitPlacement.place(requested: size, frame: frame, visible: visible, home: homeOrigin)
        Self.logger.info("resize \(NSStringFromSize(size), privacy: .public) of \(NSStringFromRect(frame), privacy: .public) in \(NSStringFromRect(visible), privacy: .public), home \(self.homeOrigin.map(NSStringFromPoint) ?? "-", privacy: .public) -> \(NSStringFromRect(placed.frame), privacy: .public)")
        homeOrigin = placed.home
        if abs(placed.frame.minX - frame.minX) >= 1 || abs(placed.frame.minY - frame.minY) >= 1 {
            expectedOrigin = placed.frame.origin
        }
        // The position first: at the old place the system would cut the new size at the screen's edge. Then a short wait:
        // CotEditor took the position, and the size set right after it put the window back where it was (the log showed the
        // frame moved in between), as if the app builds the new frame from the place it had before the move. What came of
        // it is read back, and the position and the size are set again, a few times at most.
        for attempt in 1...Self.placeAttempts {
            var positionError = AXError.success
            let current = AXWindowController.frame(of: window) ?? frame
            if abs(placed.frame.minX - current.minX) >= 1 || abs(placed.frame.minY - current.minY) >= 1 {
                positionError = AXWindowController.setPosition(placed.frame.origin, of: window)
                try? await Task.sleep(for: Self.settleAfterMove)
                if Task.isCancelled { return }
            }
            let moved = AXWindowController.frame(of: window)
            let sizeError = AXWindowController.setSize(placed.frame.size, of: window)
            let after = AXWindowController.frame(of: window)
            Self.logger.info("resize attempt \(attempt): position \(positionError.rawValue) -> \(moved.map(NSStringFromRect) ?? "-", privacy: .public), size \(sizeError.rawValue) -> \(after.map(NSStringFromRect) ?? "-", privacy: .public)")
            guard let after, abs(after.minX - placed.frame.minX) >= 1 || abs(after.minY - placed.frame.minY) >= 1
                    || abs(after.width - placed.frame.width) >= 1 || abs(after.height - placed.frame.height) >= 1 else { return }
            try? await Task.sleep(for: Self.settleAfterMove)
            if Task.isCancelled { return }
        }
    }

    /// The part of the screen that holds most of `frame` and is not taken by the menu bar or the Dock, in Accessibility's
    /// coordinates (the primary screen's top-left corner is the origin).
    private static func visibleArea(of frame: CGRect) -> CGRect? {
        FitPlacement.visibleArea(for: frame, among: screens().map(\.visible))
    }

    /// Every screen, whole and without the menu bar and the Dock, in Accessibility's coordinates.
    private static func screens() -> [OffscreenPlacement.Screen] {
        guard let primary = NSScreen.screens.first else { return [] }
        func flipped(_ rect: CGRect) -> CGRect {
            CGRect(x: rect.minX, y: primary.frame.height - rect.maxY, width: rect.width, height: rect.height)
        }
        return NSScreen.screens.map { OffscreenPlacement.Screen(frame: flipped($0.frame), visible: flipped($0.visibleFrame)) }
    }

    /// Brings the window back onto the screen when part of it is past the screen's edge (M-24): there the capture shows
    /// black and clicks reach nothing. Called when the stream opens; the move comes back as a frame change like any other.
    func bringOnScreen() {
        guard Self.bringOnScreen(window), let frame = AXWindowController.frame(of: window) else { return }
        // The place the window grows from, if it does before the notification of this move is here.
        lastFrame = frame
    }

    /// The window's frame changed from `previous`, not by a placement of ours: once the changes have settled, and nobody
    /// holds the mouse button (an edge or the title bar being dragged), a window that grew past the screen's edge is
    /// brought back, once. Apps that make their own window larger leave the new part black otherwise (G-120).
    private func checkGrowth(from previous: CGRect) {
        if frameBeforeChange == nil { frameBeforeChange = previous }
        growthCheck?.cancel()
        growthCheck = Task { [weak self] in
            repeat {
                try? await Task.sleep(for: Self.settleAfterGrowth)
                if Task.isCancelled { return }
            } while CGEventSource.buttonState(.combinedSessionState, button: .left)
            guard let self, self.observer != nil, let before = self.frameBeforeChange else { return }
            self.frameBeforeChange = nil
            guard let frame = AXWindowController.frame(of: self.window),
                  OffscreenPlacement.isPastEdgeByGrowth(from: before, to: frame, among: Self.screens()) else { return }
            self.bringOnScreen()
        }
    }

    private func cancelGrowthCheck() {
        growthCheck?.cancel()
        frameBeforeChange = nil
    }

    /// `bringOnScreen()` for any window (the input injector calls it before a press on the part that is off the screen).
    /// Returns whether the window was moved.
    @discardableResult
    static func bringOnScreen(_ window: AXUIElement) -> Bool {
        guard let frame = AXWindowController.frame(of: window),
              let origin = OffscreenPlacement.origin(for: frame, among: screens()) else { return false }
        let error = AXWindowController.setPosition(origin, of: window)
        logger.notice("window \(NSStringFromRect(frame), privacy: .public) reaches past the screen's edge: moved to \(NSStringFromPoint(origin), privacy: .public) (\(error.rawValue))")
        return error == .success
    }

    func setMinimized(_ isMinimized: Bool) {
        AXWindowController.setMinimized(isMinimized, window: window)
    }

    var closeButtonOrigin: CGPoint? {
        AXWindowController.closeButtonOrigin(of: window)
    }

    func pressCloseButton() {
        AXWindowController.pressCloseButton(of: window)
    }

    private var refcon: UnsafeMutableRawPointer { Unmanaged.passUnretained(self).toOpaque() }

    private func observe(_ element: AXUIElement) {
        guard let observer else { return }
        for notification in Self.windowNotifications {
            AXObserverAddNotification(observer, element, notification as CFString, refcon)
        }
    }

    private func unobserve(_ element: AXUIElement) {
        guard let observer else { return }
        for notification in Self.windowNotifications {
            AXObserverRemoveNotification(observer, element, notification as CFString)
        }
    }

    /// The window is at `frame` and not where `resize(to:)` put it: the place it was moved from is not to be restored.
    private func forgetHomeIfMoved(to frame: CGRect) {
        guard let expected = expectedOrigin, abs(frame.minX - expected.x) > 2 || abs(frame.minY - expected.y) > 2 else { return }
        homeOrigin = nil
        expectedOrigin = nil
    }

    private func handle(_ element: AXUIElement, _ notification: String) {
        guard observer != nil else { return }
        let isOwnWindow = CFEqual(element, window)
        switch notification {
        case kAXMovedNotification, kAXResizedNotification:
            guard isOwnWindow, let frame = AXWindowController.frame(of: window) else { return }
            let previous = lastFrame
            lastFrame = frame
            // The user or the app moved it: the place it was moved from is not to be restored. Not while a placement is
            // running: the retries set the position again, and an app that put the window back meanwhile is not a user.
            if placingCount == 0 {
                forgetHomeIfMoved(to: frame)
                checkGrowth(from: previous)
            } else {
                // The placement keeps the window on the screen.
                cancelGrowthCheck()
            }
            handler(.frame(frame))
        case kAXTitleChangedNotification:
            guard isOwnWindow else { return }
            handler(.title(AXWindowController.title(of: window)))
        case kAXWindowMiniaturizedNotification, kAXWindowDeminiaturizedNotification:
            guard isOwnWindow else { return }
            handler(.minimized(notification == kAXWindowMiniaturizedNotification))
        case kAXUIElementDestroyedNotification:
            guard isOwnWindow else { return }
            // At once, before the wait: the app focuses its next window meanwhile (G-109).
            handler(.closing)
            // Closing a native tab destroys its window while another tab takes its place.
            Task { [weak self] in
                try? await Task.sleep(for: .milliseconds(300))
                self?.followReplacementOrClose()
            }
        case kAXFocusedWindowChangedNotification, kAXMainWindowChangedNotification:
            tabSwitchCheck?.cancel()
            logFocusChange(notification, to: element, isOwnWindow: isOwnWindow)
            if !isOwnWindow, isAtSamePlace(element) {
                // Switching native tabs hides this window and shows another one in the same frame.
                guard Self.isOnScreen(windowID) else {
                    retarget(to: element)
                    return handler(.focused(true))
                }
                // Tells the focus once it is known whether this was a tab switch.
                return followTabSwitch(to: element)
            }
            // The main window is not always the focused one (a panel may have the focus).
            handler(.focused(isFocused(notification == kAXFocusedWindowChangedNotification
                ? element : AXWindowController.focusedWindow(processID: processID))))
            if !isOwnWindow, notification == kAXFocusedWindowChangedNotification,
               AXWindowController.role(of: element) == kAXWindowRole, let id = AXWindowController.windowID(of: element) {
                handler(.otherWindowFocused(id))
            }
        case kAXWindowCreatedNotification:
            if let id = AXWindowController.windowID(of: element) { handler(.windowCreated(id)) }
        case kAXSheetCreatedNotification:
            handler(.sheetCreated)
        default:
            break
        }
    }

    private func followReplacementOrClose() {
        guard observer != nil else { return }
        if let focused = AXWindowController.focusedWindow(processID: processID), !CFEqual(focused, window), isAtSamePlace(focused) {
            retarget(to: focused)
        } else {
            unobserve(window)
            handler(.closed)
        }
    }

    /// Native tabs: Finder and Terminal post no focus change when an existing tab is chosen (only when a new tab is
    /// made; log of 2026-10-28), so a tracked window that left the screen is replaced by the app's window shown at
    /// the same place (the focused one first). Nothing is shown there while the app is hidden, minimized or on another
    /// Space, so those keep the window.
    private func followHiddenTab() {
        guard !Self.isOnScreen(windowID) else { return }
        let focused = AXWindowController.focusedWindow(processID: processID)
        let candidates = (focused.map { [$0] } ?? []) + AXWindowController.windows(processID: processID)
        guard let replacement = candidates.first(where: { candidate in
            guard !CFEqual(candidate, window), AXWindowController.role(of: candidate) == kAXWindowRole,
                  let id = AXWindowController.windowID(of: candidate) else { return false }
            return isAtSamePlace(candidate) && Self.isOnScreen(id)
        }) else { return }
        Self.logger.info("""
            hidden tab: window \(self.windowID, privacy: .public) left the screen; following window \
            \(AXWindowController.windowID(of: replacement).map(String.init) ?? "?", privacy: .public) at the same place
            """)
        tabSwitchCheck?.cancel()
        retarget(to: replacement)
        handler(.focused(isFocused(focused)))
    }

    /// Diagnostics for native tabs (black after a switch in Finder and Terminal, 2026-10-28).
    private func logFocusChange(_ notification: String, to element: AXUIElement, isOwnWindow: Bool) {
        let id = AXWindowController.windowID(of: element)
        let frame = AXWindowController.frame(of: element)
        Self.logger.info("""
            \(notification, privacy: .public): to window \(id.map(String.init) ?? "?", privacy: .public) \
            frame \(frame.map { "\($0)" } ?? "?", privacy: .public) on screen \(id.map(Self.isOnScreen).map(String.init) ?? "?", privacy: .public); \
            tracked window \(self.windowID, privacy: .public) frame \("\(self.lastFrame)", privacy: .public) \
            on screen \(Self.isOnScreen(self.windowID), privacy: .public); own \(isOwnWindow, privacy: .public) \
            same place \(self.isAtSamePlace(element), privacy: .public)
            """)
    }

    /// The focus moved to a window at the same place while this one was still on screen. Native tabs in Finder and
    /// Terminal showed a black window (the capture drew only this window, now hidden, because another window of the
    /// app had the focus); the likely cause is that the previous tab leaves the screen after the focus moves (not
    /// verified; the log tells). Waits a little for that before treating it as a focus change.
    private func followTabSwitch(to element: AXUIElement) {
        let windowID = windowID
        tabSwitchCheck = Task { [weak self] in
            for delay in Self.tabSwitchChecks {
                try? await Task.sleep(for: delay)
                guard let self, !Task.isCancelled, self.observer != nil, self.windowID == windowID else { return }
                let focused = AXWindowController.focusedWindow(processID: self.processID)
                guard let focused, CFEqual(focused, element), self.isAtSamePlace(element) else {
                    return self.handler(.focused(self.isFocused(focused)))
                }
                if !Self.isOnScreen(windowID) {
                    Self.logger.info("tab switch: window \(windowID, privacy: .public) left the screen after the focus moved")
                    self.retarget(to: element)
                    return self.handler(.focused(true))
                }
            }
            guard let self, !Task.isCancelled else { return }
            Self.logger.info("focus moved to another window at the same place; window \(windowID, privacy: .public) stays on screen")
            self.handler(.focused(self.isFocused(element)))
        }
    }

    private func retarget(to element: AXUIElement) {
        guard let id = AXWindowController.windowID(of: element), let frame = AXWindowController.frame(of: element) else { return }
        unobserve(window)
        cancelGrowthCheck()
        window = element
        windowID = id
        lastFrame = frame
        observe(element)
        handler(.retargeted(windowID: id, frame: frame, title: AXWindowController.title(of: element)))
    }

    /// The window itself, a sheet attached to it, or a dialog of the app inside it is focused. Such a dialog is drawn in
    /// this window's stream (G-93, `WindowCaptureSession.drawsOverTarget`), and so are its menus and input-method
    /// candidates only while the stream counts as focused (review 2b84075..88e8c73, agy R4).
    private func isFocused(_ element: AXUIElement?) -> Bool {
        guard let element else { return false }
        if CFEqual(element, window) { return true }
        switch AXWindowController.role(of: element) {
        case kAXSheetRole:
            guard let parent = AXWindowController.parent(of: element) else { return false }
            return CFEqual(parent, window)
        case kAXWindowRole:
            guard WindowCatalog.isChildWindow(AXWindowController.kind(of: element)),
                  let frame = AXWindowController.frame(of: element) else { return false }
            return !ChildDialogRule.reachesOutside(frame, owner: lastFrame)
        default:
            return false
        }
    }

    private func isAtSamePlace(_ element: AXUIElement) -> Bool {
        guard let frame = AXWindowController.frame(of: element) else { return false }
        return abs(frame.minX - lastFrame.minX) <= 2 && abs(frame.minY - lastFrame.minY) <= 2
            && abs(frame.width - lastFrame.width) <= 2 && abs(frame.height - lastFrame.height) <= 2
    }

    private static func isOnScreen(_ windowID: CGWindowID) -> Bool {
        guard let info = (CGWindowListCopyWindowInfo([.optionIncludingWindow], windowID) as? [[String: Any]])?.first else { return false }
        return info[kCGWindowIsOnscreen as String] as? Bool ?? false
    }
}

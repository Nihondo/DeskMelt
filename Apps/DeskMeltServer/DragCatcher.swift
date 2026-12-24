import AppKit
import Carbon.HIToolbox
import os

/// Catches the files of a drag that a client is pulling out of one of this Mac's windows (Phase 14-4). While the user
/// drags files at the client, the client's input keeps the button down here (`InputInjector`), so a real drag session
/// of the dragged app is running. When the client's pointer leaves the video, it probes: a nearly invisible window is
/// put under the pointer, a one-pixel drag move makes the drag enter it, and `draggingEntered` reads the file URLs.
/// The drag then waits there, with the button down, while the client drags the files locally. When they are dropped
/// there, the button is released over this window (`performDragOperation` hands the URLs on, to be sent); when
/// they are not, Escape ends the drag.
///
/// Only files that exist (file URLs) are caught. Promised files (Mail attachments, Photos) are written only when the
/// drag is dropped, and a drop is the end of it, so they would have to be accepted before the client can say yes.
@MainActor
final class DragCatcher {
    static let shared = DragCatcher()
    private static let logger = Logger(subsystem: "com.dmng.deskmelt.DeskMeltServer", category: "drag")
    private static let size: CGFloat = 80
    /// The drag entering the window is waited for this long.
    private static let enterTimeout: TimeInterval = 0.6
    /// A drag waiting for the client's drop is cancelled after this long.
    private static let holdTimeout: TimeInterval = 120

    private var panel: NSPanel?
    private var point = CGPoint.zero
    private var urls: [URL] = []
    private var probeCompletion: (@Sendable ([URL]?) -> Void)?
    private var dropCompletion: (@Sendable ([URL]?) -> Void)?
    /// Changes with every probe, so that an old timeout does not end a newer drag.
    private var generation = 0

    var isActive: Bool { panel != nil }

    /// Puts the catcher under `point` (global display coordinates, top-left origin) and asks the running drag what
    /// it carries. `completion` gets the file URLs, or nil when the drag carries none (or none arrived in time).
    func begin(at point: CGPoint, completion: @escaping @Sendable ([URL]?) -> Void) {
        guard !isActive else { return completion(nil) }
        self.point = point
        probeCompletion = completion
        generation += 1
        let current = generation

        let view = DragCatcherView(frame: NSRect(x: 0, y: 0, width: Self.size, height: Self.size))
        view.catcher = self
        view.registerForDraggedTypes([.fileURL])
        let panel = NSPanel(contentRect: NSRect(x: point.x - Self.size / 2, y: Self.appKitY(point.y) - Self.size / 2,
                                                width: Self.size, height: Self.size),
                            styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = false
        panel.level = .popUpMenu
        panel.sharingType = .none
        panel.collectionBehavior = [.canJoinAllSpaces, .stationary, .ignoresCycle, .fullScreenAuxiliary]
        panel.contentView = view
        panel.orderFrontRegardless()
        self.panel = panel

        // A drag only notices a window that appeared under the pointer when the pointer moves.
        DispatchQueue.global(qos: .userInteractive).async {
            Thread.sleep(forTimeInterval: 0.05)
            Self.postMouse(.leftMouseDragged, CGPoint(x: point.x + 1, y: point.y))
            Thread.sleep(forTimeInterval: 0.03)
            Self.postMouse(.leftMouseDragged, point)
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + Self.enterTimeout) { [weak self] in
            guard let self, self.generation == current, let completion = self.probeCompletion else { return }
            Self.logger.info("the drag did not enter the catcher")
            self.probeCompletion = nil
            self.finish()
            completion(nil)
        }
    }

    /// The client dropped the files: releases the button over the catcher so that it takes the drop. `completion`
    /// gets the URLs, or nil if nothing was waiting.
    func drop(completion: @escaping @Sendable ([URL]?) -> Void) {
        guard isActive, !urls.isEmpty, dropCompletion == nil else { return completion(nil) }
        dropCompletion = completion
        let point = point
        Self.logger.info("releasing the button over the catcher")
        // While the client dragged on, the remote pointer slid along the edge of the video, away from where the
        // catcher is: bring it back, let the drag settle on the catcher, then release.
        DispatchQueue.global(qos: .userInteractive).async {
            Self.postMouse(.leftMouseDragged, CGPoint(x: point.x + 1, y: point.y))
            Thread.sleep(forTimeInterval: 0.04)
            Self.postMouse(.leftMouseDragged, point)
            Thread.sleep(forTimeInterval: 0.12)
            Self.postMouse(.leftMouseUp, point)
        }
        let current = generation
        DispatchQueue.main.asyncAfter(deadline: .now() + 2) { [weak self] in
            guard let self, self.generation == current, let completion = self.dropCompletion else { return }
            Self.logger.error("the catcher got no drop")
            self.dropCompletion = nil
            self.finish()
            completion(nil)
        }
    }

    /// Ends the drag without a drop: Escape cancels it, then the button is released.
    func cancel() {
        guard isActive else { return }
        let probe = probeCompletion
        let drop = dropCompletion
        probeCompletion = nil
        dropCompletion = nil
        let point = point
        DispatchQueue.global(qos: .userInteractive).async {
            Self.postKey(UInt16(kVK_Escape), isDown: true)
            Self.postKey(UInt16(kVK_Escape), isDown: false)
            Thread.sleep(forTimeInterval: 0.05)
            Self.postMouse(.leftMouseUp, point)
        }
        // The window stays a moment longer so that the release lands on it and not on what is below.
        let panel = panel
        self.panel = nil
        generation += 1
        urls = []
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.3) { panel?.orderOut(nil) }
        probe?(nil)
        drop?(nil)
    }

    // MARK: Drag destination (called by the view)

    fileprivate func entered(_ info: any NSDraggingInfo) -> NSDragOperation {
        guard let completion = probeCompletion else { return urls.isEmpty ? [] : .copy }
        probeCompletion = nil
        let found = info.draggingPasteboard.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL] ?? []
        Self.logger.info("the drag entered the catcher with \(found.count) file(s)")
        guard !found.isEmpty else {
            finish()
            completion(nil)
            return []
        }
        urls = found
        let current = generation
        DispatchQueue.main.asyncAfter(deadline: .now() + Self.holdTimeout) { [weak self] in
            if let self, self.generation == current, self.isActive {
                Self.logger.error("no drop within \(Self.holdTimeout, privacy: .public) s; cancelling the drag")
                self.cancel()
            }
        }
        completion(found)
        return .copy
    }

    fileprivate func exited() {
        Self.logger.info("the drag left the catcher")
    }

    fileprivate func performed() -> Bool {
        Self.logger.info("performDragOperation, drop requested: \(self.dropCompletion != nil, privacy: .public)")
        guard let completion = dropCompletion else {
            // The remote drag ended by itself (the user let go there); there is nobody to give the files to.
            Self.logger.info("the drag was dropped on the catcher without a request")
            finish()
            return false
        }
        dropCompletion = nil
        let result = urls
        finish()
        completion(result)
        return true
    }

    private func finish() {
        panel?.orderOut(nil)
        panel = nil
        urls = []
        generation += 1
    }

    // MARK: Events

    private nonisolated static func postMouse(_ type: CGEventType, _ point: CGPoint) {
        CGEvent(mouseEventSource: CGEventSource(stateID: .hidSystemState), mouseType: type, mouseCursorPosition: point,
                mouseButton: .left)?.post(tap: .cghidEventTap)
    }

    private nonisolated static func postKey(_ code: UInt16, isDown: Bool) {
        CGEvent(keyboardEventSource: CGEventSource(stateID: .hidSystemState), virtualKey: code, keyDown: isDown)?
            .post(tap: .cghidEventTap)
    }

    /// AppKit's y runs up from the bottom of the main display, `CGEvent`'s down from its top.
    private static func appKitY(_ y: CGFloat) -> CGFloat {
        CGDisplayBounds(CGMainDisplayID()).height - y
    }
}

/// The catcher's content: takes the drag and, being nearly opaque, the clicks that would reach the window below.
private final class DragCatcherView: NSView {
    weak var catcher: DragCatcher?

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func draw(_ dirtyRect: NSRect) {
        NSColor(white: 0, alpha: 0.01).setFill()
        dirtyRect.fill()
    }

    override func draggingEntered(_ sender: any NSDraggingInfo) -> NSDragOperation {
        catcher?.entered(sender) ?? []
    }

    override func draggingUpdated(_ sender: any NSDraggingInfo) -> NSDragOperation {
        catcher?.isActive == true ? .copy : []
    }

    override func draggingExited(_ sender: (any NSDraggingInfo)?) {
        catcher?.exited()
    }

    override func performDragOperation(_ sender: any NSDraggingInfo) -> Bool {
        catcher?.performed() ?? false
    }
}

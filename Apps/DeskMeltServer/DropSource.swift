import AppKit
import os

/// Drops files on whatever app is under a point of the screen, the way a user would drag them there (Phase 14-3):
/// a nearly invisible, non-activating panel is put under the pointer, a mouse-down is injected on it so that it starts a
/// real drag session with the files, and the drag and the button release are injected on to the point. The app under
/// it takes the drop like any other (Finder copies, Mail attaches, editors open); `operation` tells whether one did.
///
/// Findings of spike S15 (`docs/development-plan.md` §21.7): a completely transparent window lets the click through
/// to the window below, hence the faint fill; `beginDraggingSession` runs the drag's tracking loop inside `mouseDown`,
/// so the rest of the drag cannot be injected from the main thread; and whatever happens, the button must be released.
@MainActor
final class DropSource: NSObject, NSDraggingSource {
    static let shared = DropSource()
    private static let logger = Logger(subsystem: "com.dmng.deskmelt.DeskMeltServer", category: "drop")
    /// How long a drop may take before the button is let go and the files are saved instead.
    private static let timeout: TimeInterval = 8
    private static let panelSize: CGFloat = 60

    private var panel: NSPanel?
    private var completion: ((Bool) -> Void)?
    private var isBusy = false

    /// Drags `files` onto `point` (global display coordinates, top-left origin, as `CGEvent` uses).
    /// `completion` gets true when an app took the drop. Only one drop at a time; another gets false at once.
    func drop(files: [URL], at point: CGPoint, completion: @escaping (Bool) -> Void) {
        guard !isBusy, !files.isEmpty else { return completion(false) }
        isBusy = true
        self.completion = completion

        let start = Self.startPoint(for: point)
        let view = DropSourceView(frame: NSRect(x: 0, y: 0, width: Self.panelSize, height: Self.panelSize))
        view.files = files
        view.source = self
        let panel = NSPanel(contentRect: NSRect(x: start.x - Self.panelSize / 2, y: Self.appKitY(start.y) - Self.panelSize / 2,
                                                width: Self.panelSize, height: Self.panelSize),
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

        // The mouse is injected from a thread of its own: once the drag session has begun, the main thread is inside its loop.
        let lastPoint = point
        DispatchQueue.global(qos: .userInteractive).async {
            Self.inject(from: start, to: lastPoint)
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + Self.timeout) { [weak self] in
            if self?.isBusy == true {
                Self.logger.error("drop timed out")
                self?.finish(false)
            }
        }
    }

    /// The press, the drag with a short stop over the target (apps decide about a drop while it hovers), the release.
    private nonisolated static func inject(from start: CGPoint, to end: CGPoint) {
        let source = CGEventSource(stateID: .hidSystemState)
        func post(_ type: CGEventType, _ point: CGPoint) {
            CGEvent(mouseEventSource: source, mouseType: type, mouseCursorPosition: point, mouseButton: .left)?.post(tap: .cghidEventTap)
        }
        post(.mouseMoved, start)
        Thread.sleep(forTimeInterval: 0.15)
        post(.leftMouseDown, start)
        // Let the panel's mouse-down begin the session.
        Thread.sleep(forTimeInterval: 0.3)
        let steps = 20
        for step in 1...steps {
            let fraction = CGFloat(step) / CGFloat(steps)
            post(.leftMouseDragged, CGPoint(x: start.x + (end.x - start.x) * fraction, y: start.y + (end.y - start.y) * fraction))
            Thread.sleep(forTimeInterval: 0.015)
        }
        // Hover: a few small moves, so that the target gets its drag-updated messages and highlights.
        for jiggle in 0..<6 {
            post(.leftMouseDragged, CGPoint(x: end.x + CGFloat(jiggle % 2), y: end.y))
            Thread.sleep(forTimeInterval: 0.05)
        }
        post(.leftMouseUp, end)
    }

    func sessionBegan() {
        Self.logger.debug("drop session began")
    }

    nonisolated func draggingSession(_ session: NSDraggingSession, sourceOperationMaskFor context: NSDraggingContext) -> NSDragOperation {
        .copy
    }

    nonisolated func draggingSession(_ session: NSDraggingSession, endedAt screenPoint: NSPoint, operation: NSDragOperation) {
        Task { @MainActor in
            Self.logger.info("drop ended with operation \(operation.rawValue)")
            self.finish(!operation.isEmpty)
        }
    }

    private func finish(_ didDrop: Bool) {
        guard isBusy else { return }
        isBusy = false
        // If the session never began or got stuck, the button may still be down in the system's eyes.
        if !didDrop, NSEvent.pressedMouseButtons & 1 != 0, let location = CGEvent(source: nil)?.location {
            CGEvent(mouseEventSource: nil, mouseType: .leftMouseUp, mouseCursorPosition: location, mouseButton: .left)?.post(tap: .cghidEventTap)
        }
        panel?.orderOut(nil)
        panel = nil
        let completion = completion
        self.completion = nil
        completion?(didDrop)
    }

    // MARK: Geometry

    /// Where the drag begins: a little to the left of the target (to the right at the left edge of the display), so
    /// that the pointer travels over the target's window and does not start on it.
    private static func startPoint(for point: CGPoint) -> CGPoint {
        var display = CGDirectDisplayID()
        var count: UInt32 = 0
        CGGetDisplaysWithPoint(point, 1, &display, &count)
        let bounds = count > 0 ? CGDisplayBounds(display) : CGDisplayBounds(CGMainDisplayID())
        let offset: CGFloat = 140
        let left = point.x - offset
        let x = left >= bounds.minX + 40 ? left : min(point.x + offset, bounds.maxX - 40)
        return CGPoint(x: x, y: point.y)
    }

    /// AppKit's y runs up from the bottom of the main display, `CGEvent`'s down from its top.
    private static func appKitY(_ y: CGFloat) -> CGFloat {
        CGDisplayBounds(CGMainDisplayID()).height - y
    }
}

/// The panel's content: takes the injected mouse-down and starts the drag with the files.
private final class DropSourceView: NSView {
    var files: [URL] = []
    weak var source: DropSource?

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    /// Completely transparent pixels let clicks through to the window below; this is nearly invisible but takes them.
    override func draw(_ dirtyRect: NSRect) {
        NSColor(white: 0, alpha: 0.01).setFill()
        dirtyRect.fill()
    }

    override func mouseDown(with event: NSEvent) {
        guard let source else { return }
        let items = files.map { url -> NSDraggingItem in
            let item = NSDraggingItem(pasteboardWriter: url as NSURL)
            item.setDraggingFrame(NSRect(x: 0, y: 0, width: 32, height: 32), contents: NSWorkspace.shared.icon(forFile: url.path))
            return item
        }
        MainActor.assumeIsolated { source.sessionBegan() }
        beginDraggingSession(with: items, event: event, source: source)
    }
}

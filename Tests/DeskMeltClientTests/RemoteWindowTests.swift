import AppKit
import AVFoundation
import DMClient
import DMInput
import DMProtocol
import SwiftUI
import XCTest

@MainActor
final class RemoteWindowTests: XCTestCase {
    private func started(_ id: UInt32, windowID: UInt32, parent: UInt32? = nil) -> StreamStarted {
        StreamStarted(streamID: id,
                      window: WindowInfo(windowID: windowID, processID: 1, bundleID: nil, appName: "Test",
                                         title: "Window \(windowID)", frame: CGRect(x: 20, y: 30, width: 400, height: 300)),
                      encoding: EncodingProfile(codec: .hevc, lowLatency: true, scale: .native, maxFrameRate: 60),
                      parentStreamID: parent)
    }

    func testActivityFollowsTheWindowBeingVisible() {
        XCTAssertEqual(RemoteWindowController.activity(for: [.visible]), .active)
        XCTAssertEqual(RemoteWindowController.activity(for: []), .suspended)
        XCTAssertEqual(RemoteWindowController.activity(for: [.visible], isMiniaturized: true), .suspended,
                       "a minimized window is not watched whatever occlusionState says")
    }

    func testAWindowThatIsNotShownSaysSoOnceAndAgainAfterABind() {
        // A window that was never shown has no visible part.
        let controller = RemoteWindowController(started: started(1, windowID: 10), hostName: "Test", serverPlatform: .macOS)
        var told: [StreamActivity] = []
        controller.onActivityChange = { told.append($0) }
        XCTAssertTrue(told.isEmpty, "a window that is shown has nothing to say")
        let notification = Notification(name: NSWindow.didChangeOcclusionStateNotification)
        controller.windowDidChangeOcclusionState(notification)
        controller.windowDidChangeOcclusionState(notification)
        XCTAssertEqual(told, [.suspended], "said once, not at every notification")
        // A new stream after a reconnect is told again.
        var again: [StreamActivity] = []
        controller.onActivityChange = { again.append($0) }
        XCTAssertEqual(again, [.suspended])
    }

    func testADialogLeavesItsActivityToItsWindow() {
        let dialog = RemoteWindowController(started: started(2, windowID: 11, parent: 1), hostName: "Test", serverPlatform: .macOS)
        var told: [StreamActivity] = []
        dialog.onActivityChange = { told.append($0) }
        dialog.windowDidChangeOcclusionState(Notification(name: NSWindow.didChangeOcclusionStateNotification))
        XCTAssertTrue(told.isEmpty)
    }

    /// The pointer another client moves (G-118) is drawn on the picture until this Mac's own pointer does something there.
    func testTheRemotePointerIsDrawnOnThePictureUntilTheMouseMovesHere() throws {
        // A 400 × 300 window at double size, with bars of 100 on the left and right.
        let view = RemoteContentView(frame: CGRect(x: 0, y: 0, width: 1000, height: 600))
        view.videoAspectSize = CGSize(width: 400, height: 300)
        let image = NSImage(size: CGSize(width: 10, height: 20), flipped: false) { NSColor.red.setFill(); $0.fill(); return true }
        view.remoteCursor = NSCursor(image: image, hotSpot: CGPoint(x: 2, y: 3))
        let pointer = try XCTUnwrap(view.layer?.sublayers?.compactMap { $0 as? RemotePointerLayer }.first)
        XCTAssertTrue(pointer.isHidden)
        view.remotePointer = NormalizedPoint(x: 0.5, y: 0.25)
        XCTAssertFalse(pointer.isHidden)
        // The hot spot is at (500, 450) from the bottom: the image begins 4 to the left of it and 6 above it.
        XCTAssertEqual(pointer.frame, CGRect(x: 496, y: 416, width: 20, height: 40))
        XCTAssertNotNil(pointer.contents)
        view.setFrameSize(CGSize(width: 400, height: 300))
        XCTAssertEqual(pointer.frame, CGRect(x: 198, y: 208, width: 10, height: 20), "it follows the picture's size")
        let move = try XCTUnwrap(NSEvent.mouseEvent(with: .mouseMoved, location: CGPoint(x: 10, y: 10), modifierFlags: [], timestamp: 0,
                                                    windowNumber: 0, context: nil, eventNumber: 0, clickCount: 0, pressure: 0))
        view.mouseMoved(with: move)
        XCTAssertTrue(pointer.isHidden)
        XCTAssertNil(view.remotePointer)
    }

    func testTheRemotePointerGoesWithItsStream() {
        let controller = RemoteWindowController(started: started(1, windowID: 10), hostName: "Test", serverPlatform: .macOS)
        controller.setRemotePointer(NormalizedPoint(x: 0.5, y: 0.5))
        XCTAssertNotNil(controller.contentView.remotePointer)
        controller.rebind(to: started(2, windowID: 10))
        XCTAssertNil(controller.contentView.remotePointer)
    }

    /// The message over a window narrower than its card was cut off on both sides (W-136 check, 2026-12-30).
    func testTheStatusCardFitsANarrowWindow() throws {
        let view = RemoteContentView(frame: CGRect(x: 0, y: 0, width: 406, height: 292))
        view.showStatus(.elevatedWindowConsent)
        let card = try XCTUnwrap(view.subviews.first { $0 is NSHostingView<AnyView> && !$0.isHidden })
        XCTAssertLessThanOrEqual(card.frame.width, 406)
        XCTAssertGreaterThanOrEqual(card.frame.minX, 0)
        let narrowHeight = card.frame.height
        // It follows the window: the full card in a wide one, centred, with fewer lines.
        view.setFrameSize(CGSize(width: 900, height: 600))
        XCTAssertGreaterThan(card.frame.width, 406)
        XCTAssertLessThan(card.frame.height, narrowHeight)
        XCTAssertEqual(card.frame.midX, 450, accuracy: 1)
        view.setFrameSize(CGSize(width: 300, height: 292))
        XCTAssertLessThanOrEqual(card.frame.width, 300)
        XCTAssertGreaterThan(card.frame.height, narrowHeight, "the text wraps instead of being cut")
    }

    func testMarkedSelectionAndCommit() {
        let view = RemoteContentView(frame: CGRect(x: 0, y: 0, width: 400, height: 300))
        view.isLocalInputEnabled = true
        var input: [InputEvent] = []
        view.onInput = { input.append($0) }
        view.setMarkedText("日本語の変換", selectedRange: NSRange(location: 2, length: 2), replacementRange: NSRange(location: NSNotFound, length: 0))
        XCTAssertEqual(view.markedRange(), NSRange(location: 0, length: 6))
        XCTAssertEqual(view.selectedRange(), NSRange(location: 2, length: 2))
        XCTAssertEqual(view.attributedSubstring(forProposedRange: NSRange(location: 2, length: 2), actualRange: nil)?.string, "語の")
        XCTAssertTrue(input.isEmpty)
        view.insertText("日本語の変換", replacementRange: NSRange(location: NSNotFound, length: 0))
        XCTAssertEqual(input, [.text("日本語の変換")])
        XCTAssertFalse(view.hasMarkedText())
    }

    private func key(_ type: NSEvent.EventType, _ keyCode: UInt16, _ characters: String,
                     modifiers: NSEvent.ModifierFlags = [], isARepeat: Bool = false) -> NSEvent {
        NSEvent.keyEvent(with: type, location: .zero, modifierFlags: modifiers, timestamp: 0, windowNumber: 0, context: nil,
                         characters: characters, charactersIgnoringModifiers: characters, isARepeat: isARepeat, keyCode: keyCode)!
    }

    /// Without the event tap (no Accessibility) the view gets the keys itself: a key the local input method took is not
    /// released on the server either, and a key sent as a key is pressed and released there (M-34, 2026-12-07).
    func testWithoutTheTapAReleaseGoesWhereItsPressWent() {
        let view = RemoteContentView(frame: CGRect(x: 0, y: 0, width: 400, height: 300))
        var input: [InputEvent] = []
        view.onInput = { input.append($0) }
        view.isLocalInputEnabled = true
        // (Outside a window the input method commits a typed letter at once: the text is what it sends.)
        view.keyDown(with: key(.keyDown, 40, "k"))
        view.keyUp(with: key(.keyUp, 40, "k"))
        XCTAssertEqual(input, [.text("k")], "the input method's key: neither its press nor its release reaches the server")
        input.removeAll()
        // Return is a key while nothing is being composed: pressed and released on the server.
        view.keyDown(with: key(.keyDown, 36, "\r"))
        view.keyUp(with: key(.keyUp, 36, "\r"))
        XCTAssertEqual(input, [.key(keyCode: 36, isDown: true, isRepeat: false, modifiers: 0),
                               .key(keyCode: 36, isDown: false, isRepeat: false, modifiers: 0)])
        input.removeAll()
        // A key pressed for the input method and released after the mode went off: the server never saw it down.
        view.keyDown(with: key(.keyDown, 7, "x"))
        view.isLocalInputEnabled = false
        view.keyUp(with: key(.keyUp, 7, "x"))
        XCTAssertEqual(input, [.text("x")])
        input.removeAll()
        // With the mode off the same key is a key again, press and release.
        view.keyDown(with: key(.keyDown, 7, "x"))
        view.keyUp(with: key(.keyUp, 7, "x"))
        XCTAssertEqual(input, [.key(keyCode: 7, isDown: true, isRepeat: false, modifiers: 0),
                               .key(keyCode: 7, isDown: false, isRepeat: false, modifiers: 0)])
    }

    /// A release whose press the view did not send is not sent: the server never had that key down (found while looking
    /// into G-88).
    func testWithoutTheTapAReleaseWithoutItsPressIsNotSent() {
        let view = RemoteContentView(frame: CGRect(x: 0, y: 0, width: 400, height: 300))
        var input: [InputEvent] = []
        view.onInput = { input.append($0) }
        view.keyUp(with: key(.keyUp, 0, "a"))
        XCTAssertTrue(input.isEmpty, "\(input)")
        view.keyDown(with: key(.keyDown, 0, "a"))
        view.keyUp(with: key(.keyUp, 0, "a"))
        view.keyUp(with: key(.keyUp, 0, "a"))
        XCTAssertEqual(input, [.key(keyCode: 0, isDown: true, isRepeat: false, modifiers: 0),
                               .key(keyCode: 0, isDown: false, isRepeat: false, modifiers: 0)])
    }

    /// The repeats of a held key go where its first press went, whatever the modifiers do meanwhile (review 2026-12-08).
    func testWithoutTheTapARepeatGoesWhereItsPressWent() {
        let view = RemoteContentView(frame: CGRect(x: 0, y: 0, width: 400, height: 300))
        var input: [InputEvent] = []
        view.onInput = { input.append($0) }
        view.isLocalInputEnabled = true
        let control = UInt64(NSEvent.ModifierFlags.control.rawValue)
        // ⌃K goes to the remote window; ⌃ let go while K repeats: the repeats and the release still go there.
        view.keyDown(with: key(.keyDown, 40, "k", modifiers: .control))
        view.keyDown(with: key(.keyDown, 40, "k", isARepeat: true))
        view.keyUp(with: key(.keyUp, 40, "k"))
        XCTAssertEqual(input, [.key(keyCode: 40, isDown: true, isRepeat: false, modifiers: control),
                               .key(keyCode: 40, isDown: true, isRepeat: true, modifiers: 0),
                               .key(keyCode: 40, isDown: false, isRepeat: false, modifiers: 0)])
        input.removeAll()
        // K pressed for the input method; ⌃ pressed while it repeats: nothing of it reaches the remote window as a key.
        view.keyDown(with: key(.keyDown, 40, "k"))
        view.keyDown(with: key(.keyDown, 40, "k", modifiers: .control, isARepeat: true))
        view.keyUp(with: key(.keyUp, 40, "k", modifiers: .control))
        XCTAssertFalse(input.contains { if case .key = $0 { true } else { false } }, "\(input)")
    }

    func testChildInheritsAppearanceAndIMEAndRebinds() throws {
        let parent = RemoteWindowController(started: started(1, windowID: 10), hostName: "Test", serverPlatform: .macOS)
        let child = RemoteWindowController(started: started(2, windowID: 11, parent: 1), hostName: "Test", serverPlatform: .macOS)
        defer { child.close(); parent.close() }
        parent.setPinned(true)
        parent.setGhostedWhenInactive(true)
        parent.setLocalInput(true)
        child.attach(to: parent)
        XCTAssertTrue(child.isLocalInputEnabled)
        XCTAssertTrue(child.isPinned)
        XCTAssertTrue(child.isGhostedWhenInactive)
        XCTAssertTrue(try XCTUnwrap(parent.window).childWindows?.contains(try XCTUnwrap(child.window)) == true)
        XCTAssertEqual(child.window?.level, .floating)
        var caretTracking: [Bool] = []
        child.onCaretTracking = { caretTracking.append($0) }
        child.rebind(to: started(3, windowID: 11, parent: 1))
        XCTAssertEqual(child.streamID, 3)
        XCTAssertEqual(child.windowID, 11)
        XCTAssertEqual(caretTracking, [true, true])
        XCTAssertTrue(child.isLocalInputEnabled)
    }

    func testAStaleReportDoesNotSwallowTheUsersRestore() {
        let stream = started(1, windowID: 10)
        let controller = RemoteWindowController(started: stream, hostName: "Test", serverPlatform: .macOS)
        defer { controller.close() }
        var requests: [Bool] = []
        controller.onMinimize = { requests.append($0) }
        controller.windowDidMiniaturize(Notification(name: NSWindow.didMiniaturizeNotification))
        controller.apply(WindowChanged(streamID: 1, window: stream.window, isMinimized: false))
        controller.windowDidDeminiaturize(Notification(name: NSWindow.didDeminiaturizeNotification))
        XCTAssertEqual(requests, [true, false])
        // A repeated delegate callback still cannot echo a request.
        controller.windowDidDeminiaturize(Notification(name: NSWindow.didDeminiaturizeNotification))
        XCTAssertEqual(requests, [true, false])
        controller.apply(WindowChanged(streamID: 1, window: stream.window, isMinimized: true))
        XCTAssertFalse(controller.window?.isMiniaturized ?? true)
    }

    private let closePoint = CGPoint(x: 375, y: 14)
    private let closeBounds = CGRect(x: 350, y: 0, width: 50, height: 28)

    private func windowsStream() -> StreamStarted {
        var stream = started(1, windowID: 10)
        stream.window.closeButtonBounds = closeBounds
        return stream
    }

    /// Uses the expected fitted video rectangle, including letterboxing; points are remote top-left DIPs.
    private func mouse(_ type: NSEvent.EventType, in view: RemoteContentView, at point: CGPoint,
                       modifiers: NSEvent.ModifierFlags = []) throws -> NSEvent {
        let video = AVMakeRect(aspectRatio: CGSize(width: 400, height: 300), insideRect: view.bounds)
        let local = CGPoint(x: video.minX + point.x / 400 * video.width,
                            y: video.maxY - point.y / 300 * video.height)
        return try XCTUnwrap(NSEvent.mouseEvent(with: type, location: view.convert(local, to: nil),
                                               modifierFlags: modifiers, timestamp: 0,
                                               windowNumber: view.window?.windowNumber ?? 0, context: nil,
                                               eventNumber: 0, clickCount: 1, pressure: 0))
    }

    private func click(_ view: RemoteContentView, at point: CGPoint? = nil,
                       modifiers: NSEvent.ModifierFlags = []) throws {
        view.mouseDown(with: try mouse(.leftMouseDown, in: view, at: point ?? closePoint, modifiers: modifiers))
        view.mouseUp(with: try mouse(.leftMouseUp, in: view, at: point ?? closePoint, modifiers: modifiers))
    }

    func testWindowsImageCloseSharesBothTitleBarModesAndCloseSettings() throws {
        _ = NSApplication.shared
        let settings = ClientSettings.shared
        let savedAction = settings.closeButtonAction
        let savedTitleBar = settings.windowsTitleBar
        defer { settings.closeButtonAction = savedAction; settings.windowsTitleBar = savedTitleBar }
        for titleBar in WindowsTitleBar.allCases {
            settings.windowsTitleBar = titleBar
            for action in CloseButtonAction.allCases {
                settings.closeButtonAction = action
                let controller = RemoteWindowController(started: windowsStream(), hostName: "Test", serverPlatform: .windows)
                defer { controller.close() }
                var localCloses = 0
                var remoteCloses = 0
                var input: [InputEvent] = []
                controller.onClose = { localCloses += 1 }
                controller.onCloseRemote = { remoteCloses += 1 }
                controller.onInput = { input.append($0) }
                let window = try XCTUnwrap(controller.window)
                XCTAssertEqual(controller.windowShouldClose(window), action == .stopViewing)
                // The native close uses the same decision, but this test only requests it above.
                remoteCloses = 0
                try click(controller.contentView)
                XCTAssertTrue(input.isEmpty)
                XCTAssertEqual(localCloses, action == .stopViewing ? 1 : 0)
                XCTAssertEqual(remoteCloses, action == .closeRemote ? 1 : 0)
                // A remote close leaves the view attached until the server ends it (e.g. after Save/Cancel).
                if action == .closeRemote { XCTAssertTrue(window.contentView === controller.contentView) }
            }
        }
    }

    func testWindowsImageOptionCloseRequestsRemoteAndUnreachableFallsBackToLocal() throws {
        let settings = ClientSettings.shared
        let saved = settings.closeButtonAction
        defer { settings.closeButtonAction = saved }
        settings.closeButtonAction = .stopViewing
        for status: WindowStatus? in [nil, .locked, .reconnecting] {
            let controller = RemoteWindowController(started: windowsStream(), hostName: "Test", serverPlatform: .windows)
            defer { controller.close() }
            var remoteCloses = 0
            var localCloses = 0
            controller.onCloseRemote = { remoteCloses += 1 }
            controller.onClose = { localCloses += 1 }
            controller.showStatus(status)
            try click(controller.contentView, modifiers: .option)
            XCTAssertEqual(remoteCloses, status == nil ? 1 : 0)
            XCTAssertEqual(localCloses, status == nil ? 0 : 1)
        }
    }

    /// A game controller's clicks and wheel act where the pointer last was over the picture; the letterbox and a drag
    /// past the edge keep the last point inside, and none before the pointer has been there (the middle then) (G-97).
    func testTheGamepadPointerIsWhereThePointerLastWasOverThePicture() throws {
        let view = RemoteContentView(frame: CGRect(x: 0, y: 0, width: 600, height: 600))
        view.videoAspectSize = CGSize(width: 400, height: 300)
        view.hasTitleBarStrip = false
        XCTAssertNil(view.gamepadPointerPosition())
        view.mouseMoved(with: try mouse(.mouseMoved, in: view, at: CGPoint(x: 100, y: 75)))
        XCTAssertEqual(view.gamepadPointerPosition(), NormalizedPoint(x: 0.25, y: 0.25))
        // The letterbox under the picture (the picture is y 75…525 of the view).
        view.mouseMoved(with: try XCTUnwrap(NSEvent.mouseEvent(
            with: .mouseMoved, location: CGPoint(x: 300, y: 20), modifierFlags: [], timestamp: 0, windowNumber: 0,
            context: nil, eventNumber: 0, clickCount: 0, pressure: 0)))
        XCTAssertEqual(view.gamepadPointerPosition(), NormalizedPoint(x: 0.25, y: 0.25))
        // A click over the picture moves it too.
        view.mouseDown(with: try mouse(.leftMouseDown, in: view, at: CGPoint(x: 300, y: 150)))
        view.mouseUp(with: try mouse(.leftMouseUp, in: view, at: CGPoint(x: 300, y: 150)))
        XCTAssertEqual(view.gamepadPointerPosition(), NormalizedPoint(x: 0.75, y: 0.5))
    }

    func testWindowsCloseHitTestingUsesScaledVideoAndRejectsLetterbox() throws {
        let view = RemoteContentView(frame: CGRect(x: 0, y: 0, width: 600, height: 600))
        view.videoAspectSize = CGSize(width: 400, height: 300)
        view.remoteCloseButtonBounds = closeBounds
        view.hasTitleBarStrip = false
        var closes = 0
        var input: [InputEvent] = []
        view.onRemoteCloseButton = { _ in closes += 1 }
        view.onInput = { input.append($0) }
        try click(view)
        XCTAssertEqual(closes, 1)
        XCTAssertTrue(input.isEmpty)
        try click(view, at: CGPoint(x: 375, y: -10))
        XCTAssertEqual(closes, 1)
        XCTAssertEqual(input.count, 2)
    }

    func testLeavingImageCloseCancelsPermanentlyAndConsumesBothEdges() throws {
        let controller = RemoteWindowController(started: windowsStream(), hostName: "Test", serverPlatform: .windows)
        defer { controller.close() }
        let view = controller.contentView
        var input: [InputEvent] = []
        var closes = 0
        controller.onInput = { input.append($0) }
        controller.onClose = { closes += 1 }
        controller.onCloseRemote = { closes += 1 }
        view.mouseDown(with: try mouse(.leftMouseDown, in: view, at: closePoint))
        view.mouseDragged(with: try mouse(.leftMouseDragged, in: view, at: CGPoint(x: 300, y: 14)))
        view.mouseDragged(with: try mouse(.leftMouseDragged, in: view, at: closePoint))
        view.mouseUp(with: try mouse(.leftMouseUp, in: view, at: closePoint))
        XCTAssertEqual(closes, 0)
        XCTAssertTrue(input.isEmpty)
        // An outside release also cancels even without a preceding drag callback.
        view.mouseDown(with: try mouse(.leftMouseDown, in: view, at: closePoint))
        view.mouseUp(with: try mouse(.leftMouseUp, in: view, at: CGPoint(x: 410, y: 14)))
        XCTAssertEqual(closes, 0)
        XCTAssertTrue(input.isEmpty)
    }

    func testWindowsImageCloseAcceptsRoundingAtTheRightEdge() throws {
        let size = CGSize(width: 802.0 / 1.5, height: 600)
        let close = CGRect(x: 733.0 / 1.5, y: 0, width: 69.0 / 1.5, height: 30)
        XCTAssertGreaterThan(close.maxX, size.width, "The fixture must reproduce the rounding error")
        let view = RemoteContentView(frame: CGRect(x: 0, y: 0, width: 600, height: 700))
        view.videoAspectSize = size
        view.remoteCloseButtonBounds = close
        view.hasTitleBarStrip = false
        var closes = 0
        var input: [InputEvent] = []
        view.onRemoteCloseButton = { _ in closes += 1 }
        view.onInput = { input.append($0) }
        let video = AVMakeRect(aspectRatio: size, insideRect: view.bounds)
        let point = CGPoint(x: video.minX + (size.width - 0.1) / size.width * video.width,
                            y: video.maxY - 15 / size.height * video.height)
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
            let event = try XCTUnwrap(NSEvent.mouseEvent(with: type, location: view.convert(point, to: nil),
                modifierFlags: [], timestamp: 0, windowNumber: 0, context: nil,
                eventNumber: 0, clickCount: 1, pressure: 0))
            if type == .leftMouseDown { view.mouseDown(with: event) } else { view.mouseUp(with: event) }
        }
        XCTAssertEqual(closes, 1)
        XCTAssertTrue(input.isEmpty)
    }

    func testWindowsImageCloseClipsSmallOverflowWithoutTakingClicksOutsideTheVideo() throws {
        let view = RemoteContentView(frame: CGRect(x: 0, y: 0, width: 600, height: 600))
        view.videoAspectSize = CGSize(width: 400, height: 300)
        view.remoteCloseButtonBounds = CGRect(x: 350, y: 280, width: 50.5, height: 20.5)
        view.hasTitleBarStrip = false
        var closes = 0
        var input: [InputEvent] = []
        view.onRemoteCloseButton = { _ in closes += 1 }
        view.onInput = { input.append($0) }
        try click(view, at: CGPoint(x: 399.9, y: 299.9))
        XCTAssertEqual(closes, 1)
        XCTAssertTrue(input.isEmpty)
        try click(view, at: CGPoint(x: 400.1, y: 299.9))
        XCTAssertEqual(closes, 1)
        XCTAssertEqual(input.count, 2)
    }

    func testGeometryRebindAndFocusChangesCancelImageCloseWithoutRemoteMouseUp() throws {
        for reason in ["size", "bounds", "metadata", "identity", "remoteFrame", "rebind", "focus", "status", "canvas", "dpi"] {
            let stream = windowsStream()
            let controller = RemoteWindowController(started: stream, hostName: "Test", serverPlatform: .windows)
            defer { controller.close() }
            let view = controller.contentView
            var input: [InputEvent] = []
            var closes = 0
            controller.onInput = { input.append($0) }
            controller.onClose = { closes += 1 }
            controller.onCloseRemote = { closes += 1 }
            view.mouseDown(with: try mouse(.leftMouseDown, in: view, at: closePoint))
            var changed = stream.window
            switch reason {
            case "size": view.setFrameSize(CGSize(width: 600, height: 450))
            case "bounds": view.setBoundsSize(CGSize(width: 600, height: 450))
            case "metadata":
                changed.closeButtonBounds = nil
                controller.apply(WindowChanged(streamID: 1, window: changed, isMinimized: false))
                controller.apply(WindowChanged(streamID: 1, window: stream.window, isMinimized: false))
            case "identity":
                changed.processID += 1
                controller.apply(WindowChanged(streamID: 1, window: changed, isMinimized: false))
            case "remoteFrame":
                changed.frame.origin.x += 1
                controller.apply(WindowChanged(streamID: 1, window: changed, isMinimized: false))
            case "rebind": controller.rebind(to: stream)
            case "focus": controller.windowDidResignKey(Notification(name: NSWindow.didResignKeyNotification))
            case "status": controller.showStatus(.reconnecting); controller.showStatus(nil)
            case "dpi": controller.windowDidChangeBackingProperties(Notification(name: NSWindow.didChangeBackingPropertiesNotification))
            default: view.videoCanvasSize = CGSize(width: 800, height: 600)
            }
            view.mouseUp(with: try mouse(.leftMouseUp, in: view, at: closePoint))
            XCTAssertEqual(closes, 0, reason)
            XCTAssertTrue(input.isEmpty, reason)
        }
    }

    func testRebindReplacesImageCloseBoundsAndDropsOldRemoteButtonHolds() throws {
        let stream = windowsStream()
        let controller = RemoteWindowController(started: stream, hostName: "Test", serverPlatform: .windows)
        defer { controller.close() }
        let view = controller.contentView
        var input: [InputEvent] = []
        var closes = 0
        controller.onInput = { input.append($0) }
        controller.onClose = { closes += 1 }
        controller.onCloseRemote = { closes += 1 }
        view.rightMouseDown(with: try mouse(.rightMouseDown, in: view, at: closePoint))
        var rebound = stream
        rebound.streamID = 2
        rebound.window.closeButtonBounds = CGRect(x: 300, y: 0, width: 50, height: 28)
        controller.rebind(to: rebound)
        input.removeAll()
        try click(view) // The old bounds must no longer take clicks.
        XCTAssertEqual(input.count, 2)
        XCTAssertEqual(closes, 0)
        input.removeAll()
        try click(view, at: CGPoint(x: 325, y: 14))
        XCTAssertTrue(input.isEmpty)
        XCTAssertEqual(closes, 1)
    }

    func testRemoteDragAndOtherButtonsAreNeverTakenOverByImageClose() throws {
        let controller = RemoteWindowController(started: windowsStream(), hostName: "Test", serverPlatform: .windows)
        defer { controller.close() }
        let view = controller.contentView
        var input: [InputEvent] = []
        controller.onInput = { input.append($0) }
        view.mouseDown(with: try mouse(.leftMouseDown, in: view, at: CGPoint(x: 200, y: 150)))
        view.mouseDragged(with: try mouse(.leftMouseDragged, in: view, at: closePoint))
        view.mouseUp(with: try mouse(.leftMouseUp, in: view, at: closePoint))
        XCTAssertEqual(input.count, 3)
        guard case .mouseDrag(button: .left, position: _, modifiers: _) = input[1] else { return XCTFail("Lost remote drag") }
        input.removeAll()
        view.rightMouseDown(with: try mouse(.rightMouseDown, in: view, at: closePoint))
        try click(view)
        view.rightMouseUp(with: try mouse(.rightMouseUp, in: view, at: closePoint))
        view.mouseMoved(with: try mouse(.mouseMoved, in: view, at: closePoint))
        XCTAssertEqual(input.count, 5)
        guard case .mouseDown(button: .left, position: _, clickCount: _, modifiers: _) = input[1] else { return XCTFail("Stole a chord") }
        guard case .mouseMove = input.last else { return XCTFail("Lost hover") }
    }

    func testLostReleaseOfForwardedLeftPressDoesNotDisableImageClose() throws {
        // A handed-over window drag or a pulled-out file drag takes the release away from the view.
        let settings = ClientSettings.shared
        let saved = settings.closeButtonAction
        defer { settings.closeButtonAction = saved }
        settings.closeButtonAction = .stopViewing
        let controller = RemoteWindowController(started: windowsStream(), hostName: "Test", serverPlatform: .windows)
        defer { controller.close() }
        let view = controller.contentView
        var input: [InputEvent] = []
        var localCloses = 0
        var remoteCloses = 0
        controller.onInput = { input.append($0) }
        controller.onClose = { localCloses += 1 }
        controller.onCloseRemote = { remoteCloses += 1 }
        view.mouseDown(with: try mouse(.leftMouseDown, in: view, at: CGPoint(x: 200, y: 150)))
        XCTAssertEqual(input.count, 1)
        input.removeAll()
        try click(view)
        XCTAssertTrue(input.isEmpty)
        XCTAssertEqual(localCloses, 1)
        XCTAssertEqual(remoteCloses, 0)
    }

    func testMissingOrInvalidImageCloseBoundsKeepRemoteBehaviour() throws {
        let invalid: [CGRect?] = [nil, .zero, CGRect(x: 350, y: 0, width: 60, height: 28),
                                 CGRect(x: 350, y: 0, width: 50.6, height: 28),
                                 CGRect(x: 350, y: 280, width: 50, height: 20.6),
                                 CGRect(x: -1, y: 0, width: 400, height: 28),
                                 CGRect(x: CGFloat.nan, y: 0, width: 50, height: 28)]
        for bounds in invalid {
            var stream = windowsStream()
            stream.window.closeButtonBounds = bounds
            let controller = RemoteWindowController(started: stream, hostName: "Test", serverPlatform: .windows)
            defer { controller.close() }
            var input: [InputEvent] = []
            controller.onInput = { input.append($0) }
            try click(controller.contentView)
            XCTAssertEqual(input.count, 2)
        }
    }

    func testMacDisplayAndChildStreamsDoNotInterceptWindowsImageClose() throws {
        for kind in ["mac", "display", "child"] {
            var stream = windowsStream()
            if kind == "display" { stream.window.displayID = 1 }
            if kind == "child" { stream.parentStreamID = 9 }
            let controller = RemoteWindowController(started: stream, hostName: "Test",
                                                    serverPlatform: kind == "mac" ? .macOS : .windows)
            defer { controller.close() }
            XCTAssertNil(controller.contentView.remoteCloseButtonBounds)
            var input: [InputEvent] = []
            controller.onInput = { input.append($0) }
            try click(controller.contentView)
            XCTAssertEqual(input.count, 2, kind)
        }
    }
}

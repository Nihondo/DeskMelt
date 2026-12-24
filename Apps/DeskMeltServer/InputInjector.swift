import AppKit
@preconcurrency import ApplicationServices
import Carbon
import DMInput
import DMProtocol
import Foundation
import os

/// Replays client input on the server. Keys go to the HID event tap after the target window has been
/// brought to the front: `postToPid` reaches background apps but Kana/Eisu then do not switch the IME (Phase 0 S3).
/// All work runs on a private serial queue so that activation waits never block the connection.
final class InputInjector: @unchecked Sendable {
    /// The window a stream shows, as far as input is concerned.
    struct Target: Sendable {
        var streamID: UInt32
        var windowID: CGWindowID
        var processID: pid_t
        var frameHint: CGRect
        /// Set for a display stream: positions map to this frame and nothing is activated.
        var displayFrame: CGRect? = nil
    }

    private static let logger = Logger(subsystem: "com.dmng.deskmelt.DeskMeltServer", category: "input")
    /// AX lookups are cheap but not free; mouse moves arrive at display rate.
    private static let frameCacheLifetime: TimeInterval = 0.1

    private let queue = DispatchQueue(label: "DeskMelt.input", qos: .userInteractive)
    private let source: CGEventSource?
    /// What `source.keyboardType` was last set to (`CGEventSource.keyboardType` cannot be read back). Only the input queue
    /// touches it after `init`.
    private var keyboardTypeInUse: UInt32
    private var activeWindowID: CGWindowID?
    private var cachedWindow: (id: CGWindowID, element: AXUIElement, frame: CGRect, time: Date)?
    /// The window and its frame when the forwarded left button went down. Positions map to this frame until the
    /// button is released (an app moving its window would otherwise push it further with every drag event), and a
    /// change of its origin means the app is dragging the window.
    private var leftButtonAnchor: (windowID: CGWindowID, element: AXUIElement, frame: CGRect)?
    /// The rest of a left drag that was handed to the client: the button is already up here.
    private var isDiscardingLeftButton = false
    private let onWindowDrag: @Sendable (_ streamID: UInt32) -> Void
    private var scrollTrace = ScrollTrace()
    /// Keys and buttons pressed through this injector and not yet released, for `stop()` and `streamEnded`.
    private var pressed = PressedInputTracker()
    /// The flags of the last event posted: the system's modifier state follows them (G-112). Only the input queue touches it.
    private var lastPostedFlags: UInt64 = 0
    /// When each key went down (on the input queue), to keep a tap from being over before an app has looked at it.
    private var keyDownTimes: [UInt16: TimeInterval] = [:]
    /// A key must be down this long before its release is posted. A tap that is down and up in the same instant (the
    /// iPad's text bar sends Delete that way) was not taken by VS Code (Electron), though Terminal did.
    private static let minimumKeyHold: TimeInterval = 0.02
    /// Set from any thread by `stop()`: input still queued after the client is gone is dropped.
    private let isStopped = OSAllocatedUnfairLock(initialState: false)
    /// 変換, 無変換, カタカナひらがな and 半角/全角 arrive as codes of their own (protocol 25): what a Mac does with them.
    /// Only the input queue touches it.
    private var inputMethodKeys: InputMethodKeyResolver

    /// - Parameters:
    ///   - keyboardType: The client's `LMGetKbdType()`, so that key codes produce the client's layout.
    ///   - onWindowDrag: Called on the input queue when a forwarded drag started moving a window and was handed
    ///     over to the client.
    ///   - isInputMethodOn: Whether Japanese input is on now, for 半角/全角 (nil when it cannot be read). Called on the
    ///     input queue.
    init(keyboardType: UInt32?, onWindowDrag: @escaping @Sendable (_ streamID: UInt32) -> Void,
         isInputMethodOn: @escaping @Sendable () -> Bool? = { InputSourceReader.isInputMethodOn() }) {
        source = CGEventSource(stateID: .hidSystemState)
        let initialKeyboardType = keyboardType ?? UInt32(LMGetKbdType())
        source?.keyboardType = initialKeyboardType
        keyboardTypeInUse = initialKeyboardType
        self.onWindowDrag = onWindowDrag
        inputMethodKeys = InputMethodKeyResolver(isInputMethodOn: isInputMethodOn)
    }

    /// `LMGetKbdType()` values of the layouts a client may ask for: ANSI, ISO and JIS.
    private static let validKeyboardTypes: ClosedRange<UInt32> = 40...42

    /// The client found out its keyboard's layout after `hello` (protocol 26): the keys queued after this are typed with it.
    /// Values other than ANSI, ISO and JIS are ignored; the same value again does nothing.
    func setKeyboardType(_ keyboardType: UInt32) {
        guard Self.validKeyboardTypes.contains(keyboardType) else {
            Self.logger.notice("ignored keyboard type \(keyboardType)")
            return
        }
        queue.async { [self] in
            guard keyboardTypeInUse != keyboardType else { return }
            keyboardTypeInUse = keyboardType
            source?.keyboardType = keyboardType
            Self.logger.notice("keyboard type \(keyboardType)")
        }
    }

    /// The keyboard type the keys are typed with now, as the events carry it (waits for the input queue): for tests.
    /// `CGEventSource.keyboardType` is not read back: it answers 48 whatever was set (measured on macOS 27), while the events
    /// made by the source do carry the value.
    var keyboardType: Int64? {
        queue.sync {
            source.flatMap { CGEvent(keyboardEventSource: $0, virtualKey: 0, keyDown: true) }?
                .getIntegerValueField(.keyboardEventKeyboardType)
        }
    }

    func focus(_ target: Target) {
        queue.async { [self] in activateIfNeeded(target, force: true) }
    }

    /// Drops files on the window at `position`: brings it to the front, then drags the files there with the pointer
    /// (`DropSource`). The input queued after this waits for the drop. `completion` gets whether an app took the drop;
    /// false means the caller keeps the files (saves them).
    func drop(files: [URL], at position: NormalizedPoint, for target: Target, completion: @escaping @Sendable (Bool) -> Void) {
        queue.async { [self] in
            activateIfNeeded(target, force: true)
            // The activated app needs a moment before it takes a drop.
            Thread.sleep(forTimeInterval: 0.15)
            guard let point = globalPoint(position, for: target) else { return completion(false) }
            let finished = DispatchSemaphore(value: 0)
            let result = DropResult()
            Task { @MainActor in
                DropSource.shared.drop(files: files, at: point) { didDrop in
                    result.value = didDrop
                    finished.signal()
                }
            }
            if finished.wait(timeout: .now() + 12) == .timedOut { Self.logger.error("drop did not finish") }
            // The pointer is where the drop ended; the next mouse move comes with its own position.
            activeWindowID = target.windowID
            completion(result.value)
        }
    }

    /// A client's pointer left the video during a forwarded drag: puts the drag catcher under the pointer and reports the
    /// files the drag carries (`DragCatcher`). The drag keeps being forwarded meanwhile.
    func probeDragOut(position: NormalizedPoint, for target: Target, completion: @escaping @Sendable ([URL]?) -> Void) {
        queue.async { [self] in
            guard target.displayFrame == nil, let point = globalPoint(position, for: target) else { return completion(nil) }
            Task { @MainActor in DragCatcher.shared.begin(at: point, completion: completion) }
        }
    }

    /// Runs work after the input queued so far, e.g. reading menus once a window has been brought to the front.
    func run(_ work: @escaping @Sendable () -> Void) {
        queue.async(execute: work)
    }

    /// Brings a window stream's target window to the front (if needed) on the input queue before running `work`.
    func activateAndRun(for target: Target, _ work: @escaping @Sendable () -> Void) {
        queue.async { [self] in
            guard !isStopped.withLock({ $0 }) else { return }
            activateIfNeeded(target, force: true)
            work()
        }
    }

    /// `beforePosting` runs on the input queue once the window is in front, just before a press, a key or text is posted;
    /// not when the event is dropped (no point for a click, a key that is not sent). The operation ledger records there
    /// (G-99).
    func handle(_ event: InputEvent, for target: Target, beforePosting: (@Sendable () -> Void)? = nil) {
        let enqueued = ProcessInfo.processInfo.systemUptime
        queue.async { [self] in
            guard !isStopped.withLock({ $0 }) else { return }
            inject(event, for: target, enqueued: enqueued, beforePosting: beforePosting)
        }
    }

    /// The client is gone: lets go of the keys and buttons it holds down (their releases are never coming) and drops
    /// the input still queued. Each client has its own injector, so another client's input is not touched.
    func stop() {
        isStopped.withLock { $0 = true }
        queue.async { [self] in releasePressed(streamID: nil) }
    }

    /// The release of a key that was pressed through this injector, for a stream that has ended meanwhile (the client
    /// lets go of what it holds when its window closes, after the server has dropped the stream). Since `streamEnded`
    /// releases everything, such a release usually finds nothing held; it still covers a stream whose end has not been
    /// processed yet. Anything else for a stream that is gone is ignored.
    func handleReleaseWithoutStream(_ event: InputEvent) {
        queue.async { [self] in
            guard !isStopped.withLock({ $0 }) else { return }
            switch event {
            case .key(let keyCode, false, _, let modifiers):
                // A key that was pressed as 変換 is held as かな: the release comes under the same name (and 半角/全角,
                // a tap, holds nothing).
                releaseHeldKey(InputMethodKeyResolver.mappedKeyCode(keyCode) ?? keyCode, modifiers: modifiers)
            case .flagsChanged(let keyCode, let modifiers)
                where ModifierKey.mask(forKeyCode: keyCode) != nil && !ModifierKey.isDown(keyCode: keyCode, modifiers: modifiers):
                releaseHeldKey(keyCode, modifiers: modifiers)
            default:
                break
            }
        }
    }

    private func releaseHeldKey(_ keyCode: UInt16, modifiers: UInt64) {
        guard pressed.isKeyDown(keyCode) else { return }
        pressed.keyUp(keyCode)
        postKey(keyCode, isDown: false, isRepeat: false, modifiers: modifiers)
        letGoOfFlagOnlyModifiers()
    }

    /// Lets go of the modifiers the last event carried only as flags (no `flagsChanged` holds them), after a release
    /// or a scroll: the system's modifier state is the flags of the last event posted, so a ⌘ sent that way otherwise
    /// stays held, also after the client went away (G-112, `FlagOnlyModifiers`).
    private func letGoOfFlagOnlyModifiers() {
        let releases = FlagOnlyModifiers.releases(posted: lastPostedFlags, held: pressed.heldModifierFlags)
        guard !releases.isEmpty else { return }
        for release in releases {
            postKey(release.keyCode, isDown: false, isRepeat: false, modifiers: release.modifiers)
        }
        Self.logger.debug("let go of \(releases.count) modifier(s) that came only as flags")
    }

    /// A stream ended: lets go of every key and button this client holds, as the Windows server does (decided
    /// 2026-11-30, `docs/plan/cross-impl-parity-20261130.md` D6). A key left down when its window closed (⌘ of ⌘W) is
    /// a stuck key otherwise; a release that arrives later finds nothing held and is dropped (`releaseHeldKey`).
    func streamEnded(_ streamID: UInt32) {
        queue.async { [self] in releasePressed(streamID: nil) }
    }

    private func releasePressed(streamID: UInt32?) {
        let release = pressed.takeReleases(streamID: streamID)
        for (button, point) in release.buttons {
            postMouse(Self.upType(button), at: point, button: Self.cgButton(button), clickCount: 1, modifiers: 0)
            if button == .left {
                leftButtonAnchor = nil
                isDiscardingLeftButton = false
            }
        }
        for keyCode in release.keyCodes { postKey(keyCode, isDown: false, isRepeat: false, modifiers: 0) }
        if !release.buttons.isEmpty || !release.keyCodes.isEmpty {
            Self.logger.info("released \(release.buttons.count) button(s) and \(release.keyCodes.count) key(s) held by the client")
        }
        letGoOfFlagOnlyModifiers()
    }

    /// Types a password into the lock screen: wakes the display, shows the password field with Shift, then types the
    /// characters as Unicode key events (independent of the keyboard layout) and Return. Nothing is activated.
    func unlock(password: String) {
        queue.async { [self] in
            SleepPreventer.declareUserActivity()
            Thread.sleep(forTimeInterval: 1)
            postKey(UInt16(kVK_Shift), isDown: true, isRepeat: false, modifiers: 0)
            postKey(UInt16(kVK_Shift), isDown: false, isRepeat: false, modifiers: 0)
            Thread.sleep(forTimeInterval: 0.5)
            // The lock can lift while the password is typed: see UnlockTyping (G-48).
            let outcome = UnlockTyping.run(
                password: password,
                isLocked: { SessionMonitor.current(includesSystemDialog: false).isScreenLocked },
                typeCharacter: { typeUnicode($0, maximumUnits: 1, pause: 0.02) },
                pressReturn: {
                    postKey(UInt16(kVK_Return), isDown: true, isRepeat: false, modifiers: 0)
                    postKey(UInt16(kVK_Return), isDown: false, isRepeat: false, modifiers: 0)
                })
            if case .stoppedUnlocked(let typedCount) = outcome {
                Self.logger.notice("the screen unlocked while typing the password (after \(typedCount) character(s)): stopped without Return")
            }
            activeWindowID = nil
        }
    }

    private func inject(_ event: InputEvent, for target: Target, enqueued: TimeInterval, beforePosting: (@Sendable () -> Void)?) {
        switch event {
        case .mouseMove(let position, let modifiers):
            guard let point = globalPoint(position, for: target) else { return }
            postMouse(.mouseMoved, at: point, button: .left, clickCount: 0, modifiers: modifiers)
        case .mouseDown(let button, let position, let clickCount, let modifiers):
            activateIfNeeded(target)
            bringOnScreenIfOff(position, for: target)
            if button == .left { anchorLeftButton(target) }
            guard let point = globalPoint(position, for: target) else {
                Self.logger.info("mouse down \(String(describing: button), privacy: .public) on stream \(target.streamID): no point (window gone?)")
                return
            }
            Self.logger.info("mouse down \(String(describing: button), privacy: .public) x\(clickCount) at (\(Int(point.x)),\(Int(point.y))) from (\(position.x, format: .fixed(precision: 3)),\(position.y, format: .fixed(precision: 3))) on stream \(target.streamID)")
            beforePosting?()
            postMouse(Self.downType(button), at: point, button: Self.cgButton(button), clickCount: clickCount, modifiers: modifiers)
            pressed.buttonDown(button, streamID: target.streamID, at: point)
        case .mouseUp(let button, let position, let clickCount, let modifiers):
            // A release ends what a mouse key of the key palette pressed with ⌘ (G-112).
            defer { letGoOfFlagOnlyModifiers() }
            if button == .left, isDiscardingLeftButton {
                isDiscardingLeftButton = false
                Self.logger.info("mouse up left dropped (the press began a window drag handed to the system)")
                return
            }
            pressed.buttonUp(button)
            let point = globalPoint(position, for: target)
            if button == .left { leftButtonAnchor = nil }
            guard let point else {
                Self.logger.info("mouse up \(String(describing: button), privacy: .public) on stream \(target.streamID): no point (window gone?)")
                return
            }
            Self.logger.info("mouse up \(String(describing: button), privacy: .public) x\(clickCount) at (\(Int(point.x)),\(Int(point.y))) on stream \(target.streamID)")
            postMouse(Self.upType(button), at: point, button: Self.cgButton(button), clickCount: clickCount, modifiers: modifiers)
        case .mouseDrag(let button, let position, let modifiers):
            if button == .left, isDiscardingLeftButton || handOverWindowDragIfMoved(target) { return }
            guard let point = globalPoint(position, for: target) else { return }
            pressed.buttonMoved(button, to: point)
            postMouse(Self.dragType(button), at: point, button: Self.cgButton(button), clickCount: 1, modifiers: modifiers)
        case .scroll(let scroll):
            let started = ProcessInfo.processInfo.systemUptime
            guard let point = globalPoint(scroll.position, for: target) else { return }
            postScroll(scroll, at: point)
            letGoOfFlagOnlyModifiers()
            scrollTrace.record(scroll, enqueued: enqueued, started: started,
                               finished: ProcessInfo.processInfo.systemUptime, logger: Self.logger)
        case .key(let reportedKeyCode, let isDown, let reportedRepeat, let modifiers):
            // 半角/全角 reads the input method, and an app or a document may have its own: bring the window to the front first.
            if isDown, !reportedRepeat, reportedKeyCode == JISKeyCode.inputMethodToggle { activateIfNeeded(target) }
            let keyCode: UInt16
            switch inputMethodKeys.resolve(reportedKeyCode, isDown: isDown, isRepeat: reportedRepeat) {
            case .drop:
                return
            case .tap(let tapped):
                beforePosting?()
                tapKey(tapped, modifiers: modifiers)
                letGoOfFlagOnlyModifiers()
                return
            case .key(let mapped):
                keyCode = mapped
            case .passthrough:
                keyCode = reportedKeyCode
            }
            // A repeat is only a repeat while the key is held. macOS hands a posted repeat to the app that got the key's
            // last real press, so a "repeat" of a key that is not down here went to the app that was in front long before
            // (2026-11-17: a client Mac whose system kept its arrow keys down sent every press as a repeat, and ↑↓ reached
            // TextEdit while CotEditor was in front). Such a key is pressed afresh.
            let isRepeat = reportedRepeat && pressed.isKeyDown(keyCode)
            if isDown, reportedRepeat, !isRepeat {
                Self.logger.notice("a key came as a repeat while not held: pressed afresh")
            }
            if isDown { activateIfNeeded(target) }
            beforePosting?()
            if isDown { pressed.keyDown(keyCode) } else { pressed.keyUp(keyCode) }
            if isDown { keyDownTimes[keyCode] = ProcessInfo.processInfo.systemUptime } else { holdKeyLongEnough(keyCode) }
            postKey(keyCode, isDown: isDown, isRepeat: isRepeat, modifiers: modifiers)
            if !isDown { letGoOfFlagOnlyModifiers() }
        case .flagsChanged(let keyCode, let modifiers):
            // A change must name a modifier key: posting one of key code 0 typed a release of `a` (G-88). The Windows server
            // ignores such a change too (`keymap::Translator::flags_changed`).
            guard ModifierKey.mask(forKeyCode: keyCode) != nil else {
                Self.logger.notice("ignored a modifier change of key \(keyCode), which is no modifier key, on stream \(target.streamID)")
                return
            }
            let isDown = ModifierKey.isDown(keyCode: keyCode, modifiers: modifiers)
            // Caps lock is a toggle, not a key that is held.
            if keyCode != 0x39 { if isDown { pressed.keyDown(keyCode) } else { pressed.keyUp(keyCode) } }
            postKey(keyCode, isDown: isDown, isRepeat: false, modifiers: modifiers)
        case .text(let text):
            activateIfNeeded(target)
            beforePosting?()
            typeUnicode(text, maximumUnits: UnicodeTyping.maximumUnitsPerEvent, pause: 0.005)
        }
    }

    /// Presses and releases a key at once (半角/全角 sends かな or 英数 this way). The key is not tracked in `pressed`: it is
    /// up again before anything else can run on the input queue, so nothing is left to release when a window closes
    /// or the client goes away.
    private func tapKey(_ keyCode: UInt16, modifiers: UInt64) {
        postKey(keyCode, isDown: true, isRepeat: false, modifiers: modifiers)
        Thread.sleep(forTimeInterval: Self.minimumKeyHold)
        postKey(keyCode, isDown: false, isRepeat: false, modifiers: modifiers)
    }

    /// Waits out what is left of `minimumKeyHold` since the key went down; keys held by a person are never delayed.
    private func holdKeyLongEnough(_ keyCode: UInt16) {
        guard let down = keyDownTimes.removeValue(forKey: keyCode) else { return }
        let remaining = Self.minimumKeyHold - (ProcessInfo.processInfo.systemUptime - down)
        if remaining > 0 { Thread.sleep(forTimeInterval: remaining) }
    }

    /// Types text as Unicode key events, independent of the keyboard layout. One key press per piece of at most
    /// `maximumUnits` UTF-16 units (whole characters).
    private func typeUnicode(_ text: String, maximumUnits: Int, pause: TimeInterval) {
        for chunk in UnicodeTyping.chunks(of: text, maximumUnits: maximumUnits) {
            let units = Array(chunk.utf16)
            for isDown in [true, false] {
                guard let event = CGEvent(keyboardEventSource: source, virtualKey: 0, keyDown: isDown) else { continue }
                event.keyboardSetUnicodeString(stringLength: units.count, unicodeString: units)
                SyntheticTextEvent.mark(event)
                event.post(tap: .cghidEventTap)
            }
            Thread.sleep(forTimeInterval: pause)
        }
    }

    /// Activates only when the input target changes or another app took the front, not for every event.
    private func activateIfNeeded(_ target: Target, force: Bool = false) {
        guard target.displayFrame == nil else {
            // Input lands on whatever is under the pointer; the next window target is activated again.
            activeWindowID = nil
            return
        }
        let frontmost = NSWorkspace.shared.frontmostApplication?.processIdentifier
        guard force || activeWindowID != target.windowID || frontmost != target.processID,
              let window = window(for: target)?.element else { return }
        let started = Date()
        AXWindowController.activate(processID: target.processID, window: window)
        activeWindowID = target.windowID
        Self.logger.debug("activated window \(target.windowID) in \(Int(Date().timeIntervalSince(started) * 1000)) ms")
    }

    private func anchorLeftButton(_ target: Target) {
        isDiscardingLeftButton = false
        guard target.displayFrame == nil else {
            leftButtonAnchor = nil
            return
        }
        // The cached frame may be up to `frameCacheLifetime` old.
        leftButtonAnchor = window(for: target, isFresh: true).map { (target.windowID, $0.element, $0.frame) }
    }

    /// When the app moved the window under the forwarded left button (a draggable area of its own, such as Chrome's
    /// tab strip), releases the button, puts the window back and lets the client move its own window instead.
    private func handOverWindowDragIfMoved(_ target: Target) -> Bool {
        guard let anchor = leftButtonAnchor, anchor.windowID == target.windowID,
              let frame = AXWindowController.frame(of: anchor.element),
              WindowDragDetector.isWindowMove(from: anchor.frame, to: frame) else { return false }
        let cursor = CGEvent(source: nil)?.location ?? CoordinateMapper.globalPoint(NormalizedPoint(x: 0.5, y: 0), in: frame)
        postMouse(.leftMouseUp, at: cursor, button: .left, clickCount: 1, modifiers: 0)
        pressed.buttonUp(.left)
        // Let the app finish its drag before the window is moved back.
        usleep(20_000)
        AXWindowController.setPosition(anchor.frame.origin, of: anchor.element)
        leftButtonAnchor = nil
        cachedWindow = nil
        isDiscardingLeftButton = true
        Self.logger.debug("window \(target.windowID) dragged by its app; handed over to the client")
        onWindowDrag(target.streamID)
        return true
    }

    /// A press on the part of a window past the screen's edge reaches nothing (macOS delivers no click there, M-24): the
    /// window is moved onto the screen first, and the press then lands on the same spot of the window.
    private func bringOnScreenIfOff(_ position: NormalizedPoint, for target: Target) {
        // The frame is read now: one cached by a move up to 100 ms ago can put the press on the screen when the window has
        // moved past its edge since, and the press itself then uses the new frame (review 2b84075..88e8c73, Codex R8).
        guard target.displayFrame == nil, let element = window(for: target, isFresh: true)?.element,
              let point = globalPoint(position, for: target), !Self.isOnADisplay(point) else { return }
        let done = DispatchSemaphore(value: 0)
        let moved = DropResult()
        Task { @MainActor in
            moved.value = WindowTracker.bringOnScreen(element)
            done.signal()
        }
        if done.wait(timeout: .now() + 2) == .timedOut {
            Self.logger.error("moving window \(target.windowID) onto the screen did not finish")
            return
        }
        guard moved.value else { return }
        // The app takes the new position before the press is mapped onto the window's frame again.
        Thread.sleep(forTimeInterval: 0.15)
        _ = window(for: target, isFresh: true)
        Self.logger.info("window \(target.windowID) was moved onto the screen for a press at (\(Int(point.x)),\(Int(point.y)))")
    }

    private static func isOnADisplay(_ point: CGPoint) -> Bool {
        var count: UInt32 = 0
        return CGGetDisplaysWithPoint(point, 0, nil, &count) == .success && count > 0
    }

    private func window(for target: Target, isFresh: Bool = false) -> (element: AXUIElement, frame: CGRect)? {
        if !isFresh, let cached = cachedWindow, cached.id == target.windowID,
           Date().timeIntervalSince(cached.time) < Self.frameCacheLifetime {
            return (cached.element, cached.frame)
        }
        let element = cachedWindow?.id == target.windowID ? cachedWindow?.element
            : AXWindowController.element(windowID: target.windowID, processID: target.processID, frameHint: target.frameHint)
        guard let element, let frame = AXWindowController.frame(of: element) else {
            Self.logger.error("window \(target.windowID) not found through Accessibility (permission granted: \(AXWindowController.isTrusted))")
            cachedWindow = nil
            return nil
        }
        cachedWindow = (target.windowID, element, frame, Date())
        return (element, frame)
    }

    private func globalPoint(_ position: NormalizedPoint, for target: Target) -> CGPoint? {
        if let displayFrame = target.displayFrame {
            return CoordinateMapper.globalPoint(position, in: displayFrame)
        }
        if let anchor = leftButtonAnchor, anchor.windowID == target.windowID {
            return CoordinateMapper.globalPoint(position, in: anchor.frame)
        }
        return window(for: target).map { CoordinateMapper.globalPoint(position, in: $0.frame) }
    }

    private func postMouse(_ type: CGEventType, at point: CGPoint, button: CGMouseButton, clickCount: Int, modifiers: UInt64) {
        guard let event = CGEvent(mouseEventSource: source, mouseType: type, mouseCursorPosition: point, mouseButton: button) else { return }
        event.setIntegerValueField(.mouseEventClickState, value: Int64(max(clickCount, 1)))
        event.flags = CGEventFlags(rawValue: modifiers)
        event.post(tap: .cghidEventTap)
        lastPostedFlags = modifiers
    }

    private func postScroll(_ scroll: Scroll, at point: CGPoint) {
        guard let event = CGEvent(scrollWheelEvent2Source: source, units: scroll.isContinuous ? .pixel : .line,
                                  wheelCount: 2, wheel1: scroll.deltaY, wheel2: scroll.deltaX, wheel3: 0) else { return }
        event.location = point
        event.flags = CGEventFlags(rawValue: scroll.modifiers)
        event.setIntegerValueField(.scrollWheelEventIsContinuous, value: scroll.isContinuous ? 1 : 0)
        event.setIntegerValueField(.scrollWheelEventScrollPhase, value: scroll.scrollPhase)
        event.setIntegerValueField(.scrollWheelEventMomentumPhase, value: scroll.momentumPhase)
        event.post(tap: .cghidEventTap)
        lastPostedFlags = scroll.modifiers
    }

    private func postKey(_ keyCode: UInt16, isDown: Bool, isRepeat: Bool, modifiers: UInt64) {
        guard let event = CGEvent(keyboardEventSource: source, virtualKey: keyCode, keyDown: isDown) else { return }
        event.flags = CGEventFlags(rawValue: modifiers)
        if isRepeat { event.setIntegerValueField(.keyboardEventAutorepeat, value: 1) }
        event.post(tap: .cghidEventTap)
        lastPostedFlags = modifiers
    }

    private static func cgButton(_ button: MouseButton) -> CGMouseButton {
        switch button {
        case .left: .left
        case .right: .right
        case .other: .center
        }
    }

    private static func downType(_ button: MouseButton) -> CGEventType {
        switch button {
        case .left: .leftMouseDown
        case .right: .rightMouseDown
        case .other: .otherMouseDown
        }
    }

    private static func upType(_ button: MouseButton) -> CGEventType {
        switch button {
        case .left: .leftMouseUp
        case .right: .rightMouseUp
        case .other: .otherMouseUp
        }
    }

    private static func dragType(_ button: MouseButton) -> CGEventType {
        switch button {
        case .left: .leftMouseDragged
        case .right: .rightMouseDragged
        case .other: .otherMouseDragged
        }
    }
}

/// One debug line per scroll gesture: how evenly the events arrived and how long they waited and took here, to tell
/// stutter at the server from stutter on the way.
private struct ScrollTrace {
    private var count = 0
    private var last: TimeInterval?
    private var maxGap: TimeInterval = 0
    private var maxWait: TimeInterval = 0
    private var maxWork: TimeInterval = 0

    mutating func record(_ scroll: Scroll, enqueued: TimeInterval, started: TimeInterval, finished: TimeInterval,
                         logger: Logger) {
        if let last { maxGap = max(maxGap, started - last) }
        last = started
        count += 1
        maxWait = max(maxWait, started - enqueued)
        maxWork = max(maxWork, finished - started)
        guard scroll.scrollPhase == 4 || scroll.momentumPhase == 3 else { return }
        let (events, gap, wait, work) = (count, Int(maxGap * 1000), Int(maxWait * 1000), Int(maxWork * 1000))
        logger.debug("scroll: \(events) events, max gap \(gap) ms, max queue wait \(wait) ms, max work \(work) ms")
        self = ScrollTrace()
    }
}

/// The outcome of a drop, written on the main actor and read on the input queue after a semaphore.
private final class DropResult: @unchecked Sendable {
    var value = false
}

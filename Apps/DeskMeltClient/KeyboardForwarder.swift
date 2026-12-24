import AppKit
import DMClient
import DMInput
import os

/// Captures keys with CGEventTaps while a remote window is key (Phase 0 S4): views and local monitors receive
/// Kana/Eisu only after the local IME has handled them, which also switches the local input source.
///
/// Two taps share the work (G-21):
/// - The process tap (`CGEvent.tapCreateForPid`) sees what is delivered to DeskMelt, which leaves out the shortcuts the
///   system and other apps took (⌘Tab, Spotlight, Mission Control, screenshots, their hot keys; the user's changes in
///   System Settings apply by themselves). Everything it sees is sent, except ⌃⌥⌘ combinations (DeskMelt's own
///   shortcuts, `KeyForwardingPolicy.isReserved`), which reach DeskMelt's menu.
/// - The tap ahead of the system (the session tap) takes the plain keys that no shortcut can use (typing, Kana, Eisu:
///   `KeyForwardingPolicy.isPlain`), as before the process tap — Kana and Eisu stopped switching the remote input
///   source when they went through the system first (2026-10-31) — the shortcuts the user chose to send
///   (`ClientSettings.windowShortcutsSentToRemote` / `displayShortcutsSentToRemote`), and the repeats and releases
///   of keys already sent. Combinations and function keys are left to the process tap.
/// Modifier changes are sent and still reach the local system.
@MainActor
final class KeyboardForwarder {
    typealias Sink = (InputEvent) -> Void

    static let shared = KeyboardForwarder()

    private static let logger = Logger(subsystem: "com.dmng.deskmelt", category: "keys")

    /// Passed to the tap callbacks to tell the taps apart.
    private enum TapKind: Int {
        case process = 1
        case ahead = 2
    }

    /// DEBUG `-DMKeyTap session`: the single session tap with a fixed list of local keys, as before G-21, to compare.
    private static let usesSessionTapOnly: Bool = {
        #if DEBUG
        UserDefaults.standard.string(forKey: "DMKeyTap") == "session"
        #else
        false
        #endif
    }()

    private var processTap: CFMachPort?
    private var aheadTap: CFMachPort?
    private var owner: ObjectIdentifier?
    private var sink: Sink?
    private var isDisplay = false
    /// The keys sent as pressed and the tap that took each press: its release is taken by the same tap. A key the
    /// process tap took passed the tap ahead of the system on its way down, so the system's own key state counts it as
    /// down; its release must pass that tap too, or the system keeps the key down and marks every later press of it as a
    /// repeat (2026-11-17: the arrow keys were down in `combinedSessionState` on the client Mac; the server's Mac handed
    /// those "repeats" to the app that had the key's last real press, so ↑↓ reached TextEdit while CotEditor was in front).
    private var pressedKeys: [UInt16: TapKind] = [:]
    /// Where each press in `pressedKeys` came from, for the line `releaseHeldKeys` logs (G-88: a key-up of key code 0 with
    /// no press the server typed went to the remote Mac on ⌘Tab). Read only for keys in `pressedKeys`; no key codes are
    /// logged, since they could be put back together into what was typed.
    private var pressOrigins: [UInt16: PressOrigin] = [:]
    private struct PressOrigin {
        let tap: TapKind
        let sourcePID: Int64
        let keyboardType: Int64
        let flags: UInt64
        let isRepeat: Bool
        let time: TimeInterval
    }
    /// The modifier keys sent as pressed, by key code (`releaseHeldKeys` releases each one as itself).
    private var heldModifierKeys = HeldModifierKeys()

    /// While true, keys are neither forwarded nor swallowed: they reach this app. A local drag of files pulled out of
    /// a remote window needs Escape for itself (otherwise the key went to the remote Mac and the drag went on here).
    var isPaused = false

    /// Whether the key window's local input method takes this key (`RemoteContentView.takesKeyForLocalInput`): the key
    /// then reaches the app instead of being sent, so that Kana, Eisu and typing work on this Mac. Nil when the mode is off.
    var localInputTakes: ((_ keyCode: UInt16, _ modifiers: UInt64) -> Bool)?

    /// The user's key remapping rules for the server's platform (G-64, `DMInput/KeyRemap.swift`), read at each key press.
    private var remapRules: () -> [KeyRemapRule] = { [] }
    private var remapper = KeyRemapper()

    /// Whether keys are currently captured by the taps. When false, views forward keys themselves as a fallback.
    var isCapturing: Bool { aheadTap != nil && sink != nil }

    /// Starts forwarding keys to `sink`. Returns false when the taps cannot be created (no Accessibility permission).
    /// - Parameter isDisplay: Whether the key window shows a whole display, which has its own shortcut settings.
    @discardableResult
    func attach(owner: AnyObject, isDisplay: Bool, remapRules: @escaping () -> [KeyRemapRule] = { [] }, sink: @escaping Sink) -> Bool {
        releaseHeldKeys()
        self.owner = ObjectIdentifier(owner)
        self.sink = sink
        self.isDisplay = isDisplay
        self.remapRules = remapRules
        return installTapsIfNeeded()
    }

    /// Stops forwarding if `owner` is still the one attached, releasing keys that are down on the server.
    func detach(owner: AnyObject) {
        guard self.owner == ObjectIdentifier(owner) else { return }
        releaseHeldKeys()
        self.owner = nil
        sink = nil
        localInputTakes = nil
    }

    private func installTapsIfNeeded() -> Bool {
        if aheadTap != nil { return true }
        let keys = (1 << CGEventType.keyDown.rawValue) | (1 << CGEventType.keyUp.rawValue)
        let flags = 1 << CGEventType.flagsChanged.rawValue
        let isSessionOnly = Self.usesSessionTapOnly
        guard let ahead = Self.makeTap(kind: .ahead, mask: isSessionOnly ? keys | flags : keys) else {
            Self.logger.error("The tap ahead of the system could not be created; keys go through the views (Accessibility not allowed for this build?)")
            return false
        }
        var process: CFMachPort?
        if !isSessionOnly {
            guard let created = Self.makeTap(kind: .process, mask: keys | flags) else {
                Self.logger.error("The tap for DeskMelt's own process could not be created; keys go through the views (Accessibility not allowed for this build?)")
                CFMachPortInvalidate(ahead)
                return false
            }
            process = created
        }
        for tap in [ahead, process].compactMap({ $0 }) {
            CFRunLoopAddSource(CFRunLoopGetMain(), CFMachPortCreateRunLoopSource(nil, tap, 0), .commonModes)
            CGEvent.tapEnable(tap: tap, enable: true)
        }
        aheadTap = ahead
        processTap = process
        return true
    }

    private static func makeTap(kind: TapKind, mask: Int) -> CFMachPort? {
        let callback: CGEventTapCallBack = { _, type, event, info in
            // The taps' run loop sources are on the main run loop.
            let kind = TapKind(rawValue: Int(bitPattern: info)) ?? .ahead
            let swallow = MainActor.assumeIsolated { KeyboardForwarder.shared.handle(type, event, by: kind) }
            return swallow ? nil : Unmanaged.passUnretained(event)
        }
        let info = UnsafeMutableRawPointer(bitPattern: kind.rawValue)
        switch kind {
        case .ahead:
            return CGEvent.tapCreate(tap: .cgSessionEventTap, place: .headInsertEventTap, options: .defaultTap,
                                     eventsOfInterest: CGEventMask(mask), callback: callback, userInfo: info)
        case .process:
            return CGEvent.tapCreateForPid(pid: getpid(), place: .headInsertEventTap, options: .defaultTap,
                                           eventsOfInterest: CGEventMask(mask), callback: callback, userInfo: info)
        }
    }

    /// - Returns: true when the event is consumed and must not reach the local system.
    private func handle(_ type: CGEventType, _ event: CGEvent, by kind: TapKind) -> Bool {
        switch type {
        case .tapDisabledByTimeout, .tapDisabledByUserInput:
            Self.logger.debug("\(String(describing: kind)) tap was disabled (\(type.rawValue))")
            if let tap = kind == .ahead ? aheadTap : processTap { CGEvent.tapEnable(tap: tap, enable: true) }
            return false
        case .keyDown, .keyUp, .flagsChanged:
            break
        default:
            return false
        }
        guard let sink, !isPaused else {
            if type == .keyUp {
                forgetPress(UInt16(event.getIntegerValueField(.keyboardEventKeycode)))
            }
            return false
        }
        if type != .flagsChanged, let text = SyntheticTextEvent.text(in: event) {
            // Text typed by a server on this Mac (it has no real key code): send the text, not an `a`. The key-up
            // half carries no text of its own and is swallowed with it.
            if type == .keyDown, !text.isEmpty { sink(.text(text)) }
            return true
        }
        let keyCode = UInt16(event.getIntegerValueField(.keyboardEventKeycode))
        let modifiers = event.flags.rawValue
        if Self.usesSessionTapOnly {
            return handleOnSessionTap(type, event, keyCode: keyCode, modifiers: modifiers, sink: sink)
        }
        let isDown = type == .keyDown
        let isRepeat = event.getIntegerValueField(.keyboardEventAutorepeat) != 0

        if type == .flagsChanged {
            // Only the process tap sends them, so that they are not sent twice.
            guard kind == .process else { return false }
            heldModifierKeys.flagsChanged(keyCode: keyCode, modifiers: modifiers)
            // The Globe key stays on this Mac (G-63), and a change that names no modifier key is not sent (G-88).
            if KeyForwardingPolicy.sendsModifierChange(keyCode: keyCode) {
                sink(.flagsChanged(keyCode: keyCode, modifiers: modifiers))
            } else {
                logUnsentModifierChange(keyCode: keyCode, modifiers: modifiers)
            }
            // Also let it through: ⌘Tab's switcher, for example, closes when ⌘ is released locally.
            return false
        }
        // Key remapping: the tap ahead of the system sees every key first, so a key with a rule is sent as its target here and
        // goes no further (the process tap never sees it).
        if kind == .ahead, let events = remapped(keyCode: keyCode, isDown: isDown,
                                                  isRepeat: event.getIntegerValueField(.keyboardEventAutorepeat) != 0, modifiers: modifiers) {
            events.forEach(sink)
            // The release of a key the process tap took on its way down must pass this tap, or the system keeps the key down
            // (see `pressedKeys`): the remapper has dealt with it, so the process tap finds no press of it and leaves it alone.
            if !isDown, forgetPress(keyCode) == .process { return false }
            return true
        }
        if !isDown {
            // A release goes with its press: a key that was not sent (pressed before this window was key, or
            // left to the system) is released locally too, and a key is released through the tap that took its press.
            guard let taker = pressedKeys[keyCode], taker == kind else { return false }
            forgetPress(keyCode)
            logKey("up", kind: kind, keyCode: keyCode, modifiers: modifiers, decision: "sent")
            sink(.key(keyCode: keyCode, isDown: false, isRepeat: false, modifiers: modifiers))
            return true
        }
        if let localInputTakes, localInputTakes(keyCode, modifiers) {
            logKey("down", kind: kind, keyCode: keyCode, modifiers: modifiers, decision: "local input")
            return false
        }
        let isSent: Bool
        switch kind {
        case .ahead:
            let policy = ClientSettings.shared.keyForwardingPolicy(isDisplay: isDisplay)
            // Plain keys (typing, Kana, Eisu) are taken here, as before the process tap; the system cannot use them.
            // A key the process tap already took stays with it on repeats, so that its release still passes this tap.
            isSent = pressedKeys[keyCode] != .process && (pressedKeys[keyCode] == .ahead
                || KeyForwardingPolicy.isPlain(keyCode: keyCode, modifiers: modifiers)
                || policy.takesAheadOfSystem(keyCode: keyCode, modifiers: modifiers))
        case .process:
            isSent = !KeyForwardingPolicy.isReserved(keyCode: keyCode, modifiers: modifiers)
        }
        logKey("down", kind: kind, keyCode: keyCode, modifiers: modifiers, decision: isSent ? "sent" : "local")
        guard isSent else { return false }
        notePress(keyCode, by: kind, event: event, modifiers: modifiers, isRepeat: isRepeat)
        sink(.key(keyCode: keyCode, isDown: true, isRepeat: isRepeat, modifiers: modifiers))
        return true
    }

    /// What each tap did with a key, for diagnosing the taps (S12). Key codes could be put back together into what
    /// is typed (passwords), so this exists in DEBUG builds only (a release build logs nothing about keys).
    private func logKey(_ phase: String, kind: TapKind, keyCode: UInt16, modifiers: UInt64, decision: String) {
        #if DEBUG
        Self.logger.debug("\(String(describing: kind)) \(phase) key=\(keyCode) flags=\(modifiers) \(decision)")
        #endif
    }

    /// G-88: a modifier change of a key that is no modifier key (macOS puts key code 0 on one now and then as it switches apps).
    /// It is not sent; one line says so (the Globe key, which also stays here, is not logged). No typed text is involved.
    private func logUnsentModifierChange(keyCode: UInt16, modifiers: UInt64) {
        guard !KeyForwardingPolicy.staysOnThisMac(modifierKeyCode: keyCode) else { return }
        Self.logger.notice("""
            modifier change of key \(keyCode) not sent (no modifier key), flags 0x\(String(modifiers, radix: 16), privacy: .public), \
            app active \(NSApp.isActive)
            """)
    }

    /// The single session tap of before G-21 (DEBUG `-DMKeyTap session`).
    private func handleOnSessionTap(_ type: CGEventType, _ event: CGEvent, keyCode: UInt16, modifiers: UInt64, sink: Sink) -> Bool {
        if type == .flagsChanged {
            heldModifierKeys.flagsChanged(keyCode: keyCode, modifiers: modifiers)
            if KeyForwardingPolicy.sendsModifierChange(keyCode: keyCode) {
                sink(.flagsChanged(keyCode: keyCode, modifiers: modifiers))
            }
            return false
        }
        if KeyForwardingPolicy.standard.isLocal(keyCode: keyCode, modifiers: modifiers) {
            return false
        }
        let isDown = type == .keyDown
        let isRepeat = event.getIntegerValueField(.keyboardEventAutorepeat) != 0
        if isDown {
            notePress(keyCode, by: .ahead, event: event, modifiers: modifiers, isRepeat: isRepeat)
        } else {
            forgetPress(keyCode)
        }
        sink(.key(keyCode: keyCode, isDown: isDown, isRepeat: isRepeat, modifiers: modifiers))
        return true
    }

    /// Records a press sent to the server through `kind` and where it came from (`pressOrigins`).
    private func notePress(_ keyCode: UInt16, by kind: TapKind, event: CGEvent, modifiers: UInt64, isRepeat: Bool) {
        pressedKeys[keyCode] = kind
        pressOrigins[keyCode] = PressOrigin(tap: kind, sourcePID: event.getIntegerValueField(.eventSourceUnixProcessID),
                                            keyboardType: event.getIntegerValueField(.keyboardEventKeyboardType),
                                            flags: modifiers, isRepeat: isRepeat, time: ProcessInfo.processInfo.systemUptime)
    }

    /// Forgets a press (its release went out, or the key is no longer the server's) together with its origin: a key that
    /// later shows up in `pressedKeys` without `notePress` then logs as unknown, not with an earlier press's origin (G-88).
    @discardableResult
    private func forgetPress(_ keyCode: UInt16) -> TapKind? {
        pressOrigins[keyCode] = nil
        return pressedKeys.removeValue(forKey: keyCode)
    }

    /// Keys still down when focus leaves the window would otherwise repeat or stay held on the server.
    /// What the rules do with a key event: `nil` when the key goes on as usual (it has no rule, is a modifier key, is DeskMelt's
    /// own ⌃⌥⌘ shortcut, or types through the local input method), else the events to send (possibly none).
    private func remapped(keyCode: UInt16, isDown: Bool, isRepeat: Bool, modifiers: UInt64) -> [InputEvent]? {
        guard ModifierKey.mask(forKeyCode: keyCode) == nil else { return nil }
        if isDown && !isRepeat && KeyForwardingPolicy.isReserved(keyCode: keyCode, modifiers: modifiers) { return nil }
        // A key the remapper still holds (the local input method came on while it was down) is let go by its own release.
        if localInputTakes != nil && LocalIMEKeyOwner.isTypingKey(keyCode) && !remapper.isTracking(identity: Int(keyCode)) { return nil }
        remapper.setRules(remapRules())
        // A key without a rule holds its own key on the server only when it is sent there: what the local input method takes is
        // not down on the server, so a rule's target must not count it (R2 of the review of 2026-11-24).
        if isDown && !isRepeat && !remapper.hasRule(keyCode) && !remapper.isTracking(identity: Int(keyCode)),
           let localInputTakes, localInputTakes(keyCode, modifiers) {
            return nil
        }
        let kind: KeyRemapSourceKind = keyCode == JISKeyCode.inputMethodToggle ? .tap : .held
        switch remapper.apply(identity: Int(keyCode), keyCode: keyCode, kind: kind, isDown: isDown, isRepeat: isRepeat, modifiers: modifiers) {
        case .pass: return nil
        case .suppress: return []
        case .send(let events): return events
        }
    }

    private func releaseHeldKeys() {
        guard let sink else { return }
        remapper.releaseAll().forEach(sink)
        for keyCode in pressedKeys.keys {
            sink(.key(keyCode: keyCode, isDown: false, isRepeat: false, modifiers: 0))
        }
        for keyCode in heldModifierKeys.releaseKeyCodes {
            sink(.flagsChanged(keyCode: keyCode, modifiers: 0))
        }
        logReleasedKeys()
        pressedKeys.removeAll()
        pressOrigins.removeAll()
        heldModifierKeys.removeAll()
    }

    /// One line when keys were still down as the window stopped being key: which tap took each press, who posted it, the
    /// keyboard type and flags it came with, and how long ago (no key codes).
    private func logReleasedKeys() {
        guard !pressedKeys.isEmpty else { return }
        let now = ProcessInfo.processInfo.systemUptime
        let origins = pressedKeys.keys.map { keyCode -> String in
            guard let origin = pressOrigins[keyCode] else { return "(unknown)" }
            return "\(origin.tap) pid \(origin.sourcePID) type \(origin.keyboardType) flags 0x\(String(origin.flags, radix: 16))"
                + " repeat \(origin.isRepeat) \(String(format: "%.2f", now - origin.time)) s ago"
        }
        Self.logger.notice("released \(origins.count) held key(s) as the window stopped being key: \(origins.joined(separator: "; "), privacy: .public)")
    }
}

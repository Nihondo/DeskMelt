/// A key of a hardware keyboard as UIKit reported it, or another call of the router, as values: what the iPad's
/// `HardwareKeyboard` hands `HardwareKeyRouter`, and what its key recorder writes (G-89 Phase 4,
/// `docs/plan/key-record-replay-20261212.md`).
public struct HardwareKeyInput: Codable, Equatable, Sendable {
    public enum Phase: String, Codable, Sendable {
        /// `pressesBegan`.
        case began
        /// `pressesEnded` or `pressesCancelled`.
        case ended
        /// One tick of the client's own repeat (iPadOS reports a held key once).
        case `repeat`
        /// The window stopped getting keys: everything held is let go.
        case releaseAll
    }

    public var phase: Phase
    /// The HID usage (`UIKey.keyCode`), for a press.
    public var usage: Int?
    /// `UIKey.charactersIgnoringModifiers`, for a press that went down.
    public var characters: String?
    /// `UIKey.modifierFlags.rawValue`, for a press.
    public var modifierFlags: Int?

    public init(phase: Phase, usage: Int? = nil, characters: String? = nil, modifierFlags: Int? = nil) {
        self.phase = phase
        self.usage = usage
        self.characters = characters
        self.modifierFlags = modifierFlags
    }
}

/// Decides what the keys of a hardware keyboard send on an iPad or iPhone: Mac key codes, so that the remote Mac's input method
/// does the typing, as with the Mac client. ⌃⌥⌘ shortcuts (`KeyForwardingPolicy.tablet`) and keys without a Mac code stay on this
/// device. It takes values, not `UIPress`es: the app (`HardwareKeyboard`) turns the presses into `HardwareKeyInput`s, runs the
/// repeat timer and tells UIKit's key commands what was sent; a recorded device session is replayed here in the tests.
@MainActor
public final class HardwareKeyRouter {
    /// What became of one input.
    public struct Outcome: Equatable, Sendable {
        /// What the repeat timer is to do.
        public enum RepeatChange: Equatable, Sendable {
            case none
            /// (Re)start it for `repeatingKeyCode`.
            case start
            case stop
        }

        /// The key was taken (sent, or taken by a rule): it does not go on to the responder chain.
        public var handled: Bool
        /// What to send, in order.
        public var events: [InputEvent]
        /// The chord as the keyboard made it (a key with its modifiers was sent): UIKit's key command for it must not act too.
        public var chord: UInt64?
        public var repeatChange: RepeatChange

        public init(handled: Bool, events: [InputEvent] = [], chord: UInt64? = nil, repeatChange: RepeatChange = .none) {
            self.handled = handled
            self.events = events
            self.chord = chord
            self.repeatChange = repeatChange
        }

        public static let unhandled = Outcome(handled: false)
    }

    /// The key palette's modifiers for a key that goes down now: those that apply once are spent with it. Without a palette nothing
    /// is added (I-40).
    public var paletteModifiersForPress: (() -> UInt64)?
    /// The key palette's locked modifiers, which a release carries (the ones that applied once went with the press).
    public var heldPaletteModifiers: (() -> UInt64)?
    /// What the keys showed about the keyboard (a Japanese keyboard's grave accent position is 半角/全角), shared by the windows.
    public var layoutDetector: KeyboardLayoutDetector?
    /// The keyboard layout setting.
    public var keyboardLayout: () -> KeyboardLayout = { .automatic }
    /// What "Identify Keyboard" found, as a keyboard type.
    public var keyboardIdentified: () -> UInt32? = { nil }
    /// The user's key remapping rules for the server's platform (I-44, `KeyRemap.swift`), read at each key press.
    public var remapRules: () -> [KeyRemapRule] = { [] }
    /// Which shortcuts stay on this device.
    public var forwardingPolicy = KeyForwardingPolicy.tablet

    /// The modifiers as of the last key event; a repeat sends these, so that a Shift pressed or let go while an arrow key is held
    /// changes the selection the way it does on a Mac.
    public private(set) var currentModifiers: UInt64 = 0
    /// The key that repeats (the timer runs while it is set), and for a rule's key the modifiers of its target.
    public private(set) var repeatingKeyCode: UInt16?
    private var repeatedModifiers: UInt64?

    private var remapper = KeyRemapper()
    /// The key a rule is repeating (a held key whose target repeats as the keyboard's own keys do) and what it repeats as.
    private var remappedRepeat: (usage: Int, target: KeyChord)?
    /// Keys sent as pressed, so that releases match (a key pressed before a ⌃⌥⌘ shortcut started is still released).
    private var pressedKeyCodes: Set<UInt16> = []
    /// What the key palette added to the key that went down last: its repeats carry the same.
    private var pressedPaletteModifiers: UInt64 = 0
    /// The code each key was sent as when it went down, by HID usage: a key pressed before a Japanese key told the keyboard is
    /// Japanese is still released as what it was pressed as (the grave accent, not 半角/全角).
    private var pressedCodes: [Int: UInt16] = [:]

    public init() {}

    /// The layout that applies now, as the keys see it.
    public var resolvedLayout: ResolvedLayout? {
        layoutDetector?.resolve(layout: keyboardLayout(), identified: keyboardIdentified())
    }

    /// One input: what `began`, `ended`, `repeatTick` or `releaseAll` gives for it.
    public func handle(_ input: HardwareKeyInput) -> Outcome {
        switch input.phase {
        case .began:
            guard let usage = input.usage else { return .unhandled }
            return began(usage: usage, characters: input.characters, modifierFlags: input.modifierFlags ?? 0)
        case .ended:
            guard let usage = input.usage else { return .unhandled }
            return ended(usage: usage, modifierFlags: input.modifierFlags ?? 0)
        case .repeat:
            return repeatTick().map { Outcome(handled: true, events: [$0]) } ?? .unhandled
        case .releaseAll:
            return Outcome(handled: true, events: releaseAll(), repeatChange: .stop)
        }
    }

    /// The code of a key by its HID usage, for a press: what the key shows about the keyboard is noted first (a Japanese keyboard's
    /// keys settle what it is), then the layout that applies decides the grave accent's position.
    private func macKeyCode(forUsage usage: Int, characters: String? = nil) -> UInt16? {
        layoutDetector?.note(hidUsage: usage, characters: characters)
        let isJIS = resolvedLayout?.isJIS ?? (keyboardLayout() == .jis)
        return HIDKeyMap.macKeyCode(forHIDUsage: usage, isJIS: isJIS)
    }

    /// Whether this press is one that goes to the remote machine (modifier keys, and keys with a Mac code that are not DeskMelt's
    /// own ⌃⌥⌘ shortcuts): what `began` sends, as a question (I-41).
    public func canForward(usage: Int, characters: String?, modifierFlags: Int) -> Bool {
        guard let keyCode = macKeyCode(forUsage: usage, characters: characters) else { return false }
        if ModifierKey.mask(forKeyCode: keyCode) != nil { return true }
        let modifiers = HIDKeyMap.modifierFlags(fromUIKit: modifierFlags)
        // A key with a rule is sent (as its target) whatever the policy says about the key itself.
        if remapRules().contains(where: { $0.from == keyCode }) && !Self.isReservedPress(modifiers) { return true }
        return !forwardingPolicy.isLocal(keyCode: keyCode, modifiers: modifiers)
    }

    /// ⌃⌥⌘ held: DeskMelt's own shortcuts, which no rule takes away.
    private static func isReservedPress(_ modifiers: UInt64) -> Bool {
        let reserved = ModifierKey.controlMask | ModifierKey.optionMask | ModifierKey.commandMask
        return modifiers & reserved == reserved
    }

    /// What the rules do with the press of a key with this wire code: `nil` when the client goes on as usual (the key has no rule,
    /// or is a modifier key, or DeskMelt's own ⌃⌥⌘ shortcut), else the events to send (possibly none).
    ///
    /// `paletteModifiers` is asked only for a key that has a rule: it spends the modifiers the key palette holds "once", which
    /// belong to the key that is sent, so a key that goes on as usual must find them still there for its own press (review R7,
    /// 2026-11-24).
    private func remapped(usage: Int, keyCode: UInt16, isDown: Bool, modifiers: UInt64, paletteModifiers: () -> UInt64 = { 0 }) -> [InputEvent]? {
        guard ModifierKey.mask(forKeyCode: keyCode) == nil else { return nil }
        if isDown && Self.isReservedPress(modifiers) { return nil }
        remapper.setRules(remapRules())
        let kind: KeyRemapSourceKind = keyCode == JISKeyCode.inputMethodToggle ? .tap : .held
        let withPalette = isDown && remapper.hasRule(keyCode) ? modifiers | paletteModifiers() : modifiers
        switch remapper.apply(identity: usage, keyCode: keyCode, kind: kind, isDown: isDown, isRepeat: false, modifiers: withPalette) {
        case .pass: return nil
        case .suppress: return []
        case .send(let events): return events
        }
    }

    /// A key went down.
    public func began(usage: Int, characters: String?, modifierFlags: Int) -> Outcome {
        guard let keyCode = macKeyCode(forUsage: usage, characters: characters) else { return .unhandled }
        let modifiers = HIDKeyMap.modifierFlags(fromUIKit: modifierFlags)
        if let mask = ModifierKey.mask(forKeyCode: keyCode) {
            // Caps lock reports its new state; the other modifiers are down now.
            let flags = keyCode == 0x39 ? modifiers : modifiers | mask
            currentModifiers = flags
            return Outcome(handled: true, events: [.flagsChanged(keyCode: keyCode, modifiers: flags)])
        }
        // Key remapping: a key with a rule is sent as its target, before anyone decides who gets the key.
        if let events = remapped(usage: usage, keyCode: keyCode, isDown: true, modifiers: modifiers,
                                 paletteModifiers: { self.paletteModifiersForPress?() ?? 0 }) {
            currentModifiers = modifiers
            // The chord as the keyboard made it, as for a key that is sent as it is (below): UIKit's key command for the original
            // chord (⌘S, replaced by a rule) must not press its menu item as well (I-41, review R3, 2026-11-24).
            var outcome = Outcome(handled: true, events: events, chord: modifiers)
            if case .key(let target, true, false, let targetModifiers)? = events.first, events.count == 1 {
                // A held key repeats as its target, as the keyboard's own keys do.
                startRepeating(target, repeatedModifiers: targetModifiers)
                remappedRepeat = (usage, KeyChord(keyCode: target, modifiers: targetModifiers))
                outcome.repeatChange = .start
            }
            return outcome
        }
        guard !forwardingPolicy.isLocal(keyCode: keyCode, modifiers: modifiers) else { return .unhandled }
        pressedKeyCodes.insert(keyCode)
        pressedCodes[usage] = keyCode
        currentModifiers = modifiers
        // A Control tapped on the palette makes the next hardware key a Control shortcut, as for the keys of the text bar.
        pressedPaletteModifiers = paletteModifiersForPress?() ?? 0
        // The chord as the keyboard made it: UIKit's key command is matched on the physical modifiers, so what the key palette added
        // (a latched ⇧ sends ⇧⌘C, UIKit still sees ⌘C) must not be part of what is looked up.
        var outcome = Outcome(
            handled: true, events: [.key(keyCode: keyCode, isDown: true, isRepeat: false, modifiers: modifiers | pressedPaletteModifiers)],
            chord: modifiers)
        // 半角/全角 is one toggle per press: the server drops a repeat, so none is sent (I-42).
        if keyCode != JISKeyCode.inputMethodToggle {
            startRepeating(keyCode)
            outcome.repeatChange = .start
        }
        return outcome
    }

    /// A key went up (or its press was cancelled).
    public func ended(usage: Int, modifierFlags: Int) -> Outcome {
        // A release is the code the key was pressed as, whatever the layout has been found to be since.
        guard let keyCode = pressedCodes[usage] ?? macKeyCode(forUsage: usage) else { return .unhandled }
        let modifiers = HIDKeyMap.modifierFlags(fromUIKit: modifierFlags)
        if let mask = ModifierKey.mask(forKeyCode: keyCode) {
            guard keyCode != 0x39 else { return Outcome(handled: true) }
            currentModifiers = modifiers & ~mask
            return Outcome(handled: true, events: [.flagsChanged(keyCode: keyCode, modifiers: currentModifiers)])
        }
        // A key that went down as a rule's key is let go as that rule's target.
        if let events = remapped(usage: usage, keyCode: keyCode, isDown: false, modifiers: modifiers) {
            var outcome = Outcome(handled: true, events: events)
            if remappedRepeat?.usage == usage {
                stopRepeating()
                outcome.repeatChange = .stop
            }
            // The key that repeats is let go: a key held by a rule and by the keyboard itself goes up with its last holder, which
            // may be the key released now (review of 2026-11-25).
            if let repeating = repeatingKeyCode, events.contains(where: { event in
                if case .key(let code, false, _, _) = event { return code == repeating }
                return false
            }) {
                stopRepeating()
                outcome.repeatChange = .stop
            }
            return outcome
        }
        guard pressedKeyCodes.remove(keyCode) != nil else { return .unhandled }
        pressedCodes[usage] = nil
        var outcome = Outcome(handled: true)
        if repeatingKeyCode == keyCode {
            stopRepeating()
            outcome.repeatChange = .stop
        }
        currentModifiers = modifiers
        outcome.events = [.key(keyCode: keyCode, isDown: false, isRepeat: false, modifiers: modifiers | (heldPaletteModifiers?() ?? 0))]
        return outcome
    }

    /// One repeat of the key that repeats, or nil when the timer is to stop: a ⌃⌥⌘ chord that began during the repeat belongs to
    /// this device (the key stops repeating; its release is still sent, since it was pressed).
    public func repeatTick() -> InputEvent? {
        guard let keyCode = repeatingKeyCode else { return nil }
        guard repeatedModifiers != nil || !forwardingPolicy.isLocal(keyCode: keyCode, modifiers: currentModifiers) else { return nil }
        let repeated = repeatedModifiers.map { ($0 | currentModifiers) & KeyRemap.ruleModifiers } ?? (currentModifiers | pressedPaletteModifiers)
        return .key(keyCode: keyCode, isDown: true, isRepeat: true, modifiers: repeated)
    }

    /// Releases everything, e.g. when the window stops getting keys while a key is held: the key ups to send (in key code order).
    public func releaseAll() -> [InputEvent] {
        stopRepeating()
        remappedRepeat = nil
        var events = remapper.releaseAll()
        for keyCode in pressedKeyCodes.sorted() {
            events.append(.key(keyCode: keyCode, isDown: false, isRepeat: false, modifiers: 0))
        }
        pressedKeyCodes.removeAll()
        pressedCodes.removeAll()
        currentModifiers = 0
        pressedPaletteModifiers = 0
        return events
    }

    private func startRepeating(_ keyCode: UInt16, repeatedModifiers: UInt64? = nil) {
        stopRepeating()
        repeatingKeyCode = keyCode
        self.repeatedModifiers = repeatedModifiers
    }

    private func stopRepeating() {
        repeatingKeyCode = nil
        repeatedModifiers = nil
        // What repeats as a rule's target is the repeat that was just stopped (a later key's repeat must not be stopped by it).
        remappedRepeat = nil
    }
}

import DMInput
import UIKit

/// Sends the keys of a hardware keyboard as Mac key codes, so that the remote Mac's input method does the typing,
/// as with the Mac client. ⌃⌥⌘ shortcuts (`KeyForwardingPolicy`) and keys without a Mac code stay on this device.
/// What a key sends is decided by `HardwareKeyRouter` (DMInput), which takes the presses as values; this class turns `UIPress`es
/// into them, runs the repeat timer, tells UIKit's key commands what was sent and, in a Debug build, records the keys while a
/// test asks for it (`HardwareKeyRecorder`, G-89).
@MainActor
final class HardwareKeyboard {
    /// iPadOS reports a held key once; the repeats the Mac would make come from here.
    static let repeatDelay: Duration = .milliseconds(500)
    static let repeatInterval: Duration = .milliseconds(35)

    var onInput: ((InputEvent) -> Void)?
    /// A key went down, before it is sent.
    var onPress: (() -> Void)?
    /// Whether the keys stay on this device now (the widgets or a sheet over the stage): a held key then stops repeating
    /// and what was held is let go, instead of repeating into the remote window until the key comes up (I-64).
    var keepsKeysOnDevice: (() -> Bool)?
    let router = HardwareKeyRouter()
    /// The server's platform, for the recorder's context.
    var serverPlatform = "macOS"
    private var repeatTask: Task<Void, Never>?

    /// The key palette's modifiers for a key that goes down now: those that apply once are spent with it
    /// (`KeyPaletteController.modifiers(adding:)`). Without a palette nothing is added (I-40).
    var paletteModifiersForPress: (() -> UInt64)? {
        get { router.paletteModifiersForPress }
        set { router.paletteModifiersForPress = newValue }
    }
    /// The key palette's locked modifiers, which a release carries (the ones that applied once went with the press).
    var heldPaletteModifiers: (() -> UInt64)? {
        get { router.heldPaletteModifiers }
        set { router.heldPaletteModifiers = newValue }
    }
    /// What the keys showed about the keyboard (a Japanese keyboard's grave accent position is 半角/全角), shared by the windows.
    var layoutDetector: KeyboardLayoutDetector? {
        get { router.layoutDetector }
        set { router.layoutDetector = newValue }
    }
    /// The keyboard layout setting.
    var keyboardLayout: () -> KeyboardLayout {
        get { router.keyboardLayout }
        set { router.keyboardLayout = newValue }
    }
    /// What "Identify Keyboard" found, as a keyboard type.
    var keyboardIdentified: () -> UInt32? {
        get { router.keyboardIdentified }
        set { router.keyboardIdentified = newValue }
    }
    /// The user's key remapping rules for the server's platform (I-44, `DMInput/KeyRemap.swift`), read at each key press.
    var remapRules: () -> [KeyRemapRule] {
        get { router.remapRules }
        set { router.remapRules = newValue }
    }

    private static func input(_ key: UIKey, phase: HardwareKeyInput.Phase) -> HardwareKeyInput {
        HardwareKeyInput(phase: phase, usage: key.keyCode.rawValue,
                         characters: phase == .began ? key.charactersIgnoringModifiers : nil, modifierFlags: key.modifierFlags.rawValue)
    }

    /// Whether this press is one that goes to the remote machine (modifier keys, and keys with a Mac code that are not
    /// DeskMelt's own ⌃⌥⌘ shortcuts): what `pressesBegan` sends, as a question. `StageWindow` sends the presses before
    /// UIKit's key commands see them, and the video view then lets those through to the responder chain only if they are
    /// not sent (I-41).
    func canForward(_ press: UIPress) -> Bool {
        guard let key = press.key else { return false }
        return router.canForward(usage: key.keyCode.rawValue, characters: key.charactersIgnoringModifiers, modifierFlags: key.modifierFlags.rawValue)
    }

    /// Returns the presses that were not sent, for the responder chain.
    func pressesBegan(_ presses: Set<UIPress>) -> Set<UIPress> {
        handle(presses, phase: .began)
    }

    /// Returns the presses that were not sent, for the responder chain.
    func pressesEnded(_ presses: Set<UIPress>) -> Set<UIPress> {
        handle(presses, phase: .ended)
    }

    private func handle(_ presses: Set<UIPress>, phase: HardwareKeyInput.Phase) -> Set<UIPress> {
        var unhandled: Set<UIPress> = []
        for press in presses {
            guard let key = press.key else {
                unhandled.insert(press)
                continue
            }
            if phase == .began { onPress?() }
            let input = Self.input(key, phase: phase)
            #if DEBUG
            let context = HardwareKeyRecorder.shared.context(of: self)
            #endif
            let outcome = router.handle(input)
            #if DEBUG
            HardwareKeyRecorder.shared.record(input, outcome: outcome, at: press.timestamp, context: context)
            #endif
            guard outcome.handled else {
                unhandled.insert(press)
                continue
            }
            outcome.events.forEach { onInput?($0) }
            // The chord as the keyboard made it: UIKit's key command for it must not press its menu item as well (I-41).
            if let chord = outcome.chord { ForwardedChords.record(key: key, modifiers: chord) }
            switch outcome.repeatChange {
            case .start: startRepeating(key: key)
            case .stop: stopRepeating()
            case .none: break
            }
        }
        return unhandled
    }

    /// Releases everything, e.g. when the window stops getting keys while a key is held.
    func releaseAll() {
        stopRepeating()
        let input = HardwareKeyInput(phase: .releaseAll)
        #if DEBUG
        let context = HardwareKeyRecorder.shared.context(of: self)
        #endif
        let outcome = router.handle(input)
        #if DEBUG
        HardwareKeyRecorder.shared.record(input, outcome: outcome, at: ProcessInfo.processInfo.systemUptime, context: context)
        #endif
        outcome.events.forEach { onInput?($0) }
    }

    private func startRepeating(key: UIKey) {
        stopRepeating()
        repeatTask = Task { [weak self] in
            try? await Task.sleep(for: Self.repeatDelay)
            while !Task.isCancelled {
                guard let self else { return }
                if keepsKeysOnDevice?() == true {
                    releaseAll()
                    return
                }
                let input = HardwareKeyInput(phase: .repeat)
                #if DEBUG
                let context = HardwareKeyRecorder.shared.context(of: self)
                #endif
                let outcome = router.handle(input)
                #if DEBUG
                HardwareKeyRecorder.shared.record(input, outcome: outcome, at: ProcessInfo.processInfo.systemUptime, context: context)
                #endif
                guard outcome.handled else { return }
                outcome.events.forEach { onInput?($0) }
                // A key command that UIKit repeats for the held chord after the ledger's window must not act as well.
                ForwardedChords.record(key: key, modifiers: router.currentModifiers)
                try? await Task.sleep(for: Self.repeatInterval)
            }
        }
    }

    private func stopRepeating() {
        repeatTask?.cancel()
        repeatTask = nil
    }

    #if DEBUG
    /// What decides what the router does now, as the recorder writes it.
    var recordingContext: IPadKeyRecording.Context {
        IPadKeyRecording.Context(
            server: serverPlatform, keyboardLayout: router.keyboardLayout(), identified: router.keyboardIdentified(),
            evidence: router.layoutDetector?.evidence ?? KeyboardEvidence(), keyboardType: router.resolvedLayout?.keyboardType,
            lockedModifiers: router.heldPaletteModifiers?() ?? 0, remapRules: router.remapRules())
    }
    #endif
}

/// The chords the hardware keyboard sent just now (a modifier held with a key), for the menu bar's key commands (I-41):
/// the remote menu items are shown with their shortcuts, but the keys go to the remote machine from `StageWindow`, so a
/// key command that UIKit still performs for the same press must not press its menu item as well
/// (`AppDelegate.chooseRemoteMenuItem`). Keys without a modifier are not recorded: what is typed is not kept.
@MainActor
enum ForwardedChords {
    private static var ledger = ForwardedChordLedger()
    /// Shift alone does not make a shortcut (it makes a capital letter), and capital letters are typed text.
    private static let chordModifiers = ModifierKey.controlMask | ModifierKey.optionMask | ModifierKey.commandMask

    static func record(key: UIKey, modifiers: UInt64) {
        guard modifiers & chordModifiers != 0 else { return }
        ledger.record(character: key.charactersIgnoringModifiers, modifiers: modifiers, at: ProcessInfo.processInfo.systemUptime)
    }

    /// Whether the key command with this input and modifiers is the chord that was just sent.
    static func wasForwarded(input: String, modifierFlags: UIKeyModifierFlags) -> Bool {
        ledger.wasForwarded(
            character: input, modifiers: HIDKeyMap.modifierFlags(fromUIKit: modifierFlags.rawValue),
            at: ProcessInfo.processInfo.systemUptime
        )
    }
}

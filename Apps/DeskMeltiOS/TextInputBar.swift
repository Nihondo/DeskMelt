import DMClientUI
import DMInput
import DMLocalization
import SwiftUI
import UIKit

/// Text mode: a bar at the bottom of the stage that rides on the software keyboard. What is typed with this device's
/// input method (the software keyboard, or a hardware keyboard with the local input source) is sent once it is
/// composed, and the remote machine types it as text. Above the field, a row of keys the software keyboard lacks: the
/// preset of the remote app (`KeyPaletteController`), chosen with the button at its start; while the app's bar floats
/// (`FloatingKeyPalette`) the row is not here. Both rows are in this one view, so the stage measures the whole bar
/// (`WindowStage.textBarTop`).
struct TextInputBar: View {
    let isActive: Bool
    /// Whether the stage is in text mode now (read when a queued request runs, not when it was made): while the bar
    /// leaves with its transition the field must not take the keys back from the video (I-01).
    let isTextMode: () -> Bool
    /// `WindowStage.textModeEntries`: the software keyboard comes up each time text mode is entered.
    let textModeEntry: Int
    let keyPalette: KeyPaletteController
    /// The user's key remapping rules for the server of the window (I-44), and the wire code of a key by its HID usage.
    let remapRules: () -> [KeyRemapRule]
    let wireCode: (Int) -> UInt16?
    /// Below the fold the palette is beside the stage's buttons.
    var showsPalette = true
    let setFloating: (Bool) -> Void
    let appSettings: () -> Void
    let editPresets: () -> Void

    var body: some View {
        VStack(spacing: 8) {
            if showsPalette, !keyPalette.isFloating {
                HStack(spacing: 6) {
                    KeyPalettePresetMenu(keyPalette: keyPalette, setFloating: setFloating, appSettings: appSettings, editPresets: editPresets)
                    ScrollView(.horizontal) {
                        KeyPaletteKeys(keyPalette: keyPalette)
                    }
                    .scrollIndicators(.hidden)
                    // Scrolling the keys (or a tap that moves a little) must not put the software keyboard away.
                    .scrollDismissesKeyboard(.never)
                    // A scroll view takes all the height it is offered; the bar is only as tall as its keys.
                    .frame(height: 38)
                }
            }
            RemoteTextFieldView(isActive: isActive, isTextMode: isTextMode, textModeEntry: textModeEntry, keyPalette: keyPalette, remapRules: remapRules, wireCode: wireCode)
                .padding(.horizontal, 14)
                .background(Capsule().fill(Color(.tertiarySystemFill)))
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .background(.bar)
    }
}

/// The text field of the bar, sized like a SwiftUI text field rather than filling the height it is offered.
private struct RemoteTextFieldView: UIViewRepresentable {
    let isActive: Bool
    let isTextMode: () -> Bool
    let textModeEntry: Int
    let keyPalette: KeyPaletteController
    let remapRules: () -> [KeyRemapRule]
    let wireCode: (Int) -> UInt16?

    func makeUIView(context: Context) -> RemoteTextField {
        let field = RemoteTextField()
        field.placeholder = L10n.text("Type here to send to the remote machine")
        field.accessibilityIdentifier = "TextInput"
        return field
    }

    func updateUIView(_ field: RemoteTextField, context: Context) {
        field.keyPalette = keyPalette
        field.remapRules = remapRules
        field.wireCode = wireCode
        field.send = { [weak keyPalette] event in keyPalette?.send?(event) }
        keyPalette.flushComposedText = { [weak field] in field?.flushComposedText() }
        field.wantsKeys = { isActive && isTextMode() }
        field.textModeEntry = textModeEntry
        // After the view is in its window; becoming first responder before that does nothing.
        // `isActive` was read when the view was updated; the stage may have left text mode since (the bar is still on
        // screen during its exit transition): the mode is asked again here, or the field took the keys back from the
        // video that had just claimed them, and then left with the bar and left nobody to take them.
        DispatchQueue.main.async { [weak field] in
            guard let field else { return }
            // Not while a sheet, a popover or an alert is up: its own text field has the keys (review aab214b..ccfcede,
            // agy R2). One being dismissed does not count, so the field takes the keys back as it goes.
            let presented = field.window?.rootViewController?.presentedViewController
            let isSomethingPresented = presented.map { !$0.isBeingDismissed } ?? false
            // Nor when the user has put the software keyboard away: every redraw of the stage brought it back (I-75).
            if isActive, isTextMode(), !isSomethingPresented, !field.isPutAway, !field.isFirstResponder {
                field.becomeFirstResponder()
            } else if (!isActive || !isTextMode()), field.isFirstResponder {
                field.resignFirstResponder()
            }
        }
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: RemoteTextField, context: Context) -> CGSize? {
        CGSize(width: proposal.width ?? 240, height: 36)
    }
}

/// Sends composed text and leaves composing to the local input method: nothing is sent while there is marked text.
/// While the field is empty, Delete, Return, the arrows, Tab and Escape go to the remote window as keys. The modifiers
/// of the key palette apply to those keys, and with ⌃, ⌥ or ⌘ on a typed character is sent as that shortcut (⌃ then c is
/// ⌃C); characters an input method is still converting are text.
final class RemoteTextField: UITextField, UITextFieldDelegate {
    #if DEBUG
    /// A known input mode for hardware ASCII sequences in UI tests; other tests use UIKit's default input mode.
    override var textInputMode: UITextInputMode? {
        if DemoWindow.isRequested, ProcessInfo.processInfo.arguments.contains("-DMUITestEnglishKeyboard"),
           let english = UITextInputMode.activeInputModes.first(where: { $0.primaryLanguage?.hasPrefix("en") == true }) {
            return english
        }
        return super.textInputMode
    }
    #endif

    /// Keys that edit or move in the remote window when there is nothing here: arrows, Escape, forward delete, Home,
    /// End, Page Up and Page Down (HID usages). Tab is handled on its own (`keyCommands`).
    private static let forwardedKeys: Set<Int> = [0x4F, 0x50, 0x51, 0x52, 0x29, 0x4C, 0x4A, 0x4D, 0x4B, 0x4E]

    var send: ((InputEvent) -> Void)? {
        // Undo and redo are UIKit's commands to the first responder, which this field stays behind a sheet.
        didSet { remoteUndoManager.send = { [weak self] event in if self?.keepsKeysOnDevice == false { self?.send?(event) } } }
    }
    weak var keyPalette: KeyPaletteController?
    /// The user's key remapping rules for the server of the window, and the wire code of a key by its HID usage (I-44).
    var remapRules: () -> [KeyRemapRule] = { [] }
    var wireCode: (Int) -> UInt16? = { HIDKeyMap.macKeyCode(forHIDUsage: $0) }
    private var remapper = KeyRemapper()
    /// Whether the bar's place on the stage gives this field the keys (`RemoteTextFieldView.isActive`, in text mode).
    var wantsKeys: () -> Bool = { false }
    /// The user put the software keyboard away while the bar stays (I-52): the field takes the keys again with a tap on it or a
    /// hardware key, not by itself (I-75).
    private(set) var isPutAway = false
    /// Text mode was entered again: the software keyboard comes up as it does in a new field.
    var textModeEntry = 0 {
        didSet { if textModeEntry != oldValue { isPutAway = false } }
    }
    /// Keys whose press went to the remote window, so that their release does too.
    private var forwardedKeyCodes: Set<UInt16> = []
    private let remoteUndoManager = RemoteUndoManager()

    override init(frame: CGRect) {
        super.init(frame: frame)
        delegate = self
        autocorrectionType = .no
        autocapitalizationType = .none
        spellCheckingType = .no
        smartQuotesType = .no
        smartDashesType = .no
        smartInsertDeleteType = .no
        returnKeyType = .send
        addTarget(self, action: #selector(editingChanged), for: .editingChanged)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    /// Typed text leaves the field as soon as it is composed, so undo and redo belong to the remote window.
    /// (With the field's own undo manager, the keyboard's undo key crashed: its actions refer to text that is gone.)
    override var undoManager: UndoManager? { remoteUndoManager }

    private var isEmpty: Bool { text?.isEmpty ?? true }

    /// A sheet, a popover or an alert is over the stage (I-64): the field, still the first responder behind one without a
    /// text field, sends nothing, and what it holds is let go (review 09b174a..aab214b, agy R3). Its releases still go.
    private var keepsKeysOnDevice: Bool {
        (window as? StageWindow)?.isSomethingPresented == true
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        (window as? StageWindow)?.remoteTextField = self
    }

    /// A hardware key goes down in text mode while the field does not have the keys. The bar stays when the software keyboard is
    /// put away (I-52), and nobody had them then: the first Escape on a UAC prompt was lost, until Tab moved the focus to the
    /// video (seen on an iPad 2026-12-30 with a Bluetooth keyboard that connected later, W-136). With a hardware keyboard the
    /// software keyboard does not come back for this. Returns whether the field has the keys now.
    func takeKeysForHardwareKey() -> Bool {
        guard wantsKeys(), !keepsKeysOnDevice else { return false }
        return isFirstResponder || becomeFirstResponder()
    }

    /// Whether `StageWindow` may give the field a press that UIKit meant for another responder: not a modifier key, which the field
    /// does nothing with, and not DeskMelt's own ⌃⌥⌘ shortcuts, which are UIKit's key commands.
    func canBeHanded(_ press: UIPress) -> Bool {
        guard let key = press.key, let keyCode = HIDKeyMap.macKeyCode(forHIDUsage: key.keyCode.rawValue) else { return false }
        return ModifierKey.mask(forKeyCode: keyCode) == nil && !Self.isDeskMeltShortcut(key)
    }

    override func becomeFirstResponder() -> Bool {
        let didBecome = super.becomeFirstResponder()
        if didBecome { isPutAway = false }
        return didBecome
    }

    /// The field gives the keys up (the stage left text mode, a sheet came up): the keys it sent as down are let go here, since
    /// their release goes to whoever has the keys next, which does not know them (review of 2026-11-25).
    override func resignFirstResponder() -> Bool {
        let hadKeys = isFirstResponder
        let didResign = super.resignFirstResponder()
        if didResign { releaseHeldKeys() }
        // Still wanted here, and no sheet took the keys: it was the keyboard's own key that puts it away.
        if didResign, hadKeys, window != nil, wantsKeys(), !keepsKeysOnDevice { isPutAway = true }
        return didResign
    }

    private func releaseHeldKeys() {
        remapper.releaseAll().forEach { send?($0) }
        for keyCode in forwardedKeyCodes {
            send?(.key(keyCode: keyCode, isDown: false, isRepeat: false, modifiers: 0))
        }
        forwardedKeyCodes.removeAll()
    }

    @objc private func editingChanged() {
        // Text that came in behind a sheet (a paste) is dropped, not sent once the sheet has gone.
        if keepsKeysOnDevice, markedTextRange == nil {
            text = ""
            return
        }
        sendComposedText()
    }

    private func sendComposedText() {
        guard !keepsKeysOnDevice, markedTextRange == nil, let text, !text.isEmpty else { return }
        send?(.text(text))
        self.text = ""
        remoteUndoManager.removeAllActions()
    }

    /// Sends what is composed before a key of the bar (marked text stays with the input method).
    func flushComposedText() {
        sendComposedText()
    }

    /// A key, with the modifiers of the key palette.
    private func sendKey(_ keyCode: UInt16, modifiers: UInt64 = 0) {
        if keepsKeysOnDevice { return }
        let modifiers = keyPalette?.modifiers(adding: modifiers) ?? modifiers
        send?(.key(keyCode: keyCode, isDown: true, isRepeat: false, modifiers: modifiers))
        send?(.key(keyCode: keyCode, isDown: false, isRepeat: false, modifiers: modifiers))
    }

    // MARK: Tab

    // Tab belongs to the remote window (next field, indentation), not to moving between controls here: the software
    // keyboard's Tab key took the focus away from the field. It is caught on every way it can arrive.

    override var canBecomeFocused: Bool { false }

    override var keyCommands: [UIKeyCommand]? {
        // Under a sheet Tab moves between its controls (review aab214b..ccfcede, agy R2).
        if keepsKeysOnDevice { return nil }
        let tab = UIKeyCommand(input: "\t", modifierFlags: [], action: #selector(tabPressed))
        let backTab = UIKeyCommand(input: "\t", modifierFlags: .shift, action: #selector(backTabPressed))
        for command in [tab, backTab] { command.wantsPriorityOverSystemBehavior = true }
        return [tab, backTab]
    }

    @objc private func tabPressed() {
        sendComposedText()
        sendKey(0x30)
    }

    @objc private func backTabPressed() {
        sendComposedText()
        sendKey(0x30, modifiers: ModifierKey.shiftMask)
    }

    override func insertText(_ text: String) {
        guard text == "\t" else { return super.insertText(text) }
        tabPressed()
    }

    func textField(_ textField: UITextField, shouldChangeCharactersIn range: NSRange, replacementString string: String) -> Bool {
        if keepsKeysOnDevice { return false }
        if string.contains("\t") {
            tabPressed()
            return false
        }
        // With a modifier of the bar on, a character is a shortcut; the field keeps nothing of it.
        if markedTextRange == nil, let keyPalette, keyPalette.latch.makesShortcuts {
            sendComposedText()
            if keyPalette.typed(string) { return false }
        }
        return true
    }

    override func deleteBackward() {
        if isEmpty { sendKey(0x33) } else { super.deleteBackward() }
    }

    func textFieldShouldReturn(_ textField: UITextField) -> Bool {
        sendComposedText()
        sendKey(0x24)
        return false
    }

    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        if keepsKeysOnDevice {
            releaseHeldKeys()
            super.pressesBegan(presses, with: event)
            return
        }
        var unhandled: Set<UIPress> = []
        for press in presses {
            if remapsKey(press, isDown: true) { continue }
            if forwardsShortcut(press) { continue }
            guard markedTextRange == nil, isEmpty, let key = press.key, Self.forwardedKeys.contains(key.keyCode.rawValue),
                  !Self.isDeskMeltShortcut(key), let keyCode = HIDKeyMap.macKeyCode(forHIDUsage: key.keyCode.rawValue) else {
                unhandled.insert(press)
                continue
            }
            forwardedKeyCodes.insert(keyCode)
            let modifiers = HIDKeyMap.modifierFlags(fromUIKit: key.modifierFlags.rawValue)
            send?(.key(keyCode: keyCode, isDown: true, isRepeat: false, modifiers: keyPalette?.modifiers(adding: modifiers) ?? modifiers))
        }
        if !unhandled.isEmpty { super.pressesBegan(unhandled, with: event) }
    }

    /// Key remapping (I-44, `DMInput/KeyRemap.swift`): a key with a rule is sent as its target from here and goes no further. The
    /// keys that type belong to the input method (their rules rest), modifier keys are never remapped, and DeskMelt's own ⌃⌥⌘
    /// shortcuts stay on the device. A key that went down as a rule's key is let go as that rule says. Returns whether the press was
    /// taken.
    private func remapsKey(_ press: UIPress, isDown: Bool) -> Bool {
        guard let key = press.key else { return false }
        let usage = key.keyCode.rawValue
        let modifiers = HIDKeyMap.modifierFlags(fromUIKit: key.modifierFlags.rawValue)
        let tracked = remapper.isTracking(identity: usage)
        guard isDown || tracked else { return false }
        guard let keyCode = wireCode(usage), ModifierKey.mask(forKeyCode: keyCode) == nil else { return false }
        if isDown && !tracked {
            let reserved = ModifierKey.controlMask | ModifierKey.optionMask | ModifierKey.commandMask
            if modifiers & reserved == reserved || LocalIMEKeyOwner.isTypingKey(keyCode) { return false }
        }
        remapper.setRules(remapRules())
        // A key without a rule holds its own key on the remote machine only when it is sent there: what goes to the field's
        // input method is not down there, so a rule's target must not count it (R2 of the review of 2026-11-24).
        if isDown && !tracked && !remapper.hasRule(keyCode) && !sendsToRemote(press) { return false }
        let kind: KeyRemapSourceKind = keyCode == JISKeyCode.inputMethodToggle ? .tap : .held
        // The modifiers the palette holds "once" are spent by the key that is sent: a key without a rule goes on to the
        // forwarding below and must find them there (review R7, 2026-11-24).
        let paletteModifiers = isDown && remapper.hasRule(keyCode) ? (keyPalette?.modifiers(adding: 0) ?? 0) : 0
        switch remapper.apply(identity: usage, keyCode: keyCode, kind: kind, isDown: isDown, isRepeat: false, modifiers: modifiers | paletteModifiers) {
        case .pass:
            return false
        case .suppress:
            return true
        case .send(let events):
            if isDown, !events.isEmpty { sendComposedText() }
            events.forEach { send?($0) }
            return true
        }
    }

    /// Whether a press without a rule is sent to the remote window by `pressesBegan` (a shortcut or an F key, or a cursor key
    /// while no text is being composed), as opposed to being left to the field's input method.
    private func sendsToRemote(_ press: UIPress) -> Bool {
        guard let key = press.key, let keyCode = HIDKeyMap.macKeyCode(forHIDUsage: key.keyCode.rawValue) else { return false }
        let modifiers = HIDKeyMap.modifierFlags(fromUIKit: key.modifierFlags.rawValue)
        if LocalIMEKeyOwner.isForwardedByTextField(keyCode: keyCode, modifiers: modifiers, isComposing: markedTextRange != nil) { return true }
        return markedTextRange == nil && isEmpty && !Self.isDeskMeltShortcut(key) && Self.forwardedKeys.contains(key.keyCode.rawValue)
    }

    /// ⌃⌥⌘ held: DeskMelt's own shortcuts (the stage's previous and next window, ending the display), which stay on the device even
    /// when the key is a cursor key the field would otherwise send. Sent to the remote window it moved nothing on the stage and left
    /// ⌃⌥⌘ held on the remote machine (measured on an iPad 2026-11-26, `docs/tests/keyboard-k1-ipad-text-20261126/`).
    private static func isDeskMeltShortcut(_ key: UIKey) -> Bool {
        let modifiers = HIDKeyMap.modifierFlags(fromUIKit: key.modifierFlags.rawValue)
        let reserved = ModifierKey.controlMask | ModifierKey.optionMask | ModifierKey.commandMask
        return modifiers & reserved == reserved
    }

    /// A ⌘ or ⌃ shortcut or an F key of a hardware keyboard (`LocalIMEKeyOwner.isForwardedByTextField`, G-65) goes to the
    /// remote window from here, as it does for the Mac client's local input method, and is not passed on: UIKit would run it
    /// on the field too (⌘V would paste this device's clipboard into it as text). Returns whether the press was sent.
    private func forwardsShortcut(_ press: UIPress) -> Bool {
        guard let key = press.key, let keyCode = HIDKeyMap.macKeyCode(forHIDUsage: key.keyCode.rawValue) else { return false }
        let modifiers = HIDKeyMap.modifierFlags(fromUIKit: key.modifierFlags.rawValue)
        guard LocalIMEKeyOwner.isForwardedByTextField(keyCode: keyCode, modifiers: modifiers, isComposing: markedTextRange != nil) else {
            return false
        }
        sendComposedText()
        forwardedKeyCodes.insert(keyCode)
        send?(.key(keyCode: keyCode, isDown: true, isRepeat: false, modifiers: keyPalette?.modifiers(adding: modifiers) ?? modifiers))
        return true
    }

    override func pressesEnded(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        let unhandled = releaseForwardedKeys(presses)
        if !unhandled.isEmpty { super.pressesEnded(unhandled, with: event) }
    }

    override func pressesCancelled(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        let unhandled = releaseForwardedKeys(presses)
        if !unhandled.isEmpty { super.pressesCancelled(unhandled, with: event) }
    }

    private func releaseForwardedKeys(_ presses: Set<UIPress>) -> Set<UIPress> {
        var unhandled: Set<UIPress> = []
        for press in presses {
            if remapsKey(press, isDown: false) { continue }
            guard let key = press.key, let keyCode = HIDKeyMap.macKeyCode(forHIDUsage: key.keyCode.rawValue),
                  forwardedKeyCodes.remove(keyCode) != nil else {
                unhandled.insert(press)
                continue
            }
            send?(.key(keyCode: keyCode, isDown: false, isRepeat: false,
                       modifiers: HIDKeyMap.modifierFlags(fromUIKit: key.modifierFlags.rawValue)))
        }
        return unhandled
    }
}

/// Undo and redo from the keyboard (the undo key, the shortcuts bar, the three-finger gestures) become ⌘Z and ⌘⇧Z in
/// the remote window. Actions the field registers are kept only until the next text is sent.
private final class RemoteUndoManager: UndoManager {
    var send: ((InputEvent) -> Void)?

    override var canUndo: Bool { true }
    override var canRedo: Bool { true }

    override func undo() {
        sendShortcut(modifiers: ModifierKey.commandMask)
    }

    override func redo() {
        sendShortcut(modifiers: ModifierKey.commandMask | ModifierKey.shiftMask)
    }

    /// ⌘Z with the given modifiers (Z is key code 0x06).
    private func sendShortcut(modifiers: UInt64) {
        send?(.key(keyCode: 0x06, isDown: true, isRepeat: false, modifiers: modifiers))
        send?(.key(keyCode: 0x06, isDown: false, isRepeat: false, modifiers: modifiers))
    }
}

import CoreGraphics
import DMClient
import DMGamepad
import DMInput
import DMProtocol
import GameController
import Observation
import UIKit

/// How keys reach the remote window.
enum KeyInputMode {
    /// Hardware keys as Mac key codes; the remote Mac's input method composes (as with the Mac client).
    case keys
    /// Text composed with this device's input method, sent when composed (`TextInputBar`).
    case text
}

/// The remote windows open on this device. iOS has no overlapping windows, so one remote window fills the stage at a
/// time and the others are reached through the window switcher. Dialogs (streams with a parent) float over their
/// parent instead of taking the stage.
@MainActor @Observable
final class WindowStage {
    /// Top-level remote windows in the order they were opened.
    private(set) var surfaces: [RemoteSurface] = []
    /// The window on the stage.
    private(set) var current: RemoteSurface? {
        didSet { if current !== oldValue { updateActivities() } }
    }
    /// Where the stage is watched: in the app, in the Picture in Picture window (I-76), or nowhere (the app is in the background).
    var viewing = StageActivity.Viewing.stage {
        didSet { if viewing != oldValue { updateActivities() } }
    }
    var isAppInBackground = false {
        didSet { takeHeldFocus() }
    }
    /// The user works on the stage. Else its windows do not come to the front on the server: the server list is shown, or the app
    /// is in the background, also while a window is watched in Picture in Picture.
    var isInUse: Bool { isPresented && !isAppInBackground }
    /// A window was to come to the front meanwhile: the one the input goes to does, once, when the stage is in use again.
    @ObservationIgnored var isFocusPending = false
    /// The window switcher or Unlock is up over the stage (`StageView`).
    var isStageSheetShown = false
    /// The window input goes to: `current` or one of its dialogs.
    private(set) var keySurface: RemoteSurface?
    /// Target/visibility changes that need a new native client menu and app-sheet scope check.
    @ObservationIgnored var onClientMenusChanged: (() -> Void)?
    /// Whether the stage is on screen; false while the server list is shown.
    var isPresented = false {
        didSet {
            guard isPresented != oldValue else { return }
            updateActivities()
            onClientMenusChanged?()
            if !isPresented {
                screenKeyboard.releaseAll()
                keyPalette.releaseAll()
                leaveControlsOnly()
            }
            // Nil direct output means key mapping, so hiding the stage needs an explicit disabled state as well.
            keyPalette.gamepad.isEnabled = isPresented
            // A pad sent as a pad leaves the window with the stage, and comes back with it.
            keyPalette.setGamepadOutput(presentedGamepadOutput)
            if isPresented {
                keyPalette.gamepadChanged(GamepadMonitor.shared.state)
            }
            takeHeldFocus()
        }
    }
    /// The stage covers the server list: with a window, or with the controls that wait for one.
    var isShown: Bool { isPresented && (current != nil || isControlsOnly) }
    var keyInputMode: KeyInputMode {
        didSet {
            // Locked modifiers are let go when no key palette is left: the text bar went and the bar does not float.
            if keyInputMode != .text, !keyPalette.isFloating { keyPalette.releaseAll() }
            if keyInputMode == .text, oldValue != .text { textModeEntries += 1 }
            keySurface?.keyInputModeChanged()
        }
    }
    /// How often text mode was entered. The bar still leaving is used again when the user is back at once, and its field has to
    /// know that this is another time (`RemoteTextField.isPutAway`).
    private(set) var textModeEntries = 0
    /// Whether the bar above the window is hidden to give the window the room (`StageView`); a faint button brings it back.
    var isBarHidden = false
    /// The stage is in two halves: the window above the fold, the buttons, the key palette and a panel to type, point or
    /// play with below it (`StageDeck`). A device that types with its own input method comes in with the keyboard drawn there, and
    /// has its text bar again when it leaves.
    var isDeckShown = false {
        didSet {
            guard isDeckShown != oldValue else { return }
            screenKeyboard.releaseAll()
            screenKeyboard.noteHardwareKey()
            // A button that opened or left them has done this already (`press`), which changes nothing then.
            var state = input
            state.layout = oldValue ? .split : .whole
            take(state.moved(to: isDeckShown ? .split : .whole))
            onClientMenusChanged?()
        }
    }
    @ObservationIgnored private var returnsToTextMode = false
    /// The user asked for the two halves (Handheld Mode). They stay when another window comes, and go
    /// when the app starts again; a stage that got too small for them shows them again when it has the room.
    var isSplitRequested = false
    /// The stage has room for two halves and no fold that decides about them; told by `StageView`.
    var canSplit = false {
        didSet { if canSplit != oldValue { onClientMenusChanged?() } }
    }
    /// The stage has room for the keyboard drawn on it, whose layout the "…" menu offers; told by `StageView`.
    var canDrawKeyboard = false {
        didSet { if canDrawKeyboard != oldValue { onClientMenusChanged?() } }
    }
    /// "Headless Mode" (I-72): the server this device's keyboard, trackpad and game pad work while no picture of it is shown;
    /// `HostConnection.controls` decides which of its windows gets the input. Nil while the mode is off.
    private(set) var controlled: HostConnection?
    var isControlsOnly: Bool { controlled != nil }
    /// The window the mode was entered from, which comes back when it ends; nil when it began on the server's screen.
    @ObservationIgnored private weak var controlsOrigin: RemoteSurface?
    /// The keyboard drawn below the fold.
    @ObservationIgnored let screenKeyboard = ScreenKeyboard()

    /// What the stage types, points and plays with, as the three buttons see it. The game pad is remembered per app.
    var input: StageInputState {
        StageInputState(layout: isControlsOnly ? .controls : !isDeckShown ? .whole : canSplit ? .split : .fold,
                        isTyping: keyInputMode == .text, showsGamepad: keyPalette.showsVirtualGamepad, returnsToTyping: returnsToTextMode)
    }

    /// What is below the fold.
    var deckPanel: DeckPanel { DeckPanel(input.panel) }

    /// One of the three buttons, or the menu's row "Handheld Mode".
    func press(_ button: StageInputState.Button) {
        let old = input, new = old.pressing(button)
        guard new != old else {
            // Headless Mode's keyboard is there already: one that was put away comes up again, as on Android.
            if button == .deviceKeyboard, new.isTyping { textModeEntries += 1 }
            return
        }
        screenKeyboard.releaseAll()
        screenKeyboard.noteHardwareKey()
        if new.layout != old.layout { isSplitRequested = new.layout == .split }
        take(new)
    }

    @ObservationIgnored private var lastStop: ContinuousClock.Instant?

    /// The × of the bar. The next window comes under it at once: the second of two quick taps does not end that one too.
    func stopViewing(_ surface: RemoteSurface) {
        let now = ContinuousClock.now
        if let lastStop, now - lastStop < .milliseconds(500) { return }
        lastStop = now
        surface.close()
    }

    private func take(_ state: StageInputState) {
        returnsToTextMode = state.returnsToTyping
        if keyPalette.showsVirtualGamepad != state.showsGamepad { keyPalette.setShowsVirtualGamepad(state.showsGamepad) }
        let mode: KeyInputMode = state.isTyping ? .text : .keys
        if keyInputMode != mode { keyInputMode = mode }
    }

    /// The modifiers of the keyboard below the fold for the fingers on the trackpad: held there, or locked.
    var softPointerModifiers: UInt64 {
        guard isDeckShown else { return 0 }
        return screenKeyboard.input.modifiersForPointer() | keyPalette.latch.lockedFlags
    }

    /// Top of the text bar in global coordinates while it is shown; the window is hidden below it.
    var textBarTop: CGFloat?
    /// The menus of the remote app whose window input goes to.
    let menus = RemoteMenuModel()
    /// The key palette (floating, or on text mode's bar), with the preset of the app whose window input goes to.
    let keyPalette: KeyPaletteController

    /// What the hardware keyboard has shown (a key only a Japanese keyboard has, the character of a symbol key). One for the whole
    /// stage, so that what one window learned is known to the next (I-42): iPadOS does not tell the keyboards apart.
    @ObservationIgnored let keyboardLayoutDetector = KeyboardLayoutDetector()
    /// The keyboard layout setting (`ClientSettings.keyboardLayout`), read at each key press.
    @ObservationIgnored let keyboardLayout: () -> KeyboardLayout
    /// What "Identify Keyboard" found, as a keyboard type (`ClientSettings.identifiedKeyboard`), read at each key press.
    @ObservationIgnored let keyboardIdentified: () -> UInt32?
    @ObservationIgnored private let settings: ClientSettings
    @ObservationIgnored private var keyboardObservers: [any NSObjectProtocol] = []

    /// The layout that applies now (`KeyboardLayout.resolved`): the type told to a Mac server, whether the grave accent position
    /// is 半角/全角, and so on. The one decision that the key translation, the text mode and the hello all ask.
    var resolvedLayout: ResolvedLayout { keyboardLayoutDetector.resolve(layout: keyboardLayout(), identified: keyboardIdentified()) }

    /// The wire code of a hardware key by its HID usage, as `HardwareKeyboard` would send it (what the key shows about the
    /// keyboard is noted first, and the layout that applies decides the grave accent's position).
    func wireKeyCode(forHIDUsage usage: Int, characters: String? = nil) -> UInt16? {
        keyboardLayoutDetector.note(hidUsage: usage, characters: characters)
        return HIDKeyMap.macKeyCode(forHIDUsage: usage, isJIS: resolvedLayout.isJIS)
    }

    /// "Identify Keyboard" should come up by itself: a key of an attached keyboard was pressed, the layout is "Automatic" and
    /// the keyboard was never asked about (`RootView` shows the sheet when nothing else is up).
    var wantsKeyboardIdentification = false
    /// The sheet of "Identify Keyboard" is up: the keys go to it and nowhere else.
    var isKeyboardIdentificationShown = false
    /// The server whose desktop widgets are shown over the stage (G-102), by its `HostConnection.hostKey`; nil when none
    /// are. The keys stay on this device while they are (Esc closes them): what was held is let go when they come
    /// (`RemoteVideoView` sends nothing while they are up, I-62).
    var widgetOverlayHostKey: String? {
        didSet {
            if widgetOverlayHostKey != nil, oldValue == nil {
                keySurface?.canvas.videoView.keyboard.releaseAll()
                screenKeyboard.releaseAll()
            }
            // The menu bar leaves out the remote menus while they are up (`AppDelegate.buildMenu`).
            if (widgetOverlayHostKey == nil) != (oldValue == nil) { UIMenuSystem.main.setNeedsRebuild() }
        }
    }
    /// Three fingers swiped up over a window: `StageMenuModel` shows that server's widgets (or asks to choose them).
    @ObservationIgnored var onWidgetGesture: (() -> Void)?

    /// Asks for "Identify Keyboard" when a key of a keyboard that was never asked about is pressed (`watchForFirstKey`).
    /// Not for the UI tests and the demo window (`-DMNoAutoKeyboardIdentification`): a keyboard on the Mac they run on would
    /// put a sheet over the screens they look at.
    /// A key typed while a sheet or an alert is up does not count (review R4, 2026-12-17): it is typed into that sheet (a host,
    /// a password, the settings' own "Identify Keyboard…"), and a second sheet over it would be refused by UIKit and leave
    /// `menuModel.sheet` set, which keeps the keys from the remote window. The next key once it has gone asks.
    func requestKeyboardIdentificationIfNeeded() {
        guard isKeyboardIdentificationNeeded, !isSomethingPresented else { return }
        wantsKeyboardIdentification = true
    }

    /// A sheet, an alert or a picker is up over the app's screens, whichever view presented it (`RootView`'s own sheets, or a
    /// child view's: Add Server, Unlock).
    var isSomethingPresented: Bool {
        UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.flatMap(\.windows)
            .contains { $0 is StageWindow && $0.rootViewController?.presentedViewController != nil }
    }

    /// A keyboard that was never asked about is attached and the layout is "Automatic". Asked again when the sheet
    /// is about to come up: it may have been answered meanwhile (in the settings, which kept the sheet from showing) or the keyboard
    /// may be gone.
    var isKeyboardIdentificationNeeded: Bool {
        !Self.isAutomaticIdentificationDisabled && settings.keyboardLayout == .automatic && settings.identifiedKeyboard == nil
            && GCKeyboard.coalesced != nil
    }

    private static var isAutomaticIdentificationDisabled: Bool {
        DemoWindow.isRequested || ProcessInfo.processInfo.arguments.contains("-DMNoAutoKeyboardIdentification")
    }

    /// The key remapping rules for the servers of a platform (`ClientSettings.keyRemap`, G-64 / I-44), read at each key press.
    @ObservationIgnored let keyRemapRules: (ServerPlatform) -> [KeyRemapRule]

    init(keyInputMode: KeyInputMode, settings: ClientSettings) {
        self.keyInputMode = keyInputMode
        self.settings = settings
        keyboardLayout = { [settings] in settings.keyboardLayout }
        keyboardIdentified = { [settings] in settings.identifiedKeyboard?.keyboardType }
        keyRemapRules = { [settings] platform in settings.keyRemap.rules(for: platform == .windows ? .windowsServer : .macServer) }
        keyPalette = KeyPaletteController(settings: settings)
        observeKeyboards()
        screenKeyboard.send = { [weak self] event in self?.keySurface?.send(event) }
        screenKeyboard.keepsKeysOnDevice = { [weak self] in self.map { $0.widgetOverlayHostKey != nil || $0.isSomethingPresented } ?? true }
        screenKeyboard.input.onModifierTap = { [weak self] in self?.keyPalette.tap($0) }
        screenKeyboard.input.router.paletteModifiersForPress = { [weak self] in self?.keyPalette.modifiers(adding: 0) ?? 0 }
        screenKeyboard.input.router.heldPaletteModifiers = { [weak self] in self?.keyPalette.latch.lockedFlags ?? 0 }
        screenKeyboard.input.router.remapRules = { [weak self] in
            guard let self else { return [] }
            return keyRemapRules(keySurface?.serverPlatform ?? .macOS)
        }
        keyPalette.gamepad.isEnabled = false
        keyPalette.send = { [weak self] event in self?.keySurface?.send(event) }
        keyPalette.pointerPosition = { [weak self] in self?.keySurface?.pointerPosition }
        // Game controllers (and the on-screen pad) go where keys go, as the keys of the app's profile.
        GamepadMonitor.shared.onChange = { [weak self] state in self?.keyPalette.gamepadChanged(state) }
        GamepadMonitor.shared.start()
    }

    /// What the keys showed is forgotten when a result of "Identify Keyboard" is kept (the finding counts from then on) and when the
    /// keyboards are unplugged; a keyboard that is attached asks for the screen when it was never asked about.
    private func observeKeyboards() {
        let center = NotificationCenter.default
        keyboardObservers.append(center.addObserver(forName: ClientSettings.identifiedKeyboardDidChange, object: settings, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self, self.settings.identifiedKeyboard != nil else { return }
                self.keyboardLayoutDetector.resetEvidence()
            }
        })
        keyboardObservers.append(center.addObserver(forName: .GCKeyboardDidDisconnect, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated {
                if GCKeyboard.coalesced == nil { self?.keyboardLayoutDetector.resetEvidence() }
            }
        })
        keyboardObservers.append(center.addObserver(forName: .GCKeyboardDidConnect, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.watchForFirstKey() }
        })
        watchForFirstKey()
        // A keyboard that says it is Japanese (a key only it has) contradicts a result of ANSI or ISO: the keyboard was changed
        // and iPadOS does not say so, so the result is dropped and the keyboard is asked about again next time.
        keyboardLayoutDetector.onJapaneseKeySeen = { [weak self] in
            guard let self, let record = self.settings.identifiedKeyboard, record == .ansi || record == .iso else { return }
            self.settings.identifiedKeyboard = nil
        }
    }

    /// Asks for "Identify Keyboard" at the first key, not when a keyboard is attached (A-63 / I-59): a mouse with programmable
    /// buttons (Logitech's MX Anywhere 2S) also attaches a keyboard that says it has every key but never sends one, and asking
    /// about it only when it types keeps the sheet for real keyboards. Modifier keys alone do not count. `GCKeyboard` merges
    /// every keyboard into one, so the handler is set again whenever one is connected.
    private func watchForFirstKey() {
        let modifierKeys: Set<GCKeyCode> = [
            .leftControl, .leftShift, .leftAlt, .leftGUI, .rightControl, .rightShift, .rightAlt, .rightGUI,
        ]
        GCKeyboard.coalesced?.keyboardInput?.keyChangedHandler = { [weak self] _, _, keyCode, isPressed in
            guard isPressed, !modifierKeys.contains(keyCode) else { return }
            Task { @MainActor in self?.requestKeyboardIdentificationIfNeeded() }
        }
    }

    /// How a pad is sent as a pad to the window input goes to (G-45), only while the stage is on screen.
    private var presentedGamepadOutput: GamepadOutput? {
        isPresented ? keySurface?.gamepadOutput : nil
    }

    /// `surface` was bound to a stream (when it opened, or again after a reconnect).
    func gamepadOutputChanged(of surface: RemoteSurface) {
        if surface === keySurface { keyPalette.setGamepadOutput(presentedGamepadOutput) }
    }

    /// Floats the app's key palette over the window, or puts it back on the text bar; its locked modifiers are let go when
    /// no bar is left (keys mode).
    func setKeyPaletteFloating(_ isFloating: Bool) {
        keyPalette.setFloating(isFloating)
        if !isFloating, keyInputMode != .text { keyPalette.releaseAll() }
    }

    /// The window on the visible stage is shown; every other open window is in the background (a few frames a second), and
    /// all are not watched at all while the app is in the background (`setStreamActivity`, protocol 24). Dialogs follow
    /// their window on the server, which gives every child its window's activity when it is told the window's: a child
    /// with a stage of its own, or floating over one, then tells its own again (its window comes before it in `surfaces`).
    func updateActivities() {
        var told: Set<ObjectIdentifier> = []
        func isRetold(_ surface: RemoteSurface) -> Bool { surface.parent.map { told.contains(ObjectIdentifier($0)) } ?? false }
        for surface in surfaces {
            let wanted = activity(of: surface, as: surface === current ? .shown : .other)
            if surface.setActivity(wanted, force: isRetold(surface)) { told.insert(ObjectIdentifier(surface)) }
            let childLevel = activity(of: surface, as: surface === current ? .dialog : .other)
            // A dialog of this very window has its level from the server until it needs one of its own (Picture in Picture).
            for child in surface.children where child.parent !== surface || childLevel != wanted || child.hasToldActivity {
                child.setActivity(childLevel, force: isRetold(child))
            }
        }
    }

    private func activity(of surface: RemoteSurface, as place: StageActivity.Place) -> StreamActivity {
        StageActivity.level(viewing: viewing, place: place, isStageVisible: isPresented, isControlsOnly: isControlled(surface))
    }

    func add(_ surface: RemoteSurface) {
        if let parent = surface.parent, !surface.isStaged {
            // Floats over the stage of its window's family that is shown (a menu of a settings window on a stage of its
            // own has the settings window's window as its parent), else over its window.
            let host = current.flatMap { $0 === parent || ($0.isStaged && $0.parent === parent) ? $0 : nil } ?? parent
            surface.overlayHost = host
            host.addChild(surface)
            if host === current { focus(surface) }
            updateActivities()
            return
        }
        if !surfaces.contains(where: { $0 === surface }) {
            // A child with a stage of its own comes after its window and the window's other children.
            if let parent = surface.parent, let index = surfaces.lastIndex(where: { $0 === parent || $0.parent === parent }) {
                surfaces.insert(surface, at: index + 1)
            } else {
                surfaces.append(surface)
            }
        }
        // It comes up while its window's family is shown on the stage (the user's operation there opened it); else it
        // waits in the list: also when the user went back to the server list meanwhile (Codex R12).
        if let parent = surface.parent,
           !isPresented || current.map({ $0 !== parent && $0.parent !== parent }) == true {
            updateActivities()
            return
        }
        // Another server's window waits in the list while the controls work this one.
        if isControlsOnly, !isControlled(surface) {
            updateActivities()
            return
        }
        show(surface)
        // `current` may not have changed (a window opened while another stays): the new one still gets its level.
        updateActivities()
    }

    func show(_ surface: RemoteSurface) {
        let top = surface.stageSurface
        current = top
        focus(top.children.last ?? top)
        isPresented = true
    }

    private func takeHeldFocus() {
        guard isInUse, isFocusPending else { return }
        isFocusPending = false
        keySurface?.takeFocus()
    }

    /// Makes `surface` the window input goes to; the server brings the remote window to the front.
    func focus(_ surface: RemoteSurface) {
        guard keySurface !== surface else { return }
        // Modifiers locked in the bar are let go on the window they were held on.
        screenKeyboard.releaseAll()
        keyPalette.releaseAll()
        let previous = keySurface
        let previousStage = previous?.stageSurface
        let previousApp = keyPalette.appKey
        keySurface = surface
        previous?.didResignKey()
        surface.didBecomeKey()
        let window = surface.appSurface.remoteWindow
        keyPalette.select(app: KeyPaletteLibrary.appKey(bundleID: window.bundleID, appName: window.appName, isDisplay: window.isDisplay),
                          name: window.appName, gamepadOutput: presentedGamepadOutput)
        // Dialog focus keeps the same menu target. Rebuilding here would close a remote menu being loaded (I-29).
        if previousStage !== surface.stageSurface || previousApp != keyPalette.appKey {
            onClientMenusChanged?()
        }
    }

    func remove(_ surface: RemoteSurface) {
        // After the controls the stage goes back to the window the closed one belonged to.
        if controlsOrigin === surface { controlsOrigin = surface.parent }
        if let parent = surface.parent, !surface.isStaged {
            let host = surface.overlayHost ?? parent
            host.removeChild(surface)
            if keySurface === surface { focus(host) }
            return
        }
        guard let index = surfaces.firstIndex(where: { $0 === surface }) else { return }
        surfaces.remove(at: index)
        // Children floating over a child's stage go back over their window, and take its activity: the stage they were
        // on may have been in the background while their window is the one shown (review c31532d..09b174a, agy R13).
        if let parent = surface.parent {
            for child in surface.children {
                surface.removeChild(child)
                child.overlayHost = parent
                parent.addChild(child)
                _ = child.setActivity(activity(of: parent, as: parent === current ? .dialog : .other))
            }
        }
        guard current === surface else { return }
        screenKeyboard.releaseAll()
        keyPalette.releaseAll()
        current = nil
        keySurface = nil
        keyPalette.select(app: nil, name: "", gamepadOutput: nil)
        surface.didResignKey()
        onClientMenusChanged?()
        // The controls go to the window `HostConnection.controls` opens or shows next.
        if isControlsOnly { return }
        // Back to the window a child came from; never to a child of a window that is closing with it.
        let remaining = surfaces.filter { $0.parent !== surface }
        let parent = remaining.first { $0 === surface.parent }
        let next = parent ?? (remaining.isEmpty ? nil : remaining[min(index, remaining.count - 1)])
        guard let next else { return isPresented = false }
        // The server list stays when the window was closed there; `present` goes on with this one.
        if isPresented { show(next) } else { current = next.stageSurface }
    }

    // MARK: Headless Mode

    func isControlled(_ surface: RemoteSurface) -> Bool { controlled.map { $0.hostKey == surface.hostKey } ?? false }

    /// Only the controls from now on: on the window that is on the stage, or, from the server's screen, on what the server says
    /// another client shows.
    func enterControlsOnly(_ connection: HostConnection) {
        guard controlled == nil, connection.state == .connected else { return }
        let shown = isPresented ? current.flatMap { $0.hostKey == connection.hostKey ? $0 : nil } : nil
        let origin = shown?.appSurface
        screenKeyboard.releaseAll()
        keyPalette.releaseAll()
        controlsOrigin = shown
        controlled = connection
        // The cursor goes over a window's dialogs as they lie on the server, those that had a stage of their own too.
        for child in surfaces where child.isStaged && child.hostKey == connection.hostKey { float(child) }
        if let origin { show(origin) } else { clear() }
        isPresented = true
        updateActivities()
        connection.startControlsOnly(showing: origin?.windowID) { [weak self] in self?.controlsOnlyEnded() }
        onClientMenusChanged?()
    }

    func leaveControlsOnly() { controlled?.endControlsOnly() }

    /// A message over the controls stops the input: what they hold is let go of.
    func releaseControls() {
        screenKeyboard.releaseAll()
        keyPalette.releaseAll()
    }

    /// The mode is over: the user left it, or the connection is gone.
    private func controlsOnlyEnded() {
        guard controlled != nil else { return }
        screenKeyboard.releaseAll()
        keyPalette.releaseAll()
        controlled = nil
        let origin = controlsOrigin
        controlsOrigin = nil
        // The children that have a stage of their own get it back, those that came meanwhile too.
        for child in surfaces.flatMap(\.children) where child.isStageDue { putOnStage(child) }
        let shown = [origin, origin?.parent].compactMap { $0 }.first { wanted in surfaces.contains { $0 === wanted } }
        if isPresented, let shown { show(shown) } else { isPresented = false }
        updateActivities()
        surfaces.forEach { $0.fitToStage() }
        onClientMenusChanged?()
    }

    /// No window is on the stage; the windows stay open.
    private func clear() {
        let previous = keySurface
        current = nil
        keySurface = nil
        keyPalette.select(app: nil, name: "", gamepadOutput: nil)
        previous?.didResignKey()
    }

    /// A child with a stage of its own floats over its window from now on, and so do those that floated over it.
    private func float(_ child: RemoteSurface) {
        guard let parent = child.parent else { return }
        surfaces.removeAll { $0 === child }
        child.children.forEach { $0.stagedHost = child }
        child.floatOverWindow()
        for surface in [child] + child.children {
            child.removeChild(surface)
            surface.overlayHost = parent
            parent.addChild(surface)
        }
    }

    /// The other way round: the child has a stage of its own after its window's, with what floated over it before.
    private func putOnStage(_ child: RemoteSurface) {
        guard let parent = child.parent, let index = surfaces.lastIndex(where: { $0 === parent || $0.parent === parent }) else { return }
        (child.overlayHost ?? parent).removeChild(child)
        child.standOnStage()
        surfaces.insert(child, at: index + 1)
        for surface in parent.children where surface.stagedHost === child {
            parent.removeChild(surface)
            surface.stagedHost = nil
            surface.overlayHost = child
            child.addChild(surface)
        }
    }

    /// The stage comes back from the server list, with a window on it.
    func present() {
        if keySurface == nil, let surface = current ?? surfaces.last { show(surface) } else { isPresented = true }
    }

    func showNext() { step(by: 1) }
    func showPrevious() { step(by: -1) }

    private func step(by offset: Int) {
        guard !surfaces.isEmpty, !isControlsOnly else { return }
        let index = current.flatMap { current in surfaces.firstIndex { $0 === current } } ?? 0
        show(surfaces[(index + offset + surfaces.count) % surfaces.count])
    }
}

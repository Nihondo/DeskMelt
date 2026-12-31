import DMClient
import DMGamepad
import DMInput
import Foundation
import Observation

/// The key palette: which preset it shows (the one remembered for the remote app whose window input goes to), whether it
/// floats over the window (`FloatingKeyPalette`, remembered per app too) or rides on text mode's bar (`TextInputBar`), and
/// the state of its modifiers (`ModifierLatch`). Keys go to the window input goes to; a locked modifier is let go on
/// that window before input moves to another window, when no bar is shown any more and when the stage goes.
///
/// It also chooses the game controller profile of that app (`GamepadProfile`, remembered with the preset) and lets go of
/// what the pad holds whenever it lets go of the modifiers. Where the server can show a virtual controller (G-45) the
/// app can get the pad as a pad instead ("Send as Game Controller", remembered per app, never chosen automatically).
@MainActor @Observable
final class KeyPaletteController {
    private(set) var latch = ModifierLatch()
    /// The app the preset is remembered for (`KeyPaletteLibrary.appKey`), nil while no window takes input.
    private(set) var appKey: String?
    private(set) var appName = ""
    /// The way to send the pad as a pad to the window input goes to; nil while the stage is not on screen or the
    /// window's server has no virtual controller.
    var gamepadOutput: GamepadOutput? { route.output }

    @ObservationIgnored let settings: ClientSettings
    /// Sends to the window input goes to.
    @ObservationIgnored var send: ((InputEvent) -> Void)?
    /// Sends what the text field holds, so that a key never overtakes text typed before it.
    @ObservationIgnored var flushComposedText: (() -> Void)?
    /// Where the pointer last was in the window input goes to (`RemotePointerInput.focusPosition`): mouse actions act there.
    @ObservationIgnored var pointerPosition: (() -> NormalizedPoint?)?

    /// Which way game controllers and the on-screen pad go to the app input goes to (keys of its profile, or a pad):
    /// the same rule as the Mac client's (`GamepadAppRoute`).
    @ObservationIgnored private let route: GamepadAppRoute
    /// Sends the pad as the keys of the app's profile to the window input goes to.
    var gamepad: GamepadKeySender { route.sender }

    init(settings: ClientSettings) {
        self.settings = settings
        route = GamepadAppRoute(settings: settings)
        gamepad.send = { [weak self] event in self?.send?(event) }
        gamepad.pointerPosition = { [weak self] in self?.pointerPosition?() }
        // Modifiers locked in the palette apply to the pad's keys too.
        gamepad.baseModifiers = { [weak self] in self?.latch.lockedFlags ?? 0 }
    }

    /// The preset of the app (the standard one when none is remembered).
    var preset: KeyPalettePreset {
        settings.keyPaletteLibrary.preset(forApp: appKey ?? "")
    }

    var presets: [KeyPalettePreset] { settings.keyPaletteLibrary.presets }

    var touchMode: TouchMode {
        settings.keyPaletteLibrary.touchMode(forApp: appKey ?? "", default: settings.touchMode)
    }

    /// Whether the app's bar floats over the window instead of riding on the text bar.
    var isFloating: Bool {
        appKey.map { settings.keyPaletteLibrary.isFloating(forApp: $0) } ?? false
    }

    /// Remembers for the app whether its bar floats (`WindowStage.setKeyPaletteFloating` lets go of the modifiers when no
    /// bar is left).
    func setFloating(_ isFloating: Bool) {
        guard let appKey else { return }
        settings.keyPaletteLibrary.setFloating(isFloating, forApp: appKey, appName: appName)
    }

    /// Input went to a window of this app, which takes the pad as a pad through `gamepadOutput`.
    func select(app: String?, name: String, gamepadOutput: GamepadOutput?) {
        appKey = app
        appName = name
        route.select(appKey: app, appName: name, output: gamepadOutput)
    }

    /// The window input goes to was bound to another stream (a reconnect), or the stage came or went.
    func setGamepadOutput(_ output: GamepadOutput?) {
        route.setOutput(output)
    }

    /// Whether the server of the window input goes to can show the pad as a game controller.
    var canSendControllerDirectly: Bool { route.canSendAsController }

    /// Whether the app gets the pad as a game controller instead of keys.
    var sendsControllerDirectly: Bool { route.sendsAsController }

    /// "Send as Game Controller", remembered for the app.
    func setSendsControllerDirectly(_ isOn: Bool) { route.setSendsAsController(isOn) }

    /// The game controller profile of the app (the default one when none is remembered).
    var gamepadProfile: GamepadProfile { route.profile }

    var gamepadProfiles: [GamepadProfile] { route.profiles }

    /// The profile chosen for the app's game controllers, remembered for the app.
    func chooseGamepadProfile(_ profileID: UUID) { route.choose(profileID) }

    /// The pad changed: sent with the app's profile as it is now (it may have been edited meanwhile).
    func gamepadChanged(_ state: GamepadState) { route.changed(state) }

    /// Whether the on-screen game pad is shown over the app's windows.
    var showsVirtualGamepad: Bool {
        appKey.map { settings.keyPaletteLibrary.showsVirtualGamepad(forApp: $0) } ?? false
    }

    func setShowsVirtualGamepad(_ isShown: Bool) {
        guard let appKey else { return }
        settings.keyPaletteLibrary.setShowsVirtualGamepad(isShown, forApp: appKey, appName: appName)
    }

    /// The preset chosen in the bar, remembered for the app.
    func choose(_ presetID: UUID) {
        guard let appKey else { return }
        settings.keyPaletteLibrary.assign(presetID, toApp: appKey, appName: appName)
    }

    func press(_ key: KeyPaletteKey) {
        switch key.kind {
        case .modifier(let modifier):
            latch.tap(modifier, at: ProcessInfo.processInfo.systemUptime).forEach { send?($0) }
        case .key(let keyCode, let modifiers):
            flushComposedText?()
            sendKey(keyCode, modifiers: latch.apply(to: modifiers))
        case .text(let text):
            flushComposedText?()
            // Text is typed as it is; a modifier that was to apply once does not wait for a later key.
            _ = latch.apply(to: 0)
            send?(.text(text))
        case .mouse(let action):
            flushComposedText?()
            // Where the pointer last was, else the middle of the window; the bar's modifiers apply (⇧-click).
            let position = pointerPosition?() ?? NormalizedPoint(x: 0.5, y: 0.5)
            action.events(at: position, modifiers: latch.apply(to: 0)).forEach { send?($0) }
        }
    }

    /// A modifier tapped on the keyboard below the fold, as on the palette.
    func tap(_ modifier: KeyPaletteModifier) {
        latch.tap(modifier, at: ProcessInfo.processInfo.systemUptime).forEach { send?($0) }
    }

    /// A modifier was double-tapped as one gesture: it stays down.
    func lock(_ modifier: KeyPaletteModifier) {
        latch.lock(modifier).forEach { send?($0) }
    }

    /// A character typed on the software keyboard while a modifier other than Shift applies is sent as that shortcut
    /// (⌃ then "c" is ⌃C). Returns whether it was; otherwise it is ordinary text.
    func typed(_ text: String) -> Bool {
        guard latch.makesShortcuts, text.count == 1, let character = text.first,
              let key = ANSIKeyCharacters.key(for: character) else { return false }
        sendKey(key.keyCode, modifiers: latch.apply(to: key.needsShift ? ModifierKey.shiftMask : 0))
        return true
    }

    /// The modifiers of a key from the software or hardware keyboard (Delete, Return, Tab, the arrows) with the bar's.
    func modifiers(adding modifiers: UInt64) -> UInt64 {
        latch.apply(to: modifiers)
    }

    /// Lets go of what the game pad holds and of the locked modifiers on the window input goes to, and forgets the
    /// modifiers that were to apply once.
    func releaseAll() {
        gamepad.releaseAll()
        latch.releaseAll().forEach { send?($0) }
    }

    private func sendKey(_ keyCode: UInt16, modifiers: UInt64) {
        send?(.key(keyCode: keyCode, isDown: true, isRepeat: false, modifiers: modifiers))
        send?(.key(keyCode: keyCode, isDown: false, isRepeat: false, modifiers: modifiers))
    }
}

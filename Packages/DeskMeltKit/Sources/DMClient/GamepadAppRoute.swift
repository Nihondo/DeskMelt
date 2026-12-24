import DMGamepad
import DMInput
import DMProtocol
import Foundation
import Observation

/// Which way the game controllers go to the remote app input is on (G-44, G-45, L): as the keys of the app's profile
/// (`GamepadKeySender`), or as a pad through `GamepadOutput` where the server can show a virtual controller ("Send as
/// Game Controller"). The profile and that choice are remembered per remote app in `KeyPaletteLibrary`, the same app on
/// every server, and never chosen automatically (many games take keys). The Mac client (`GamepadForwarder`) and the
/// iPad (`KeyPaletteController`) each own one and add only what is theirs: who may use it, and what else to release.
@MainActor @Observable
public final class GamepadAppRoute {
    /// The app input goes to (`KeyPaletteLibrary.appKey`), nil while no window takes input.
    public private(set) var appKey: String?
    public private(set) var appName = ""
    /// The way to send the pad as a pad to the window input goes to; nil while its server has no virtual controller.
    public private(set) var output: GamepadOutput?

    /// Sends the pad as keys; its `send`, `pointerPosition` and `baseModifiers` are set by the owner.
    @ObservationIgnored public let sender: GamepadKeySender
    @ObservationIgnored private let settings: ClientSettings

    public init(settings: ClientSettings, sender: GamepadKeySender = GamepadKeySender()) {
        self.settings = settings
        self.sender = sender
    }

    /// The app's key (as `KeyPaletteLibrary` remembers it) of `window`: a dialog belongs to its parent's app.
    public static func key(of window: WindowInfo) -> String {
        KeyPaletteLibrary.appKey(bundleID: window.bundleID, appName: window.appName, isDisplay: window.isDisplay)
    }

    /// Input went to a window of the app `appKey` (nil: none), which takes the pad as a pad through `output`.
    public func select(appKey: String?, appName: String, output: GamepadOutput?) {
        self.appKey = appKey
        self.appName = appName
        if output != self.output { self.output = output }
        sender.setProfile(profile)
        applyRoute()
    }

    /// The window input goes to was bound to another stream (a reconnect), or the stage came or went.
    public func setOutput(_ output: GamepadOutput?) {
        if output != self.output { self.output = output }
        applyRoute()
    }

    /// No window takes input: what the pad holds is let go on it, and the pad is no pad any more.
    public func clear() {
        sender.releaseAll()
        sender.removeDirectOutput()
        appKey = nil
        appName = ""
        output = nil
    }

    /// Whether the server of the window input goes to can show the pad as a game controller.
    public var canSendAsController: Bool { output != nil }

    /// Whether the app gets the pad as a game controller instead of keys.
    public var sendsAsController: Bool {
        output != nil && settings.keyPaletteLibrary.sendsControllerDirectly(forApp: appKey ?? "")
    }

    /// "Send as Game Controller", remembered for the app input goes to.
    public func setSendsAsController(_ isOn: Bool) {
        guard let appKey else { return }
        settings.keyPaletteLibrary.setSendsControllerDirectly(isOn, forApp: appKey, appName: appName)
        applyRoute()
    }

    /// Whether the app of `window` is to get the pad as a game controller (a Dock proxy's menu asks while no window
    /// takes input).
    public func sendsAsController(for window: WindowInfo) -> Bool {
        settings.keyPaletteLibrary.sendsControllerDirectly(forApp: Self.key(of: window))
    }

    /// Remembers it for the app of `window`, and applies it at once when that app is the one input goes to.
    public func setSendsAsController(_ isOn: Bool, for window: WindowInfo) {
        let key = Self.key(of: window)
        settings.keyPaletteLibrary.setSendsControllerDirectly(isOn, forApp: key, appName: window.appName)
        if key == appKey { applyRoute() }
    }

    /// The profile of the app input goes to (the default one when none is remembered).
    public var profile: GamepadProfile {
        settings.keyPaletteLibrary.gamepadProfile(forApp: appKey ?? "")
    }

    public var profiles: [GamepadProfile] { settings.keyPaletteLibrary.gamepadProfiles }

    /// The profile chosen for the app input goes to, remembered for it.
    public func choose(_ profileID: UUID) {
        guard let appKey else { return }
        settings.keyPaletteLibrary.assignGamepadProfile(profileID, toApp: appKey, appName: appName)
        sender.setProfile(profile)
    }

    /// The profile of the app `window` belongs to.
    public func profile(for window: WindowInfo) -> GamepadProfile {
        settings.keyPaletteLibrary.gamepadProfile(forApp: Self.key(of: window))
    }

    /// Remembers `profileID` for the app of `window`, and uses it at once when that app is the one input goes to.
    public func choose(_ profileID: UUID, for window: WindowInfo) {
        let key = Self.key(of: window)
        settings.keyPaletteLibrary.assignGamepadProfile(profileID, toApp: key, appName: window.appName)
        if key == appKey { sender.setProfile(profile) }
    }

    /// The pad changed: sent with the app's profile as it is now (it may have been edited meanwhile).
    public func changed(_ state: GamepadState) {
        sender.setProfile(profile)
        sender.update(state)
    }

    /// As a pad the states go straight from the monitor to the connection; as keys they come through `changed`.
    private func applyRoute() {
        sender.setDirectOutput(sendsAsController ? output : nil)
    }
}

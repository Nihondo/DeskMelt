import DMClient
import DMGamepad
import DMInput
import DMProtocol
import Foundation
import Observation

/// Game controllers the Mac recognizes, sent to the key remote window as the keys of its app's profile (G-44). Attached
/// and detached with the keyboard (`KeyboardForwarder`) by `RemoteWindowController`; what the pad holds is let go on
/// the window it was held on before input moves to another one. The route (keys or pad, the profile, remembered per
/// remote app with the key palette's presets) is `GamepadAppRoute`, shared with the iPad; this adds who owns it.
///
/// Where the server can show a virtual controller (G-45, `GamepadOutput`), an app can get the pad as a pad instead:
/// "Send as Game Controller", remembered per app too and never chosen automatically, since many games take keys.
@MainActor @Observable
final class GamepadForwarder {
    static let shared = GamepadForwarder()

    @ObservationIgnored private let route = GamepadAppRoute(settings: .shared)
    @ObservationIgnored private var owner: ObjectIdentifier?

    /// The app of the key remote window (`KeyPaletteLibrary.appKey`), nil while no remote window is key.
    var appKey: String? { route.appKey }
    var appName: String { route.appName }
    /// The key window's way to send the pad as a pad; nil while its server has no virtual controller.
    var output: GamepadOutput? { route.output }

    private init() {
        GamepadMonitor.shared.onChange = { [weak self] state in self?.changed(state) }
        GamepadMonitor.shared.start()
    }

    /// The key window's app's profile (the default one when none is remembered).
    var profile: GamepadProfile { route.profile }

    var profiles: [GamepadProfile] { route.profiles }

    /// Starts sending to `sink`, the input of a window of the app `window` belongs to (a dialog's parent), or as a pad
    /// through `output` when the app is to get one. The pad's clicks and wheel act at `pointer` in that window (G-97),
    /// in its middle while that is nil.
    func attach(owner: AnyObject, window: WindowInfo, output: GamepadOutput?,
                pointer: @escaping () -> NormalizedPoint?, sink: @escaping (InputEvent) -> Void) {
        // Let go on the old window where it was held, before the new window's sink and pointer take over.
        route.sender.releaseAll()
        self.owner = ObjectIdentifier(owner)
        route.sender.send = sink
        route.sender.pointerPosition = pointer
        route.select(appKey: GamepadAppRoute.key(of: window), appName: window.appName, output: output)
    }

    /// The window of `owner` was bound to another stream (a reconnect), which sends the pad as a pad through `output`.
    func setOutput(_ output: GamepadOutput?, owner: AnyObject) {
        guard self.owner == ObjectIdentifier(owner) else { return }
        route.setOutput(output)
    }

    /// Stops sending if `owner` is still the one attached, letting go of what the pad holds on its window.
    func detach(owner: AnyObject) {
        guard self.owner == ObjectIdentifier(owner) else { return }
        route.clear()
        self.owner = nil
        route.sender.send = nil
        route.sender.pointerPosition = nil
    }

    /// Whether the key window's server can show the pad as a game controller.
    var canSendAsController: Bool { route.canSendAsController }

    /// Whether the key window's app gets the pad as a game controller instead of keys.
    var sendsAsController: Bool { route.sendsAsController }

    /// "Send as Game Controller" chosen in the Remote menu, remembered for the key window's app.
    func setSendsAsController(_ isOn: Bool) { route.setSendsAsController(isOn) }

    /// Whether the app `window` belongs to is to get the pad as a game controller (a Dock proxy's menu, as
    /// `profile(for:)`).
    func sendsAsController(for window: WindowInfo) -> Bool { route.sendsAsController(for: window) }

    /// Remembers it for the app `window` belongs to, and applies it at once when that app is the attached one.
    func setSendsAsController(_ isOn: Bool, for window: WindowInfo) { route.setSendsAsController(isOn, for: window) }

    /// The profile chosen in the Remote menu, remembered for the key window's app.
    func choose(_ profileID: UUID) { route.choose(profileID) }

    /// The profile of the app `window` belongs to. A Dock proxy's menu asks for it while no remote window is key
    /// (opening that menu deactivates DeskMelt, so `appKey` is nil then).
    func profile(for window: WindowInfo) -> GamepadProfile { route.profile(for: window) }

    /// Remembers `profileID` for the app `window` belongs to, and uses it at once when that app is the attached one.
    func choose(_ profileID: UUID, for window: WindowInfo) { route.choose(profileID, for: window) }

    private func changed(_ state: GamepadState) {
        guard owner != nil else { return }
        route.changed(state)
    }
}

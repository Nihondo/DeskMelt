import DMGamepad
import DMInput
import DMProtocol
import Foundation
import Testing
@testable import DMClient

/// The route the Mac client and the iPad share (L): the profile and "Send as Game Controller" are remembered per
/// remote app, the pad goes as a pad only where the server has a virtual controller, and clearing lets go.
@MainActor @Suite struct GamepadAppRouteTests {
    private func makeRoute() -> (GamepadAppRoute, ClientSettings) {
        let defaults = UserDefaults(suiteName: "GamepadAppRouteTests-\(UUID().uuidString)")!
        let settings = ClientSettings(defaults: defaults)
        let route = GamepadAppRoute(settings: settings, sender: GamepadKeySender(monitor: GamepadMonitor()))
        return (route, settings)
    }

    private func window(_ bundleID: String, name: String = "App") -> WindowInfo {
        WindowInfo(windowID: 1, processID: 1, bundleID: bundleID, appName: name, title: "", frame: .zero)
    }

    @Test func theProfileIsRememberedPerAppAndOtherAppsKeepTheDefault() {
        let (route, _) = makeRoute()
        let other = GamepadProfile.builtIns.first { $0 != route.profile } ?? .arrowKeys
        route.select(appKey: "a", appName: "A", output: nil)
        let before = route.profile
        route.choose(other.id)
        #expect(route.profile.id == other.id)
        route.select(appKey: "b", appName: "B", output: nil)
        #expect(route.profile == before)
        route.select(appKey: "a", appName: "A", output: nil)
        #expect(route.profile.id == other.id)
    }

    @Test func nothingIsChosenWithoutAnAppOrWhileTheServerHasNoController() {
        let (route, _) = makeRoute()
        route.choose(UUID())
        route.setSendsAsController(true)
        #expect(route.appKey == nil)
        route.select(appKey: "a", appName: "A", output: nil)
        route.setSendsAsController(true)
        #expect(!route.canSendAsController)
        #expect(!route.sendsAsController)
    }

    @Test func aWindowsAppIsKeyedLikeThePalette() {
        let info = window("com.example.app", name: "Example")
        #expect(GamepadAppRoute.key(of: info) == KeyPaletteLibrary.appKey(bundleID: "com.example.app", appName: "Example", isDisplay: false))
    }

    @Test func chooseForAWindowAppliesAtOnceOnlyWhenThatAppIsTheCurrentOne() {
        let (route, _) = makeRoute()
        let info = window("com.example.app", name: "Example")
        let other = GamepadProfile.builtIns.first { $0 != route.profile } ?? .arrowKeys
        route.choose(other.id, for: info)
        #expect(route.profile(for: info).id == other.id)
        #expect(route.profile.id != other.id)
        route.select(appKey: GamepadAppRoute.key(of: info), appName: "Example", output: nil)
        #expect(route.profile.id == other.id)
    }
}

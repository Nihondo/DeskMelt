import DMProtocol
import Foundation
import Testing
@testable import DMClient

@MainActor @Suite struct AppListHistoryTests {
    private func defaults() -> UserDefaults { UserDefaults(suiteName: "AppListHistoryTests.\(UUID())")! }
    private func app(_ bundleID: String, name: String = "App") -> LaunchableApp {
        LaunchableApp(bundleID: bundleID, name: name, isRunning: false, isInDock: true)
    }

    @Test func sortOrdersBehaveAsExpected() {
        let history = AppListHistoryStore(defaults: defaults())
        let input = [app("z", name: "Zebra"), app("b", name: "banana"), app("a", name: "Apple"), app("c", name: "apple")]

        // Registered order keeps original order
        #expect(history.sorted(input, by: .registered, hostKey: "s").map(\.bundleID) == ["z", "b", "a", "c"])

        // AppName order is case-insensitive
        #expect(history.sorted(input, by: .appName, hostKey: "s").map(\.bundleID) == ["a", "c", "b", "z"])

        // LastOpened: records move app to front in recent order; unrecorded keep input order
        history.record(bundleID: "b", hostKey: "s")
        history.record(bundleID: "z", hostKey: "s")
        #expect(history.sorted(input, by: .lastOpened, hostKey: "s").map(\.bundleID) == ["z", "b", "a", "c"])

        history.record(bundleID: "a", hostKey: "s")
        #expect(history.sorted(input, by: .lastOpened, hostKey: "s").map(\.bundleID) == ["a", "z", "b", "c"])
    }

    @Test func persistenceAndForget() {
        let defaults = defaults()
        let history = AppListHistoryStore(defaults: defaults)
        history.record(bundleID: "app1", hostKey: "s1")
        history.record(bundleID: "app2", hostKey: "s2")

        let loaded = AppListHistoryStore(defaults: defaults)
        #expect(loaded.sorted([app("app1", name: "1"), app("appX", name: "X")], by: .lastOpened, hostKey: "s1").map(\.bundleID) == ["app1", "appX"])

        loaded.forget(hostKey: "s1")
        #expect(loaded.sorted([app("appX", name: "X"), app("app1", name: "1")], by: .lastOpened, hostKey: "s1").map(\.bundleID) == ["appX", "app1"])
    }

    @Test func limitsEvictOldestHistory() {
        let defaults = defaults()
        let history = AppListHistoryStore(defaults: defaults)
        for i in 0...100 {
            history.record(bundleID: "app\(i)", hostKey: "s")
        }
        #expect(history.entries.count == 100)
        #expect(history.entries.first?.bundleID == "app100")
        #expect(history.entries.last?.bundleID == "app1")
    }

    @Test func settingsDefaultsAndPersistence() {
        let defaults = defaults()
        let settings = ClientSettings(defaults: defaults)
        #expect(settings.appListSortOrder == .registered)
        settings.appListSortOrder = .lastOpened
        #expect(ClientSettings(defaults: defaults).appListSortOrder == .lastOpened)
        settings.appListSortOrder = .appName
        #expect(ClientSettings(defaults: defaults).appListSortOrder == .appName)
    }
}

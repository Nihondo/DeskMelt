import DMProtocol
import Foundation
import Testing
@testable import DMClient

@MainActor @Suite struct WindowListHistoryTests {
    private func defaults() -> UserDefaults { UserDefaults(suiteName: "WindowListHistoryTests.\(UUID())")! }
    private func window(_ id: UInt32, app: String = "App", title: String = "") -> WindowInfo {
        WindowInfo(windowID: id, processID: 1, bundleID: nil, appName: app, title: title, frame: .zero)
    }

    @Test func cardScalePersistsAndBoundsInvalidSettings() {
        let defaults = defaults()
        let settings = ClientSettings(defaults: defaults)
        #expect(settings.windowCardScale == 1)
        settings.windowCardScale = 1.5
        #expect(ClientSettings(defaults: defaults).windowCardScale == 1.5)
        for (input, expected) in [(0.1, 0.5), (9.0, 2.0), (Double.nan, 1.0), (Double.infinity, 1.0)] {
            settings.windowCardScale = input
            #expect(settings.windowCardScale == expected)
            #expect(ClientSettings(defaults: defaults).windowCardScale == expected)
            defaults.set(input, forKey: "windowCardScale")
            #expect(ClientSettings(defaults: defaults).windowCardScale == expected)
        }
        defaults.set("broken", forKey: "windowCardScale")
        #expect(ClientSettings(defaults: defaults).windowCardScale == 1)
    }

    @Test func sortsTitlesAppsTiesAndDisplaysWithoutChangingCatalog() {
        let history = WindowListHistoryStore(defaults: defaults())
        var display = window(99, app: "Z", title: "Screen")
        display.displayID = 1
        let input = [window(4, app: "B", title: "A"), display, window(3, app: "A", title: "B"),
                     window(2, app: "A", title: "B"), window(1, app: "A"), window(5, app: "日本語", title: "あ")]
        #expect(history.sorted(input, by: .appName, hostKey: "s", instanceID: nil).map(\.windowID) == [99, 1, 2, 3, 4, 5])
        #expect(history.sorted(input, by: .name, hostKey: "s", instanceID: nil).map(\.windowID) == [99, 1, 4, 2, 3, 5])
        #expect(input.map(\.windowID) == [4, 99, 3, 2, 1, 5])
        #expect(history.sorted(input.filter { $0.title == "B" }, by: .name, hostKey: "s", instanceID: nil).map(\.windowID) == [2, 3])
    }

    @Test func recencySurvivesRenameAndReloadButNotIdentityChange() {
        let defaults = defaults(), instance = UUID()
        let history = WindowListHistoryStore(defaults: defaults)
        history.record(window(1), hostKey: "s", instanceID: instance)
        history.record(window(2), hostKey: "s", instanceID: instance)
        history.record(window(1), hostKey: "s", instanceID: instance)
        #expect(history.entries.count == 2)
        let loaded = WindowListHistoryStore(defaults: defaults)
        loaded.begin(hostKey: "s", instanceID: instance)
        let input = [window(2), window(1, title: "Renamed"), window(3)]
        #expect(loaded.sorted(input, by: .lastOpened, hostKey: "s", instanceID: instance).map(\.windowID) == [1, 2, 3])
        var reused = window(1); reused.processID = 2
        #expect(loaded.sorted([reused, window(2)], by: .lastOpened, hostKey: "s", instanceID: instance).map(\.windowID) == [2, 1])
        loaded.begin(hostKey: "s", instanceID: UUID())
        #expect(loaded.entries.isEmpty)
    }

    @Test func limitsEvictOldestHistoryNotCards() throws {
        let defaults = defaults()
        var history = WindowListHistoryStore(defaults: defaults)
        let instance = UUID()
        for id in 0...100 { history.record(window(UInt32(id)), hostKey: "s", instanceID: instance) }
        #expect(history.entries.count == 100)
        #expect(history.entries.last?.windowID == 1)
        history.record(window(1), hostKey: "s", instanceID: instance)
        history.record(window(101), hostKey: "s", instanceID: instance)
        #expect(history.entries.first?.windowID == 101)
        #expect(!history.entries.contains { $0.windowID == 2 })
        let cards = (0...101).map { window(UInt32($0)) }
        #expect(history.sorted(cards, by: .lastOpened, hostKey: "s", instanceID: instance).count == 102)
        // Seed the other servers in one write; hundreds of synchronous preferences writes would
        // starve unrelated main-actor network tests of their timeout budget.
        let otherServers = (1...9).flatMap { host in
            (0..<100).map { id in
                WindowListHistoryStore.Entry(hostKey: "s\(host)", instanceID: instance, windowID: UInt32(id), processID: 1)
            }
        }
        defaults.set(try JSONEncoder().encode(otherServers + history.entries), forKey: WindowListHistoryStore.key)
        history = WindowListHistoryStore(defaults: defaults)
        #expect(history.entries.count == 1_000)
        let oldest = history.entries.last!
        history.record(window(1), hostKey: "extra", instanceID: instance)
        #expect(history.entries.count == 1_000)
        #expect(!history.entries.contains(oldest))
    }

    @Test func readingBoundsAndDeduplicatesHistory() throws {
        let defaults = defaults(), instance = UUID()
        let entries = (0..<1_212).map { i in
            WindowListHistoryStore.Entry(hostKey: "s\(i / 101)", instanceID: instance, windowID: UInt32(i), processID: 1)
        }
        defaults.set(try JSONEncoder().encode([entries[0]] + entries), forKey: WindowListHistoryStore.key)
        let history = WindowListHistoryStore(defaults: defaults)
        #expect(history.entries.count == 1_000)
        #expect(history.entries.filter { $0.hostKey == "s0" }.count == 100)
        #expect(history.entries.first == entries.first)
    }

    @Test func legacyCorruptionForgetAndSettingsAreIsolated() {
        let defaults = defaults(), instance = UUID()
        let history = WindowListHistoryStore(defaults: defaults)
        history.record(window(1), hostKey: "legacy", instanceID: nil)
        history.record(window(2), hostKey: "other", instanceID: instance)
        #expect(WindowListHistoryStore(defaults: defaults).entries.count == 1)
        history.begin(hostKey: "legacy", instanceID: nil)
        #expect(history.entries.count == 1)
        history.forget(hostKey: "other")
        #expect(WindowListHistoryStore(defaults: defaults).entries.isEmpty)
        let settings = ClientSettings(defaults: defaults)
        settings.windowListSortOrder = .lastOpened
        #expect(ClientSettings(defaults: defaults).windowListSortOrder == .lastOpened)
        defaults.set(Data("broken".utf8), forKey: WindowListHistoryStore.key)
        #expect(WindowListHistoryStore(defaults: defaults).entries.isEmpty)
        #expect(ClientSettings(defaults: defaults).windowListSortOrder == .lastOpened)
        defaults.set("future-value", forKey: "windowListSortOrder")
        #expect(ClientSettings(defaults: defaults).windowListSortOrder == .appName)
    }
}

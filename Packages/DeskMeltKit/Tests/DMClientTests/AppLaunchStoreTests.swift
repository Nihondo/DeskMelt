import Foundation
import Testing
@testable import DMClient

@MainActor
struct AppLaunchStoreTests {
    @Test func persistentKeysSeparateServersAndSurviveAppRenames() throws {
        let suite = "AppLaunchTests.\(UUID())"
        let defaults = try #require(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let store = AppLaunchStore(defaults: defaults)
        let a = try #require(store.register(serverID: "mac:47800", bundleID: "app.note", name: "メモ"))
        let renamed = try #require(store.register(serverID: "mac:47800", bundleID: "app.note", name: "Notes"))
        let b = try #require(store.register(serverID: "pc:47800", bundleID: "app.note", name: "Notes"))
        #expect(a.id == renamed.id)
        #expect(a.id != b.id)
        let loaded = AppLaunchStore(defaults: defaults)
        #expect(loaded.target(key: a.id)?.name == "Notes")
        loaded.forget(serverID: "mac:47800")
        #expect(AppLaunchStore(defaults: defaults).target(key: a.id) == nil)
        #expect(loaded.target(key: b.id) == b)
        #expect(loaded.register(serverID: "mac:1", bundleID: "", name: "Unknown") == nil)
    }

    @Test func corruptAndUnknownVersionDocumentsDoNotResolveTargets() throws {
        let suite = "AppLaunchTests.\(UUID())"
        let defaults = try #require(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        for json in ["broken", "{\"version\":2,\"targets\":[]}"] {
            defaults.set(Data(json.utf8), forKey: "appLaunchTargets")
            #expect(AppLaunchStore(defaults: defaults).targets.isEmpty)
        }
    }

    @Test func urlsContainOnlyTheKeyAndRejectOtherActions() throws {
        let key = UUID()
        let target = AppLaunchTarget(id: key, serverID: "pc:47800", bundleID: "app.note", name: "Notes")
        #expect(AppLaunchTarget.key(from: target.url) == key)
        for text in ["https://launch/\(key)", "deskmelt://other/\(key)", "deskmelt://launch/\(key)?code=secret",
                     "deskmelt://launch/\(key)/extra", "deskmelt://launch/bad", "deskmelt://user@launch/\(key)"] {
            let url = try #require(URL(string: text))
            #expect(AppLaunchTarget.key(from: url) == nil)
        }
        #expect(!target.url.absoluteString.contains(target.serverID))
        #expect(!target.url.absoluteString.contains(target.bundleID))
    }
}

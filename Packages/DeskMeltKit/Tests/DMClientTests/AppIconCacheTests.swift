import Foundation
import os
import Testing
@testable import DMClient

@Suite struct AppIconCacheTests {
    /// A folder of its own for each test, removed afterwards by `cleanUp`.
    private func makeRoot() -> URL {
        FileManager.default.temporaryDirectory.appending(path: "AppIconCacheTests-\(UUID().uuidString)", directoryHint: .isDirectory)
    }

    private func cleanUp(_ root: URL) {
        try? FileManager.default.removeItem(at: root)
    }

    private func pngFiles(in root: URL) -> [String] {
        ((try? FileManager.default.contentsOfDirectory(atPath: root.path)) ?? []).filter { $0.hasSuffix(".png") }
    }

    /// A clock that moves one second at each reading, so that "least recently used" is unambiguous.
    private func ticking() -> @Sendable () -> Date {
        let seconds = OSAllocatedUnfairLock(initialState: 1_000_000)
        return { Date(timeIntervalSince1970: TimeInterval(seconds.withLock { value in value += 1; return value })) }
    }

    private func icon(_ name: String) -> Data { Data("png:\(name)".utf8) }

    @Test func iconsComeBackAfterARestart() async {
        let root = makeRoot()
        defer { cleanUp(root) }
        let cache = AppIconCache(root: root)
        cache.store(icon("safari"), bundleID: "com.apple.Safari", hostKey: "imac:47800")
        cache.store(icon("mail"), bundleID: "com.apple.mail", hostKey: "imac:47800")
        cache.store(icon("other"), bundleID: "com.apple.Safari", hostKey: "m4:47800")
        await cache.flush()
        // Another instance, as after launching the client again.
        let reopened = AppIconCache(root: root)
        let icons = await reopened.load(hostKey: "imac:47800").mapValues(\.png)
        #expect(icons == ["com.apple.Safari": icon("safari"), "com.apple.mail": icon("mail")])
        #expect(await reopened.load(hostKey: "m4:47800").mapValues(\.png) == ["com.apple.Safari": icon("other")])
        #expect(await reopened.load(hostKey: "unknown:1").isEmpty)
    }

    @Test func aBundleIDThatIsNotAFileNameIsKept() async {
        let root = makeRoot()
        defer { cleanUp(root) }
        let cache = AppIconCache(root: root)
        let ids = [#"C:\Program Files\Tool\tool.exe"#, "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App", "../../escape", "日本語/アプリ"]
        for id in ids { cache.store(icon(id), bundleID: id, hostKey: "pc:47800") }
        await cache.flush()
        let icons = await AppIconCache(root: root).load(hostKey: "pc:47800").mapValues(\.png)
        #expect(Set(icons.keys) == Set(ids))
        #expect(ids.allSatisfy { icons[$0] == icon($0) })
        // Nothing went outside the folder.
        let parent = root.deletingLastPathComponent()
        #expect(!FileManager.default.fileExists(atPath: parent.appending(path: "escape").path))
    }

    @Test func storingAgainReplacesTheIconAndItsFile() async {
        let root = makeRoot()
        defer { cleanUp(root) }
        let cache = AppIconCache(root: root)
        cache.store(icon("v1"), bundleID: "app", hostKey: "h:1")
        cache.store(icon("v2"), bundleID: "app", hostKey: "h:1")
        await cache.flush()
        #expect(await cache.load(hostKey: "h:1").mapValues(\.png) == ["app": icon("v2")])
        #expect(pngFiles(in: root).count == 1)
    }

    @Test func removeAndForgetDeleteTheirFilesOnly() async {
        let root = makeRoot()
        defer { cleanUp(root) }
        let cache = AppIconCache(root: root)
        cache.store(icon("a"), bundleID: "a", hostKey: "h:1")
        cache.store(icon("b"), bundleID: "b", hostKey: "h:1")
        cache.store(icon("c"), bundleID: "c", hostKey: "g:2")
        await cache.flush()
        cache.remove(bundleID: "a", hostKey: "h:1")
        cache.remove(bundleID: "missing", hostKey: "h:1")
        await cache.flush()
        #expect(await cache.load(hostKey: "h:1").mapValues(\.png) == ["b": icon("b")])
        #expect(pngFiles(in: root).count == 2)
        cache.forget(hostKey: "h:1")
        await cache.flush()
        #expect(await AppIconCache(root: root).load(hostKey: "h:1").isEmpty)
        #expect(await AppIconCache(root: root).load(hostKey: "g:2").mapValues(\.png) == ["c": icon("c")])
        #expect(pngFiles(in: root).count == 1)
    }

    @Test func theOldestGoFirstWhenAServerHasTooMany() async {
        let root = makeRoot()
        defer { cleanUp(root) }
        let cache = AppIconCache(root: root, clock: ticking(), perServerLimit: 3, totalLimit: 100)
        for id in ["a", "b", "c", "d"] { cache.store(icon(id), bundleID: id, hostKey: "h:1") }
        cache.store(icon("other"), bundleID: "a", hostKey: "g:2")
        await cache.flush()
        #expect(await cache.load(hostKey: "h:1").mapValues(\.png) == ["b": icon("b"), "c": icon("c"), "d": icon("d")])
        #expect(await cache.load(hostKey: "g:2").mapValues(\.png) == ["a": icon("other")], "another server has its own limit")
        #expect(pngFiles(in: root).count == 4)
    }

    @Test func loadingCountsAsUsing() async {
        let root = makeRoot()
        defer { cleanUp(root) }
        let cache = AppIconCache(root: root, clock: ticking(), perServerLimit: 100, totalLimit: 2)
        cache.store(icon("x"), bundleID: "x", hostKey: "h:1")
        cache.store(icon("y"), bundleID: "y", hostKey: "h:2")
        await cache.flush()
        // "x" was stored first, but used last: "y" is the oldest now.
        _ = await cache.load(hostKey: "h:1")
        cache.store(icon("z"), bundleID: "z", hostKey: "h:3")
        await cache.flush()
        #expect(await cache.load(hostKey: "h:1").mapValues(\.png) == ["x": icon("x")])
        #expect(await cache.load(hostKey: "h:2").isEmpty)
        #expect(await cache.load(hostKey: "h:3").mapValues(\.png) == ["z": icon("z")])
    }

    @Test func theLeastRecentlyUsedGoFirstWhenThereAreTooManyInAll() async {
        let root = makeRoot()
        defer { cleanUp(root) }
        let cache = AppIconCache(root: root, clock: ticking(), perServerLimit: 100, totalLimit: 4)
        cache.store(icon("1"), bundleID: "1", hostKey: "a:1")
        cache.store(icon("2"), bundleID: "2", hostKey: "b:1")
        cache.store(icon("3"), bundleID: "3", hostKey: "a:1")
        cache.store(icon("4"), bundleID: "4", hostKey: "b:1")
        cache.store(icon("5"), bundleID: "5", hostKey: "c:1")
        cache.store(icon("6"), bundleID: "6", hostKey: "c:1")
        await cache.flush()
        #expect(await cache.load(hostKey: "a:1").mapValues(\.png) == ["3": icon("3")])
        #expect(await cache.load(hostKey: "b:1").mapValues(\.png) == ["4": icon("4")])
        #expect(await cache.load(hostKey: "c:1").count == 2)
        #expect(pngFiles(in: root).count == 4)
    }

    @Test func leftoversOfAnInterruptedWriteAreTidiedUp() async throws {
        let root = makeRoot()
        defer { cleanUp(root) }
        let cache = AppIconCache(root: root)
        cache.store(icon("kept"), bundleID: "kept", hostKey: "h:1")
        cache.store(icon("lost"), bundleID: "lost", hostKey: "h:1")
        await cache.flush()
        // One icon's file disappears (the system emptied the caches), and a file nobody names is left behind.
        let index = try JSONDecoder().decode([String: [String: AppIconCache.Entry]].self, from: Data(contentsOf: root.appending(path: "index.json")))
        try FileManager.default.removeItem(at: root.appending(path: try #require(index["h:1"]?["lost"]).file))
        try icon("stray").write(to: root.appending(path: "stray.png"))
        let reopened = AppIconCache(root: root)
        #expect(await reopened.load(hostKey: "h:1").mapValues(\.png) == ["kept": icon("kept")])
        #expect(pngFiles(in: root).count == 1)
    }

    @Test func anIndexThatNamesAFileOutsideTheFolderIsIgnored() async throws {
        let root = makeRoot()
        defer { cleanUp(root) }
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        let outside = root.deletingLastPathComponent().appending(path: "outside-\(UUID().uuidString).png")
        try icon("secret").write(to: outside)
        defer { try? FileManager.default.removeItem(at: outside) }
        let entry = AppIconCache.Entry(file: "../" + outside.lastPathComponent, lastUsed: 1)
        try JSONEncoder().encode(["h:1": ["app": entry]]).write(to: root.appending(path: "index.json"))
        #expect(await AppIconCache(root: root).load(hostKey: "h:1").isEmpty)
        #expect(FileManager.default.fileExists(atPath: outside.path), "a file outside is never deleted")
    }

    @Test func anUnreadableIndexIsAnEmptyCacheThatStillWorks() async throws {
        let root = makeRoot()
        defer { cleanUp(root) }
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        try Data("not json".utf8).write(to: root.appending(path: "index.json"))
        let cache = AppIconCache(root: root)
        #expect(await cache.load(hostKey: "h:1").isEmpty)
        cache.store(icon("a"), bundleID: "a", hostKey: "h:1")
        await cache.flush()
        #expect(await AppIconCache(root: root).load(hostKey: "h:1").mapValues(\.png) == ["a": icon("a")])
    }

    @Test func theDateOfTheAppIsKeptWithTheIconAndReplacedWithIt() async {
        let root = makeRoot()
        defer { cleanUp(root) }
        let cache = AppIconCache(root: root)
        cache.store(icon("dated"), bundleID: "dated", hostKey: "h:1", modifiedAt: 1_700_000_000)
        cache.store(icon("undated"), bundleID: "undated", hostKey: "h:1")
        cache.store(icon("changed"), bundleID: "changed", hostKey: "h:1", modifiedAt: 1)
        cache.store(icon("changed"), bundleID: "changed", hostKey: "h:1", modifiedAt: 2)
        await cache.flush()
        let icons = await AppIconCache(root: root).load(hostKey: "h:1")
        #expect(icons["dated"] == AppIconCache.Icon(png: icon("dated"), modifiedAt: 1_700_000_000))
        #expect(icons["undated"] == AppIconCache.Icon(png: icon("undated"), modifiedAt: nil))
        #expect(icons["changed"]?.modifiedAt == 2)
    }

    @Test func anIndexWrittenBeforeDatesWereKeptStillLoads() async throws {
        let root = makeRoot()
        defer { cleanUp(root) }
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        try icon("old").write(to: root.appending(path: "A.png"))
        let json = #"{"h:1":{"app":{"file":"A.png","lastUsed":5}}}"#
        try Data(json.utf8).write(to: root.appending(path: "index.json"))
        #expect(await AppIconCache(root: root).load(hostKey: "h:1") == ["app": AppIconCache.Icon(png: icon("old"), modifiedAt: nil)])
    }

    @Test func emptyAndOversizedIconsAreNotKept() async {
        let root = makeRoot()
        defer { cleanUp(root) }
        let cache = AppIconCache(root: root)
        cache.store(Data(), bundleID: "empty", hostKey: "h:1")
        cache.store(Data(count: AppIconCache.largestIcon + 1), bundleID: "huge", hostKey: "h:1")
        cache.store(icon("x"), bundleID: "", hostKey: "h:1")
        await cache.flush()
        #expect(await cache.load(hostKey: "h:1").isEmpty)
        #expect(pngFiles(in: root).isEmpty)
    }
}

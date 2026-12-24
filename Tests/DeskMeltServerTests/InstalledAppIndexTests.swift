import Foundation
import Testing

/// The bundle identifier of an app that a notification banner names (M-40): found among the installed apps by every
/// name the app goes by, and not looked up again at every miss.
struct InstalledAppIndexTests {
    /// A folder with the given apps (folder name without `.app` → `Info.plist` entries), removed by the caller.
    private func makeFolder(_ apps: [String: [String: Any]]) throws -> URL {
        let folder = FileManager.default.temporaryDirectory.appending(path: "InstalledAppIndexTests-\(UUID().uuidString)")
        for (name, info) in apps {
            let contents = folder.appending(path: "\(name).app/Contents")
            try FileManager.default.createDirectory(at: contents, withIntermediateDirectories: true)
            let data = try PropertyListSerialization.data(fromPropertyList: info, format: .xml, options: 0)
            try data.write(to: contents.appending(path: "Info.plist"))
        }
        return folder
    }

    @Test func findsAnAppByItsFolderNameAndItsDisplayName() throws {
        let folder = try makeFolder([
            "Fake Editor": ["CFBundleIdentifier": "test.fake.editor", "CFBundleDisplayName": "フェイクエディタ"],
            "Other": ["CFBundleIdentifier": "test.other", "CFBundleName": "Other Name"],
        ])
        defer { try? FileManager.default.removeItem(at: folder) }
        let index = InstalledAppIndex(folders: [folder])
        #expect(index.bundleID(forAppNamed: "Fake Editor") == "test.fake.editor")
        #expect(index.bundleID(forAppNamed: "フェイクエディタ") == "test.fake.editor")
        #expect(index.bundleID(forAppNamed: "Other Name") == "test.other")
        #expect(index.bundleID(forAppNamed: "Missing") == nil)
        #expect(index.bundleID(forAppNamed: "") == nil)
    }

    @Test func skipsABundleWithoutAnIdentifier() throws {
        let folder = try makeFolder(["Broken": ["CFBundleName": "Broken"]])
        defer { try? FileManager.default.removeItem(at: folder) }
        #expect(InstalledAppIndex(folders: [folder]).bundleID(forAppNamed: "Broken") == nil)
    }

    @Test func theFirstFolderKeepsAName() throws {
        let first = try makeFolder(["Same": ["CFBundleIdentifier": "test.first"]])
        let second = try makeFolder(["Same": ["CFBundleIdentifier": "test.second"]])
        defer {
            try? FileManager.default.removeItem(at: first)
            try? FileManager.default.removeItem(at: second)
        }
        #expect(InstalledAppIndex(folders: [first, second]).bundleID(forAppNamed: "Same") == "test.first")
    }

    @Test func aMissReadsTheFoldersAgainOnlyAfterTheRefreshInterval() throws {
        let folder = try makeFolder([:])
        defer { try? FileManager.default.removeItem(at: folder) }
        let index = InstalledAppIndex(folders: [folder], refreshInterval: 60)
        let start = Date()
        #expect(index.bundleID(forAppNamed: "Late", now: start) == nil)
        // The app is installed after the first reading.
        let contents = folder.appending(path: "Late.app/Contents")
        try FileManager.default.createDirectory(at: contents, withIntermediateDirectories: true)
        let data = try PropertyListSerialization.data(fromPropertyList: ["CFBundleIdentifier": "test.late"], format: .xml, options: 0)
        try data.write(to: contents.appending(path: "Info.plist"))
        #expect(index.bundleID(forAppNamed: "Late", now: start.addingTimeInterval(10)) == nil)
        #expect(index.bundleID(forAppNamed: "Late", now: start.addingTimeInterval(61)) == "test.late")
    }

    @Test func findsASystemAppByItsFinderName() {
        // Terminal exists on every Mac; its name in the language of the machine is the Finder's name for it.
        let index = InstalledAppIndex()
        let name = FileManager.default.displayName(atPath: "/System/Applications/Utilities/Terminal.app")
        let displayName = name.hasSuffix(".app") ? String(name.dropLast(4)) : name
        #expect(index.bundleID(forAppNamed: displayName) == "com.apple.Terminal")
    }
}

import XCTest

/// `DockApps.modificationDate(of:)`, the date the app list gives a client to compare its kept icon with (G-46).
final class DockAppsTests: XCTestCase {
    private var root: URL!

    override func setUpWithError() throws {
        root = FileManager.default.temporaryDirectory.appending(path: "DockAppsTests-\(UUID().uuidString)", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
    }

    override func tearDownWithError() throws {
        try? FileManager.default.removeItem(at: root)
    }

    private func makeApp(infoPlistDate: Date?, folderDate: Date) throws -> URL {
        let app = root.appending(path: "Test.app", directoryHint: .isDirectory)
        let contents = app.appending(path: "Contents", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: contents, withIntermediateDirectories: true)
        if let infoPlistDate {
            let plist = contents.appending(path: "Info.plist")
            try Data("<plist/>".utf8).write(to: plist)
            try FileManager.default.setAttributes([.modificationDate: infoPlistDate], ofItemAtPath: plist.path)
        }
        try FileManager.default.setAttributes([.modificationDate: folderDate], ofItemAtPath: app.path)
        return app
    }

    func testTheDateIsThatOfInfoPlistNotOfTheBundleFolder() throws {
        // Replacing a file inside a bundle leaves the folder's date: the plist's is what moves with an update.
        let app = try makeApp(infoPlistDate: Date(timeIntervalSince1970: 1_700_000_000), folderDate: Date(timeIntervalSince1970: 1_000_000_000))
        XCTAssertEqual(DockApps.modificationDate(of: app), 1_700_000_000)
    }

    func testWithoutInfoPlistTheFolderDateIsUsed() throws {
        let app = try makeApp(infoPlistDate: nil, folderDate: Date(timeIntervalSince1970: 1_600_000_000))
        XCTAssertEqual(DockApps.modificationDate(of: app), 1_600_000_000)
    }

    func testAnAppThatIsNotThereHasNoDate() {
        XCTAssertNil(DockApps.modificationDate(of: root.appending(path: "Missing.app")))
    }
}

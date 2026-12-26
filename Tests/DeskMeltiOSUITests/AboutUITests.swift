import XCTest

final class AboutUITests: XCTestCase {
    override func setUp() {
        continueAfterFailure = false
    }

    /// Settings › About shows the version and protocol; with `DM_SCREENSHOT_DIR` set it also leaves a screenshot there,
    /// to look at the app icon (it was blank on a phone and a tablet because the picture was looked up as a catalog name).
    @MainActor
    func testAboutShowsVersionAndLeavesScreenshot() throws {
        let app = XCUIApplication()
        app.launchInEnglish()
        let settings = app.buttons["Settings"]
        XCTAssertTrue(settings.waitForExistence(timeout: 5))
        settings.tap()
        let about = app.buttons["About"]
        XCTAssertTrue(about.waitForExistence(timeout: 5))
        about.tap()
        let version = app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH 'Version '")).firstMatch
        XCTAssertTrue(version.waitForExistence(timeout: 5))
        // The App Store requires the policy to be within easy reach in the app.
        XCTAssertTrue(app.descendants(matching: .any)["Privacy Policy"].firstMatch.waitForExistence(timeout: 5))
        if let directory = ProcessInfo.processInfo.environment["DM_SCREENSHOT_DIR"] {
            try XCUIScreen.main.screenshot().pngRepresentation.write(to: URL(fileURLWithPath: directory).appendingPathComponent("about.png"))
        }
    }
}

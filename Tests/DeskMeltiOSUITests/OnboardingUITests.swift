import XCTest

/// The welcome tutorial (G-76, I-53, five pages since G-80 / I-55): it opens at launch, pages through to "Add Server…", and "Don't show this again" keeps it
/// closed at the next launch. Settings › General offers it again.
final class OnboardingUITests: XCTestCase {
    override func setUp() {
        continueAfterFailure = false
    }

    private func launch(_ app: XCUIApplication, extra: [String] = []) {
        app.launchArguments = ["-AppleLanguages", "(en)", "-AppleLocale", "en_US", "-DMNoAutoKeyboardIdentification"] + extra
        app.launch()
    }

    @MainActor
    func testTheTutorialPagesThroughAndStaysClosedOnceTurnedOff() {
        let app = XCUIApplication()
        launch(app, extra: ["-showWelcomeOnLaunch", "YES"])
        XCTAssertTrue(app.staticTexts["Welcome to DeskMelt"].waitForExistence(timeout: 8), "the tutorial opens at launch")
        for _ in 0..<4 { app.buttons["WelcomeNext"].tap() }
        XCTAssertTrue(app.buttons["WelcomeAddServer"].waitForExistence(timeout: 3), "the last page offers Add Server…")
        XCTAssertTrue(app.staticTexts["Toolbar"].exists, "the stage's last page explains the toolbar (G-80)")
        XCTAssertTrue(app.otherElements["WelcomeToolbarPicture"].exists, "with a picture of its buttons")
        XCTAssertFalse(app.buttons["WelcomeNext"].exists)
        app.buttons["WelcomeBack"].tap()
        XCTAssertTrue(app.buttons["WelcomeNext"].waitForExistence(timeout: 3))
        app.buttons["WelcomeNext"].tap()
        let toggle = app.switches["WelcomeDontShowAgain"]
        XCTAssertTrue(toggle.exists)
        toggle.switches.firstMatch.tap()
        app.buttons["WelcomeFinish"].tap()
        XCTAssertTrue(app.staticTexts["Welcome to DeskMelt"].waitForNonExistence(timeout: 5), "Close closes it")

        app.terminate()
        launch(app)
        XCTAssertTrue(app.buttons["Settings"].firstMatch.waitForExistence(timeout: 8))
        XCTAssertFalse(app.staticTexts["Welcome to DeskMelt"].exists, "turned off, it does not open at launch")

        // Settings › General opens it again and shows the switch turned off.
        app.buttons["Settings"].firstMatch.tap()
        app.buttons["General"].firstMatch.tap()
        let showTutorial = app.buttons["ShowTutorial"]
        for _ in 0..<6 where !showTutorial.isHittable { app.swipeUp() }
        XCTAssertEqual(app.switches["ShowTutorialAtLaunch"].value as? String, "0")
        showTutorial.tap()
        XCTAssertTrue(app.staticTexts["Welcome to DeskMelt"].waitForExistence(timeout: 5), "Show Tutorial… opens it")
        // Put back for the other tests of this simulator.
        app.switches["WelcomeDontShowAgain"].switches.firstMatch.tap()
        app.buttons["WelcomeClose"].tap()
    }

    /// On an iPhone held sideways the toolbar page is taller than the sheet: the page scrolls and its buttons and "Don't
    /// show this again" stay in sight. The page's text is the catalog's Japanese one (it was shown in English while the
    /// code's sentence differed from the catalog's key, 2026-12-05).
    @MainActor
    func testTheToolbarPageKeepsItsButtonsInSightSidewaysAndIsTranslated() {
        let app = XCUIApplication()
        app.launchArguments = ["-AppleLanguages", "(ja)", "-AppleLocale", "ja_JP", "-DMNoAutoKeyboardIdentification",
                               "-showWelcomeOnLaunch", "YES"]
        XCUIDevice.shared.orientation = .landscapeLeft
        defer { XCUIDevice.shared.orientation = .portrait }
        app.launch()
        let next = app.buttons["WelcomeNext"]
        XCTAssertTrue(next.waitForExistence(timeout: 8))
        for _ in 0..<4 {
            XCTAssertTrue(next.isHittable, "Next is in sight on every page")
            next.tap()
        }
        let addServer = app.buttons["WelcomeAddServer"]
        XCTAssertTrue(addServer.waitForExistence(timeout: 3))
        XCTAssertTrue(addServer.isHittable)
        XCTAssertTrue(app.buttons["WelcomeFinish"].isHittable)
        XCTAssertTrue(app.switches["WelcomeDontShowAgain"].isHittable)
        let toolbarText = NSPredicate(format: "label BEGINSWITH %@", "ツールバーのボタンで")
        XCTAssertTrue(app.staticTexts.matching(toolbarText).firstMatch.exists, "the toolbar page is in Japanese")
        let screenshot = XCTAttachment(screenshot: app.screenshot())
        screenshot.lifetime = .keepAlways
        add(screenshot)
        app.buttons["WelcomeFinish"].tap()
    }
}

import XCTest

/// "Identify Keyboard" (I-47): the settings show what was found, and the page asks for the keys. The keys themselves come from a
/// hardware keyboard (the Comet, `docs/plan/keyboard-identification-20261124.md`), which a UI test cannot press.
final class KeyboardIdentificationUITests: XCTestCase {
    override func setUp() {
        continueAfterFailure = false
    }

    @MainActor
    func testTheSettingsOpenTheQuestionAndCancelLeavesWhatWasFound() {
        let app = XCUIApplication()
        app.launchInEnglish()
        let settings = app.buttons["Settings"]
        XCTAssertTrue(settings.waitForExistence(timeout: 5))
        settings.tap()
        app.buttons["Keyboard"].tap()
        XCTAssertTrue(app.staticTexts["Connected Keyboard"].waitForExistence(timeout: 5))
        let identify = app.buttons["Identify Keyboard…"].firstMatch
        XCTAssertTrue(identify.waitForExistence(timeout: 5))
        identify.tap()
        let prompt = app.staticTexts["KeyboardIdentificationPrompt"]
        XCTAssertTrue(prompt.waitForExistence(timeout: 5))
        XCTAssertTrue(prompt.label.contains("immediately to the right of the Shift key"), prompt.label)
        // Opened from the settings, the page does not say why: nobody is surprised by it (only a sheet that came up by itself does).
        XCTAssertFalse(app.staticTexts["KeyboardIdentificationWhy"].exists)
        // Cancel goes back to the page, which says what it said before.
        app.buttons["Cancel"].tap()
        XCTAssertTrue(app.staticTexts["Connected Keyboard"].waitForExistence(timeout: 5))
    }

    /// The layout is chosen from thumbnails (graphical settings): tapping one selects it, and the page keeps the choice; the
    /// pictures of the ⌘ keys and of the asked-for key are on their pages.
    @MainActor
    func testTheLayoutThumbnailsSelectAndTheFiguresAreShown() {
        let app = XCUIApplication()
        app.launchInEnglish()
        let settings = app.buttons["Settings"]
        XCTAssertTrue(settings.waitForExistence(timeout: 5))
        settings.tap()
        app.buttons["Keyboard"].tap()
        let ansi = app.buttons["KeyboardLayout-ansi"]
        XCTAssertTrue(ansi.waitForExistence(timeout: 5))
        for layout in ["automatic", "jis", "ansi", "iso"] {
            XCTAssertTrue(app.buttons["KeyboardLayout-\(layout)"].exists, layout)
        }
        ansi.tap()
        XCTAssertTrue(ansi.isSelected)
        XCTAssertFalse(app.buttons["KeyboardLayout-jis"].isSelected)
        app.buttons["KeyboardLayout-jis"].tap()
        XCTAssertTrue(app.buttons["KeyboardLayout-jis"].isSelected)
        XCTAssertFalse(ansi.isSelected)
        // The ⌘ keys: the picture follows the switch.
        // The page scrolls: the rows below the cards are brought into view first.
        let commandKeys = app.descendants(matching: .any)["CommandKeysFigure"]
        for _ in 0..<6 where !commandKeys.exists { app.swipeUp() }
        XCTAssertTrue(commandKeys.exists)
        // The key that is asked for is drawn on the identification page.
        let identify = app.buttons["Identify Keyboard…"].firstMatch
        for _ in 0..<6 where !identify.isHittable { app.swipeDown() }
        identify.tap()
        XCTAssertTrue(app.staticTexts["KeyboardIdentificationPrompt"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.descendants(matching: .any)["KeyboardIdentificationFigure"].exists)
    }

    /// The other choices that are pictures (graphical settings): tapping a card selects it and leaves the others unselected.
    @MainActor
    func testTheOtherChoicesAreThumbnailsToo() {
        let app = XCUIApplication()
        app.launchInEnglish()
        let settings = app.buttons["Settings"]
        XCTAssertTrue(settings.waitForExistence(timeout: 5))
        settings.tap()
        func select(_ page: String, _ identifier: String, count: Int) {
            app.buttons[page].tap()
            let last = app.buttons["\(identifier)-\(count - 1)"]
            let first = app.buttons["\(identifier)-0"]
            // The cards are tall: scroll the page until the ones that are asked for are on the screen.
            for _ in 0..<6 where !(last.exists && last.isHittable && first.isHittable) { app.swipeUp() }
            XCTAssertTrue(last.waitForExistence(timeout: 5) && last.isHittable, identifier)
            last.tap()
            XCTAssertTrue(last.isSelected, identifier)
            XCTAssertFalse(first.isSelected, identifier)
            first.tap()
            XCTAssertTrue(first.isSelected, identifier)
            app.navigationBars.buttons.firstMatch.tap()
        }
        select("General", "Sound", count: 3)
        select("General", "CloseButton", count: 2)
        select("General", "VideoQuality", count: 3)
        select("Display", "WindowSize", count: 2)
        select("Statistics", "StatisticsStyle", count: 2)
        select("Statistics", "StatisticsCorner", count: 4)
        select("Touch", "DefaultTouch", count: 2)
    }

    /// A profile of the user's own has a controller to tap: a tap on a control of the picture opens the choice of its key, whose title
    /// is that control's name (the small stick directions are picked by the nearest control, `GamepadLocator.control(atX:y:)`).
    @MainActor
    func testTappingAControlOnTheControllerOpensItsKeyChoice() {
        let app = XCUIApplication()
        app.launchInEnglish()
        let settings = app.buttons["Settings"]
        XCTAssertTrue(settings.waitForExistence(timeout: 5))
        settings.tap()
        // The profiles are on the Game Controller page (G-95).
        let gamepad = app.buttons["Game Controller"].firstMatch
        for _ in 0..<6 where !gamepad.isHittable { app.swipeUp() }
        gamepad.tap()
        // A built-in profile cannot be changed: it is copied first, and the copy has the picture.
        let builtIn = app.buttons["WASD"].firstMatch
        for _ in 0..<6 where !builtIn.exists || !builtIn.isHittable { app.swipeUp() }
        builtIn.tap()
        XCTAssertFalse(app.descendants(matching: .any)["GamepadPicker"].exists, "a built-in profile has no picture to tap")
        // The button is under the 24 rows: scroll the page until it is there.
        let duplicate = app.buttons["Duplicate"]
        for _ in 0..<12 where !(duplicate.exists && duplicate.isHittable) { app.swipeUp() }
        duplicate.tap()
        app.navigationBars.buttons.firstMatch.tap()
        let copy = app.buttons["Copy of WASD"].firstMatch
        for _ in 0..<6 where !copy.exists || !copy.isHittable { app.swipeUp() }
        copy.tap()
        let picker = app.descendants(matching: .any)["GamepadPicker"]
        XCTAssertTrue(picker.waitForExistence(timeout: 5))
        // The A button is at (122, 53) of the 160 × 100 grid.
        picker.coordinate(withNormalizedOffset: CGVector(dx: 122.0 / 160.0, dy: 53.0 / 100.0)).tap()
        XCTAssertTrue(app.navigationBars["A"].waitForExistence(timeout: 5), "the key choice of the A button opens")
    }
}

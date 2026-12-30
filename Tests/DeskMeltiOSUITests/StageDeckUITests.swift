import XCTest

/// The stage in two halves, on the demo window: an iPad that lies flat in portrait (`-DMLaidFlat`, since the simulator
/// does not move), and the fold of an iPhone Duo (`-DMFolded`).
final class StageDeckUITests: XCTestCase {
    private var app: XCUIApplication!
    private var canvas: XCUIElement!

    @MainActor
    private func launch(_ arguments: [String]) throws {
        try XCTSkipUnless(UIDevice.current.userInterfaceIdiom == .pad, "An iPhone's screen is too small for two halves")
        XCUIDevice.shared.orientation = .portrait
        app = XCUIApplication()
        app.launchArguments = ["-DMDemoWindow", "-windowSizeMode", "fit", "-touchMode", "oneFingerScroll", "-keyboardLayout", "jis"] + arguments
        app.launchInEnglish()
        canvas = app.otherElements["RemoteCanvas"]
        XCTAssertTrue(canvas.waitForExistence(timeout: 5))
    }

    @MainActor
    private func element(_ identifier: String) -> XCUIElement {
        app.descendants(matching: .any).matching(identifier: identifier).firstMatch
    }

    @MainActor
    private var log: String { app.staticTexts["InputLog"].label }

    @MainActor
    private func waitForLog(_ text: String) -> Bool {
        let predicate = NSPredicate(format: "label CONTAINS %@", text)
        return XCTWaiter.wait(for: [XCTNSPredicateExpectation(predicate: predicate, object: app.staticTexts["InputLog"])], timeout: 4) == .completed
    }

    @MainActor
    private func assertHalves(file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertTrue(element("DeckTrackpad").waitForExistence(timeout: 5), file: file, line: line)
        for identifier in ["StageServers", "WindowSwitcher", "WindowOptions", "KeyPresets", "ScreenKey.04", "DeckTrackpad"] {
            XCTAssertGreaterThanOrEqual(element(identifier).frame.minY, canvas.frame.maxY, identifier, file: file, line: line)
        }
        XCTAssertFalse(element("StageKeyboard").exists, file: file, line: line)
    }

    @MainActor
    func testAnIPadLyingFlatShowsAnIPhoneDuo() throws {
        try launch(["-DMLaidFlat", "-laidFlatLayout", "duoSize"])
        assertHalves()
        // About 11 cm wide, not the whole screen.
        XCTAssertLessThan(canvas.frame.width, app.frame.width - 100)
    }

    @MainActor
    func testNothingChangesWhileTheSettingIsOff() throws {
        try launch(["-DMLaidFlat", "-laidFlatLayout", "off"])
        XCTAssertTrue(app.buttons["StageKeyboard"].waitForExistence(timeout: 5))
        XCTAssertFalse(element("DeckTrackpad").exists)
    }

    @MainActor
    func testKeysAndTrackpadBelowTheFold() throws {
        try launch(["-DMFolded"])
        assertHalves()
        element("ScreenKey.04").tap()
        XCTAssertTrue(waitForLog("key 0 down"), log)
        XCTAssertTrue(waitForLog("key 0 up"), log)
        // A tapped Shift applies to the next key.
        element("ScreenKey.E1").tap()
        element("ScreenKey.05").tap()
        XCTAssertTrue(waitForLog("key 11 down ⇧"), log)
        // 英数, a key of the JIS keyboard, and F1 through fn.
        element("ScreenKey.91").tap()
        XCTAssertTrue(waitForLog("key 102 down"), log)
        element("ScreenKey.00").tap()
        element("ScreenKey.1E").tap()
        XCTAssertTrue(waitForLog("key 122 down"), log)

        let pad = element("DeckTrackpad")
        pad.coordinate(withNormalizedOffset: CGVector(dx: 0.3, dy: 0.5))
            .press(forDuration: 0.05, thenDragTo: pad.coordinate(withNormalizedOffset: CGVector(dx: 0.6, dy: 0.6)))
        XCTAssertTrue(waitForLog("move"), log)
        XCTAssertFalse(log.contains("down left"), log)
        sleep(1)
        pad.tap()
        XCTAssertTrue(waitForLog("down left 1, up left 1"), log)
        pad.twoFingerTap()
        XCTAssertTrue(waitForLog("down right 1, up right 1"), log)
    }

    @MainActor
    func testTheKeyboardsKindIsChosenOnItsButton() throws {
        try launch(["-DMFolded", "-screenKeyboardStyle", "windows"])
        assertHalves()
        // 半角/全角 and 変換, keys of a Japanese PC.
        element("ScreenKey.35").tap()
        XCTAssertTrue(waitForLog("key 258 down"), log)
        element("ScreenKey.8A").tap()
        XCTAssertTrue(waitForLog("key 256 down"), log)
        element("DeckKeyboard").tap()
        app.buttons["ISO (International)"].firstMatch.tap()
        // The key only an ISO keyboard has.
        XCTAssertTrue(element("ScreenKey.64").waitForExistence(timeout: 3))
        XCTAssertFalse(element("ScreenKey.8A").exists)
        element("ScreenKey.64").tap()
        XCTAssertTrue(waitForLog("key 10 down"), log)
        XCTAssertTrue(element("ScreenKey.39").exists)
        element("DeckKeyboard").tap()
        app.buttons["Mac Style"].firstMatch.tap()
        XCTAssertTrue(element("ScreenKey.39").waitForNonExistence(timeout: 3))
    }

    @MainActor
    func testMouseButtonsAndWheelBelowTheFold() throws {
        try launch(["-DMFolded"])
        assertHalves()
        element("DeckLeftButton").tap()
        XCTAssertTrue(waitForLog("move, down left 1, up left 1"), log)
        element("DeckRightButton").tap()
        XCTAssertTrue(waitForLog("down right 1, up right 1"), log)
        let wheel = element("DeckWheel")
        wheel.tap()
        XCTAssertTrue(waitForLog("down other 1, up other 1"), log)
        let top = wheel.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.2))
        let bottom = wheel.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.8))
        top.press(forDuration: 0.05, thenDragTo: bottom)
        XCTAssertTrue(waitForLog("wheel -1 0"), log)
        XCTAssertFalse(log.contains("wheel 1 0"), log)
        bottom.press(forDuration: 0.05, thenDragTo: top)
        XCTAssertTrue(waitForLog("wheel 1 0"), log)
    }

    @MainActor
    func testGamePadAndTextBarBelowTheFold() throws {
        try launch(["-DMFolded"])
        assertHalves()
        element("DeckGamepad").tap()
        let left = element("VirtualGamepadLeft")
        XCTAssertTrue(left.waitForExistence(timeout: 3))
        XCTAssertGreaterThanOrEqual(left.frame.minY, element("DeckGamepad").frame.maxY)
        XCTAssertFalse(element("DeckTrackpad").exists)
        element("DeckText").tap()
        let field = app.textFields["TextInput"]
        XCTAssertTrue(field.waitForExistence(timeout: 3))
        XCTAssertGreaterThanOrEqual(field.frame.minY, canvas.frame.maxY)
        XCTAssertFalse(left.exists)
        element("DeckKeyboard").tap()
        XCTAssertTrue(element("DeckTrackpad").waitForExistence(timeout: 3))
        XCTAssertTrue(field.waitForNonExistence(timeout: 3))
    }
}

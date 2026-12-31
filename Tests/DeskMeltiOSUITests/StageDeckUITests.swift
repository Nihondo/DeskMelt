import XCTest

/// The stage in two halves, on the demo window: as the user asks for them, and at the fold of an iPhone Duo (`-DMFolded`).
final class StageDeckUITests: XCTestCase {
    private var app: XCUIApplication!
    private var canvas: XCUIElement!

    @MainActor
    private func launch(_ arguments: [String] = [], keepsSplitSettings: Bool = false, orientation: UIDeviceOrientation = .portrait) throws {
        try XCTSkipUnless(UIDevice.current.userInterfaceIdiom == .pad, "An iPhone's screen is too small for two halves")
        XCUIDevice.shared.orientation = orientation
        app = XCUIApplication()
        app.launchArguments = ["-DMDemoWindow", "-windowSizeMode", "fit", "-touchMode", "oneFingerScroll", "-keyboardLayout", "jis"] + arguments
        // An earlier test may have saved another keyboard.
        for (key, value) in [("-screenKeyboardLayout", "automatic"), ("-screenKeyboardStyle", "mac")] where !arguments.contains(key) {
            app.launchArguments += [key, value]
        }
        app.launchInEnglish(keepsSplitSettings: keepsSplitSettings)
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

    /// Two halves from the menu of the keyboard button.
    @MainActor
    private func chooseHalves() {
        let button = app.buttons["StageKeyboard"]
        XCTAssertTrue(button.waitForExistence(timeout: 5))
        button.press(forDuration: 1)
        let choice = app.buttons["Two Halves"].firstMatch
        XCTAssertTrue(choice.waitForExistence(timeout: 3))
        choice.tap()
    }

    @MainActor
    private func leaveHalves() {
        element("DeckClose").tap()
        XCTAssertTrue(app.buttons["StageKeyboard"].waitForExistence(timeout: 5))
        XCTAssertTrue(element("DeckTrackpad").waitForNonExistence(timeout: 3))
    }

    @MainActor
    func testTheKeyboardButtonOpensWhatWasChosenLast() throws {
        try launch()
        chooseHalves()
        assertHalves()
        XCTAssertEqual(canvas.frame.width, app.frame.width, accuracy: 1)
        leaveHalves()
        // Now a tap is enough.
        app.buttons["StageKeyboard"].tap()
        assertHalves()
        leaveHalves()
        // This device's keyboard is chosen in the same menu, and a tap closes and opens it from then on.
        let button = app.buttons["StageKeyboard"]
        button.press(forDuration: 1)
        app.buttons["Type with This Device's Keyboard"].firstMatch.tap()
        let field = app.textFields["TextInput"]
        XCTAssertTrue(field.waitForExistence(timeout: 3))
        button.tap()
        XCTAssertTrue(field.waitForNonExistence(timeout: 3))
        button.tap()
        XCTAssertTrue(field.waitForExistence(timeout: 3))
        XCTAssertFalse(element("DeckTrackpad").exists)
    }

    @MainActor
    func testTheMenuRowOpensAndClosesTheHalves() throws {
        try launch(orientation: .landscapeLeft)
        defer { XCUIDevice.shared.orientation = .portrait }
        element("WindowOptions").tap()
        app.buttons["Two Halves"].firstMatch.tap()
        assertHalves()
        element("WindowOptions").tap()
        XCTAssertFalse(app.buttons["Hide Toolbar"].exists)
        app.buttons["Two Halves"].firstMatch.tap()
        XCTAssertTrue(app.buttons["StageKeyboard"].waitForExistence(timeout: 5))
        XCTAssertFalse(element("DeckTrackpad").exists)
    }

    @MainActor
    func testTheGripMovesTheHalvesAndTheyStayThere() throws {
        try launch()
        chooseHalves()
        assertHalves()
        let grip = element("StageSplitGrip")
        let before = canvas.frame.height
        let middle = grip.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
        middle.press(forDuration: 0.1, thenDragTo: middle.withOffset(CGVector(dx: 0, dy: 120)))
        sleep(1)
        let after = canvas.frame.height
        XCTAssertEqual(after - before, 120, accuracy: 12)
        assertHalves()
        app.terminate()

        // The app starts in one piece; the share is remembered, and so is the keyboard button's choice.
        try launch(keepsSplitSettings: true)
        XCTAssertFalse(element("DeckTrackpad").exists)
        app.buttons["StageKeyboard"].tap()
        assertHalves()
        XCTAssertEqual(canvas.frame.height, after, accuracy: 2)
        grip.doubleTap()
        sleep(1)
        XCTAssertEqual(canvas.frame.height, before, accuracy: 2)
        assertHalves()
    }

    @MainActor
    func testAnIPhoneDuoAtItsRealSize() throws {
        try launch(["-DMDuoSize"])
        chooseHalves()
        assertHalves()
        // About 11 cm wide, not the whole screen.
        XCTAssertLessThan(canvas.frame.width, app.frame.width - 100)
        XCTAssertFalse(element("StageSplitGrip").exists)
        leaveHalves()
    }

    @MainActor
    func testAFoldDecidesByItself() throws {
        try launch(["-DMFolded"])
        assertHalves()
        XCTAssertFalse(element("DeckClose").exists)
        XCTAssertFalse(element("StageSplitGrip").exists)
        element("WindowOptions").tap()
        XCTAssertTrue(app.buttons["Stop Viewing Window"].waitForExistence(timeout: 3))
        XCTAssertFalse(app.buttons["Two Halves"].exists)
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
        app.buttons["Mac"].firstMatch.tap()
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

    /// On its side the software keyboard is as tall as the lower half, which goes up over the window then.
    @MainActor
    func testTheKeyboardLeavesTheTextFieldInSight() throws {
        try launch(["-AppleKeyboards", "(en_US@sw=QWERTY;hw=Automatic)"], orientation: .landscapeLeft)
        defer { XCUIDevice.shared.orientation = .portrait }
        chooseHalves()
        assertHalves()
        let height = canvas.frame.height
        element("DeckText").tap()
        let field = app.textFields["TextInput"]
        XCTAssertTrue(field.waitForExistence(timeout: 3))
        let keyboard = app.keyboards.firstMatch
        try XCTSkipUnless(keyboard.waitForExistence(timeout: 5), "The simulator has a hardware keyboard")
        sleep(1)
        XCTAssertLessThanOrEqual(field.frame.maxY, keyboard.frame.minY + 1)
        XCTAssertTrue(element("DeckKeyboard").isHittable)
        XCTAssertEqual(canvas.frame.height, height, accuracy: 1, "\(canvas.frame) \(element("StageSplitGrip").frame) \(field.frame) \(keyboard.frame) \(app.frame)")
        element("DeckKeyboard").tap()
        XCTAssertTrue(keyboard.waitForNonExistence(timeout: 5))
        assertHalves()
    }
}

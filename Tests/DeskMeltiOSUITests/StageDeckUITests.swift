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
        for identifier in ["StageServers", "WindowSwitcher", "StageKeyboard", "WindowOptions", "KeyPresets", "ScreenKey.04", "DeckTrackpad"] {
            XCTAssertGreaterThanOrEqual(element(identifier).frame.minY, canvas.frame.maxY, identifier, file: file, line: line)
        }
    }

    /// Two halves from the drawn keyboard's button, which is the way back too.
    @MainActor
    private func chooseHalves() {
        let button = app.buttons["DeckKeyboard"]
        XCTAssertTrue(button.waitForExistence(timeout: 5))
        XCTAssertFalse(button.isSelected)
        button.tap()
    }

    @MainActor
    private func leaveHalves() {
        let button = app.buttons["DeckKeyboard"]
        XCTAssertTrue(button.isSelected)
        button.tap()
        XCTAssertTrue(element("DeckTrackpad").waitForNonExistence(timeout: 3))
    }

    /// The buttons over the whole window and in the lower half are the same, in the same order and at the same place.
    @MainActor
    func testTheButtonsStayWhereTheyAre() throws {
        let buttons = ["StageServers", "WindowSwitcher", "Menus", "StagePaste", "StageKeyboard", "DeckKeyboard", "DeckGamepad", "TouchMode", "WindowOptions"]
        for orientation in [UIDeviceOrientation.portrait, .landscapeLeft] {
            try launch(["-shareClipboard", "YES"], orientation: orientation)
            defer { XCUIDevice.shared.orientation = .portrait }
            XCTAssertTrue(app.buttons["DeckKeyboard"].waitForExistence(timeout: 5))
            sleep(1)
            let whole = buttons.map { element($0).frame }, cross = element("StageStopViewing").frame
            for (left, right) in zip(whole, whole.dropFirst()) { XCTAssertLessThan(left.midX, right.midX) }
            attach("one screen \(orientation.rawValue)")
            chooseHalves()
            assertHalves()
            sleep(1)
            for (identifier, frame) in zip(buttons, whole) { XCTAssertEqual(element(identifier).frame.midX, frame.midX, accuracy: 1, identifier) }
            // The × keeps its place at the right end, beside the key palette, and the bar cannot be hidden there.
            XCTAssertEqual(element("StageStopViewing").frame.midX, cross.midX, accuracy: 1)
            XCTAssertLessThanOrEqual(element("StageStopViewing").frame.maxX, app.frame.maxX)
            XCTAssertFalse(element("StageHideToolbar").exists)
            // The trackpad below has its own way to point.
            XCTAssertFalse(element("TouchMode").isEnabled)
            attach("two halves \(orientation.rawValue)")
            leaveHalves()
            app.terminate()
        }
    }

    @MainActor
    private func attach(_ name: String) {
        let screenshot = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        screenshot.name = name
        screenshot.lifetime = .keepAlways
        add(screenshot)
    }

    /// The keyboard button is this device's keyboard in one piece and in the lower half; put away there, the stage is in one
    /// piece without it.
    @MainActor
    func testTheKeyboardButtonIsThisDevicesKeyboard() throws {
        try launch()
        chooseHalves()
        assertHalves()
        XCTAssertEqual(canvas.frame.width, app.frame.width, accuracy: 1)
        let button = app.buttons["StageKeyboard"], field = app.textFields["TextInput"]
        XCTAssertFalse(button.isSelected)
        button.tap()
        XCTAssertTrue(field.waitForExistence(timeout: 3))
        XCTAssertTrue(button.isSelected)
        XCTAssertFalse(element("DeckTrackpad").exists)
        button.tap()
        XCTAssertTrue(field.waitForNonExistence(timeout: 3))
        XCTAssertFalse(element("StageSplitGrip").exists)
        button.tap()
        XCTAssertTrue(field.waitForExistence(timeout: 3))
        XCTAssertFalse(element("DeckTrackpad").exists)
        button.tap()
        XCTAssertTrue(field.waitForNonExistence(timeout: 3))
    }

    /// The row of the "…" menu, in its submenu Display.
    @MainActor
    private var halvesRow: XCUIElement {
        // The rows inside a submenu are found by their words.
        element("StageMenu.display").tap()
        return app.buttons["Handheld Mode"].firstMatch
    }

    @MainActor
    func testTheMenuRowOpensAndClosesTheHalves() throws {
        try launch(orientation: .landscapeLeft)
        defer { XCUIDevice.shared.orientation = .portrait }
        element("WindowOptions").tap()
        halvesRow.tap()
        assertHalves()
        element("WindowOptions").tap()
        XCTAssertFalse(app.buttons["Hide Toolbar"].exists)
        halvesRow.tap()
        XCTAssertTrue(element("DeckTrackpad").waitForNonExistence(timeout: 5))
    }

    /// A lit button is what is shown, and pressed again it goes: over the window the game pad and this device's keyboard, in the
    /// halves the one below, with this device's keyboard back when it was up before (I-77).
    @MainActor
    func testALitButtonGoesWhenItIsPressedAgain() throws {
        try launch()
        let keyboard = app.buttons["StageKeyboard"], drawn = app.buttons["DeckKeyboard"], gamepad = app.buttons["DeckGamepad"]
        let field = app.textFields["TextInput"], left = element("VirtualGamepadLeft")
        keyboard.tap()
        XCTAssertTrue(field.waitForExistence(timeout: 3))
        gamepad.tap()
        XCTAssertTrue(left.waitForExistence(timeout: 3))
        XCTAssertTrue(keyboard.isSelected && gamepad.isSelected && !drawn.isSelected)
        attach("one screen, both")
        // The halves begin with the drawn keyboard, whatever was over the window.
        drawn.tap()
        assertHalves()
        XCTAssertTrue(drawn.isSelected && !keyboard.isSelected && !gamepad.isSelected)
        XCTAssertFalse(left.exists)
        gamepad.tap()
        XCTAssertTrue(left.waitForExistence(timeout: 3))
        XCTAssertTrue(element("StageSplitGrip").exists)
        gamepad.tap()
        XCTAssertTrue(element("StageSplitGrip").waitForNonExistence(timeout: 3))
        XCTAssertFalse(left.exists)
        XCTAssertTrue(field.waitForExistence(timeout: 3), "This device's keyboard is back")
        XCTAssertTrue(keyboard.isSelected)
        keyboard.tap()
        XCTAssertTrue(field.waitForNonExistence(timeout: 3))
    }

    /// A phone has no halves: its game pad's button is there when it is held on its side.
    @MainActor
    func testAPhoneOnItsSideHasTheGamePadsButton() throws {
        try XCTSkipUnless(UIDevice.current.userInterfaceIdiom == .phone, "For an iPhone")
        defer { XCUIDevice.shared.orientation = .portrait }
        app = XCUIApplication()
        app.launchArguments = ["-DMDemoWindow", "-shareClipboard", "YES"]
        XCUIDevice.shared.orientation = .portrait
        app.launchInEnglish()
        XCTAssertTrue(element("StageKeyboard").waitForExistence(timeout: 5))
        XCTAssertFalse(element("DeckGamepad").exists)
        XCTAssertFalse(element("DeckKeyboard").exists)
        XCUIDevice.shared.orientation = .landscapeLeft
        XCTAssertTrue(element("DeckGamepad").waitForExistence(timeout: 5))
        XCTAssertFalse(element("DeckKeyboard").exists)
        element("DeckGamepad").tap()
        XCTAssertTrue(element("VirtualGamepadLeft").waitForExistence(timeout: 3))
        attach("phone on its side")
        element("DeckGamepad").tap()
        XCTAssertTrue(element("VirtualGamepadLeft").waitForNonExistence(timeout: 3))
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

        // The app starts in one piece; the share is remembered.
        try launch(keepsSplitSettings: true)
        XCTAssertFalse(element("DeckTrackpad").exists)
        chooseHalves()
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
        XCTAssertFalse(element("StageSplitGrip").exists)
        // The fold is not left: the lit button does nothing, and the others lit go back to the drawn keyboard.
        element("DeckKeyboard").tap()
        assertHalves()
        element("DeckGamepad").tap()
        XCTAssertTrue(element("VirtualGamepadLeft").waitForExistence(timeout: 3))
        element("DeckGamepad").tap()
        assertHalves()
        element("WindowOptions").tap()
        XCTAssertTrue(element("StageMenu.display").waitForExistence(timeout: 3))
        element("StageMenu.display").tap()
        XCTAssertTrue(app.buttons["Show Whole Window"].waitForExistence(timeout: 3))
        XCTAssertFalse(app.buttons["Handheld Mode"].exists)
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
    func testTheKeyboardsKindIsChosenInTheMenu() throws {
        try launch(["-DMFolded", "-screenKeyboardStyle", "windows"])
        assertHalves()
        // 半角/全角 and 変換, keys of a Japanese PC.
        element("ScreenKey.35").tap()
        XCTAssertTrue(waitForLog("key 258 down"), log)
        element("ScreenKey.8A").tap()
        XCTAssertTrue(waitForLog("key 256 down"), log)
        chooseInKeyboardMenu("ISO (International)")
        // The key only an ISO keyboard has.
        XCTAssertTrue(element("ScreenKey.64").waitForExistence(timeout: 3))
        XCTAssertFalse(element("ScreenKey.8A").exists)
        element("ScreenKey.64").tap()
        XCTAssertTrue(waitForLog("key 10 down"), log)
        XCTAssertTrue(element("ScreenKey.39").exists)
        chooseInKeyboardMenu("Mac")
        XCTAssertTrue(element("ScreenKey.39").waitForNonExistence(timeout: 3))
    }

    @MainActor
    private func chooseInKeyboardMenu(_ title: String) {
        element("WindowOptions").tap()
        element("StageMenu.keyboard").tap()
        let row = app.buttons[title].firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 3))
        row.tap()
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
        element("StageKeyboard").tap()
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
        element("StageKeyboard").tap()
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

    /// The software keyboard put away in text mode stays away and leaves the text field and the palette (I-52), also once
    /// the two halves have been open: it came back a moment later, with every redraw of the stage.
    @MainActor
    func testTheKeyboardStaysAwayAfterTheHalves() throws {
        try launch(["-AppleKeyboards", "(en_US@sw=QWERTY;hw=Automatic)"])
        chooseHalves()
        assertHalves()
        leaveHalves()
        element("StageKeyboard").tap()
        try assertTheKeyboardStaysAway()
        // A menu that comes and goes takes nothing from the field.
        element("KeyPresets").tap()
        sleep(1)
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.3)).tap()
        XCTAssertTrue(waitForKeyboard(isUp: true))
        // Put away, then the button off and on again at once: the keyboard comes up.
        putKeyboardAway()
        element("StageKeyboard").doubleTap()
        XCTAssertTrue(app.textFields["TextInput"].waitForExistence(timeout: 5))
        XCTAssertTrue(waitForKeyboard(isUp: true))
    }

    /// Put away before the app was left, it is away when the user is back; up before, it is up.
    @MainActor
    func testTheKeyboardIsAsItWasAfterAnotherApp() throws {
        try launch(["-AppleKeyboards", "(en_US@sw=QWERTY;hw=Automatic)"])
        element("StageKeyboard").tap()
        try XCTSkipUnless(waitForKeyboard(isUp: true), "The simulator has a hardware keyboard")
        visitAnotherApp()
        XCTAssertTrue(waitForKeyboard(isUp: true))
        putKeyboardAway()
        visitAnotherApp()
        XCTAssertFalse(waitForKeyboard(isUp: true, timeout: 3))
        XCTAssertTrue(app.textFields["TextInput"].exists)
    }

    @MainActor
    private func visitAnotherApp() {
        let other = XCUIApplication(bundleIdentifier: "com.apple.Preferences")
        other.activate()
        XCTAssertTrue(other.wait(for: .runningForeground, timeout: 5))
        app.activate()
        XCTAssertTrue(app.wait(for: .runningForeground, timeout: 5))
    }

    @MainActor
    func testTheKeyboardStaysAwayInTheHalves() throws {
        try launch(["-AppleKeyboards", "(en_US@sw=QWERTY;hw=Automatic)"])
        chooseHalves()
        assertHalves()
        element("StageKeyboard").tap()
        try assertTheKeyboardStaysAway()
        // Chosen again it comes up by itself.
        element("DeckKeyboard").tap()
        assertHalves()
        element("StageKeyboard").tap()
        XCTAssertTrue(waitForKeyboard(isUp: true))
    }

    @MainActor
    private func assertTheKeyboardStaysAway(file: StaticString = #filePath, line: UInt = #line) throws {
        let field = app.textFields["TextInput"]
        XCTAssertTrue(field.waitForExistence(timeout: 5), file: file, line: line)
        try XCTSkipUnless(waitForKeyboard(isUp: true), "The simulator has a hardware keyboard")
        putKeyboardAway(file: file, line: line)
        XCTAssertFalse(waitForKeyboard(isUp: true, timeout: 3), "The keyboard came back", file: file, line: line)
        XCTAssertTrue(field.exists, file: file, line: line)
        XCTAssertTrue(element("KeyPresets").exists, file: file, line: line)
        field.tap()
        XCTAssertTrue(waitForKeyboard(isUp: true), file: file, line: line)
    }

    /// On the screen: a keyboard that is put away can still be found, below it.
    @MainActor
    private func waitForKeyboard(isUp: Bool, timeout: TimeInterval = 5) -> Bool {
        let hide = app.keyboards.buttons["Hide keyboard"]
        let predicate = NSPredicate { _, _ in
            MainActor.assumeIsolated { (hide.exists && hide.frame.maxY <= self.app.frame.maxY) == isUp }
        }
        return XCTWaiter.wait(for: [XCTNSPredicateExpectation(predicate: predicate, object: nil)], timeout: timeout) == .completed
    }

    @MainActor
    private func putKeyboardAway(file: StaticString = #filePath, line: UInt = #line) {
        sleep(1)
        app.keyboards.buttons["Hide keyboard"].tap()
        XCTAssertTrue(waitForKeyboard(isUp: false), file: file, line: line)
    }
}

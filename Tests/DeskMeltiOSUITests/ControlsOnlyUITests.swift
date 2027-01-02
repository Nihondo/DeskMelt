import XCTest

/// Headless Mode (I-72) with the server inside the app (`DemoServer`): the controls without a picture, on what another client
/// shows, on the entire screen, or on a window chosen here.
final class ControlsOnlyUITests: XCTestCase {
    private var app: XCUIApplication!

    @MainActor
    private func launch(_ arguments: [String] = []) {
        XCUIDevice.shared.orientation = .portrait
        app = XCUIApplication()
        app.launchArguments = ["-DMDemoWindow", "-DMDemoServer", "-windowSizeMode", "fit", "-touchMode", "oneFingerScroll", "-keyboardLayout", "jis",
                               "-audioMode", "entireMac", "-screenKeyboardLayout", "automatic", "-screenKeyboardStyle", "mac"] + arguments
        app.launchInEnglish()
    }

    @MainActor
    private func element(_ identifier: String) -> XCUIElement {
        app.descendants(matching: .any).matching(identifier: identifier).firstMatch
    }

    @MainActor
    private var log: String { app.staticTexts["InputLog"].label }

    @MainActor
    private func waitForLog(_ text: String, timeout: TimeInterval = 5) -> Bool {
        let predicate = NSPredicate(format: "label CONTAINS %@", text)
        return XCTWaiter.wait(for: [XCTNSPredicateExpectation(predicate: predicate, object: app.staticTexts["InputLog"])], timeout: timeout) == .completed
    }

    @MainActor
    private func waitForTarget(_ text: String) -> Bool {
        let predicate = NSPredicate(format: "value CONTAINS %@", text)
        return XCTWaiter.wait(for: [XCTNSPredicateExpectation(predicate: predicate, object: element("ControlTarget"))], timeout: 5) == .completed
    }

    /// The server's screen; a phone has the list of servers before it.
    @MainActor
    private func showServer() {
        let button = element("ControlsOnlyButton")
        if !button.waitForExistence(timeout: 5) {
            app.staticTexts["Demo Server"].firstMatch.tap()
            XCTAssertTrue(button.waitForExistence(timeout: 5))
        }
    }

    @MainActor
    private func tap(_ identifier: String, x: Double = 0.5) {
        element(identifier).coordinate(withNormalizedOffset: CGVector(dx: x, dy: 0.5)).tap()
    }

    @MainActor
    func testTheControlsFollowWhatAnotherClientShows() {
        launch()
        showServer()
        element("ControlsOnlyButton").tap()
        XCTAssertTrue(element("ControlsOnly").waitForExistence(timeout: 5))
        // Alone: the entire screen, without its picture or its sound.
        XCTAssertTrue(waitForTarget("Screen 1 — Automatic — Demo Server"), element("ControlTarget").value as? String ?? "")
        XCTAssertTrue(waitForLog("suspended Screen 1"), log)
        XCTAssertTrue(log.contains("controls true"), log)
        XCTAssertTrue(log.contains("audio off"), log)
        XCTAssertFalse(app.otherElements["RemoteCanvas"].isHittable)
        let pad = element("DeckTrackpad")
        XCTAssertTrue(pad.waitForExistence(timeout: 3))
        pad.coordinate(withNormalizedOffset: CGVector(dx: 0.3, dy: 0.5))
            .press(forDuration: 0.05, thenDragTo: pad.coordinate(withNormalizedOffset: CGVector(dx: 0.6, dy: 0.6)))
        XCTAssertTrue(waitForLog("move"), log)
        // Another client shows a window: the controls go there, and the screen's stream ends.
        tap("DeckRightButton")
        XCTAssertTrue(waitForTarget("Shopping — Automatic"), log)
        XCTAssertTrue(waitForLog("close Screen 1"), log)
        XCTAssertTrue(waitForLog("suspended Shopping"), log)
        // It stops: back to the screen.
        tap("DeckWheel")
        XCTAssertTrue(waitForTarget("Screen 1 — Automatic"), log)
        XCTAssertTrue(waitForLog("close Shopping"), log)
        // A window chosen here stays, whatever the other one shows.
        element("ControlTarget").tap()
        app.buttons["Letter — TextEdit"].firstMatch.tap()
        XCTAssertTrue(waitForTarget("Letter — TextEdit — Demo Server"), log)
        tap("DeckRightButton")
        sleep(1)
        XCTAssertTrue(waitForTarget("Letter"), log)
        XCTAssertFalse(log.contains("resize"), log)
        // Out: the server's screen again, and nothing stays open.
        element("ControlsClose").tap()
        XCTAssertTrue(element("ControlsOnlyButton").waitForExistence(timeout: 5))
        XCTAssertTrue(waitForLog("close Letter, controls false, audio entireMac"), log)
        XCTAssertFalse(element("ControlsOnly").exists)
    }

    /// A reconnect while the user is in another app (Picture in Picture goes on there) brings no window to the front on the
    /// server; the stage's comes to the front once when the user is back.
    @MainActor
    func testAReconnectInTheBackgroundLeavesTheFocusUntilTheAppIsBack() {
        launch(["-DMDemoDropInBackground"])
        showServer()
        app.staticTexts["Letter"].firstMatch.tap()
        XCTAssertTrue(app.otherElements["RemoteCanvas"].waitForExistence(timeout: 5))
        XCTAssertTrue(waitForLog("focus Letter"), log)
        XCUIDevice.shared.press(.home)
        XCTAssertTrue(app.wait(for: .runningBackground, timeout: 5) || app.state == .runningBackgroundSuspended)
        sleep(8)
        app.activate()
        let isBack = NSPredicate(format: "label MATCHES %@", ".*app back.*focus Letter.*")
        XCTAssertEqual(XCTWaiter.wait(for: [XCTNSPredicateExpectation(predicate: isBack, object: app.staticTexts["InputLog"])], timeout: 8), .completed, log)
        let parts = log.components(separatedBy: "app away").last!.components(separatedBy: "app back")
        XCTAssertTrue(parts[0].contains("open Letter"), "reconnected while away: \(log)")
        XCTAssertFalse(parts[0].contains("focus"), log)
        XCTAssertEqual(parts[1].components(separatedBy: "focus Letter").count, 2, log)
    }

    /// The same while the server list is shown, also when the user leaves the app there and is back: the window comes to the front
    /// once it is on the stage again.
    @MainActor
    func testAReconnectInTheListLeavesTheFocusUntilTheStageIsBack() {
        launch(["-DMDemoDropInList"])
        showServer()
        app.staticTexts["Letter"].firstMatch.tap()
        XCTAssertTrue(app.otherElements["RemoteCanvas"].waitForExistence(timeout: 5))
        XCTAssertTrue(waitForLog("focus Letter"), log)
        element("StageServers").tap()
        XCTAssertTrue(waitForLog("background Letter, open Letter", timeout: 10), log)
        sleep(2)
        XCUIDevice.shared.press(.home)
        XCTAssertTrue(app.wait(for: .runningBackground, timeout: 5) || app.state == .runningBackgroundSuspended)
        app.activate()
        sleep(2)
        let inList = log.components(separatedBy: "background Letter, open Letter").last ?? ""
        XCTAssertFalse(inList.contains("focus"), log)
        app.buttons["Windows (1)"].firstMatch.tap()
        XCTAssertTrue(app.otherElements["RemoteCanvas"].waitForExistence(timeout: 5))
        sleep(2)
        let after = log.components(separatedBy: "background Letter, open Letter").last ?? ""
        XCTAssertEqual(after.components(separatedBy: "focus Letter").count, 2, log)
    }

    /// The × on the card of a settings window in the server list: the list stays, and so does the window it belongs to.
    /// On the stage the × goes back to that window.
    @MainActor
    func testAChildClosedInTheListLeavesTheListThere() {
        launch(["-DMDemoSettings"])
        showServer()
        app.staticTexts["Letter"].firstMatch.tap()
        XCTAssertTrue(waitForLog("active Settings"), log)
        element("StageServers").tap()
        let card = app.staticTexts["Settings"].firstMatch
        XCTAssertTrue(card.waitForExistence(timeout: 5))
        // Its window's card has a × of the same name.
        let crosses = app.buttons.matching(NSPredicate(format: "label == %@", "Stop Viewing")).allElementsBoundByIndex
        XCTAssertEqual(crosses.count, 2)
        crosses.min { abs($0.frame.minX - card.frame.minX) + abs($0.frame.minY - card.frame.minY)
            < abs($1.frame.minX - card.frame.minX) + abs($1.frame.minY - card.frame.minY) }?.tap()
        XCTAssertTrue(waitForLog("close Settings"), log)
        sleep(1)
        XCTAssertTrue(element("ControlsOnlyButton").isHittable, "the list is still there")
        XCTAssertFalse(log.contains("close Letter"), log)
        app.buttons["Windows (1)"].firstMatch.tap()
        XCTAssertTrue(app.otherElements["RemoteCanvas"].waitForExistence(timeout: 5))
        XCTAssertTrue(waitForLog("active Letter"), log)
        XCTAssertTrue(log.hasSuffix("focus Letter") || waitForLog("focus Letter"), log)
    }

    @MainActor
    func testTheWindowComesBackAfterTheControls() {
        launch()
        showServer()
        app.staticTexts["Letter"].firstMatch.tap()
        let canvas = app.otherElements["RemoteCanvas"]
        XCTAssertTrue(canvas.waitForExistence(timeout: 5))
        XCTAssertTrue(waitForLog("resize Letter"), log)
        element("WindowOptions").tap()
        app.buttons["Headless Mode"].firstMatch.tap()
        XCTAssertTrue(waitForLog("suspended Letter"), log)
        XCTAssertTrue(waitForTarget("Screen 1 — Automatic"), log)
        // Its menu leaves out what is about the picture.
        element("WindowOptions").tap()
        let row = app.buttons["Headless Mode"].firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 3))
        XCTAssertFalse(app.buttons["StageMenu.toolbar"].exists)
        XCTAssertFalse(element("StageMenu.display").exists)
        row.tap()
        XCTAssertTrue(canvas.waitForExistence(timeout: 5))
        XCTAssertTrue(waitForLog("active Letter"), log)
        XCTAssertTrue(log.contains("close Screen 1, controls false"), log)
        XCTAssertFalse(log.contains("close Letter"), log)
        XCTAssertTrue(app.buttons["StageKeyboard"].exists)
    }

    /// A settings window has a stage of its own: it is none to choose for the controls, and it is back on its stage after them.
    @MainActor
    func testASettingsWindowComesBackToItsOwnStage() {
        launch(["-DMDemoSettings"])
        showServer()
        app.staticTexts["Letter"].firstMatch.tap()
        XCTAssertTrue(waitForLog("active Settings"), log)
        element("WindowOptions").tap()
        app.buttons["Headless Mode"].firstMatch.tap()
        XCTAssertTrue(waitForTarget("Screen 1 — Automatic"), log)
        element("ControlTarget").tap()
        XCTAssertTrue(app.buttons["Letter — TextEdit"].firstMatch.waitForExistence(timeout: 3))
        XCTAssertFalse(app.buttons["Settings — TextEdit"].exists)
        app.buttons["Letter — TextEdit"].firstMatch.tap()
        XCTAssertTrue(waitForTarget("Letter"), log)
        element("ControlsClose").tap()
        XCTAssertTrue(waitForLog("controls false"), log)
        XCTAssertTrue(app.otherElements["RemoteCanvas"].waitForExistence(timeout: 5))
        sleep(1)
        let after = log.components(separatedBy: "controls false").last ?? ""
        XCTAssertTrue(after.contains("active Settings"), log)
        XCTAssertFalse(app.otherElements["RemoteDialog"].exists)
        XCTAssertFalse(log.contains("close Letter") || log.contains("close Settings"), log)
    }

    /// The settings window the controls were started from closes meanwhile: its window is on the stage after them.
    @MainActor
    func testTheParentComesBackWhenItsSettingsWindowClosed() {
        launch(["-DMDemoSettings"])
        showServer()
        app.staticTexts["Letter"].firstMatch.tap()
        XCTAssertTrue(waitForLog("active Settings"), log)
        element("WindowOptions").tap()
        app.buttons["Headless Mode"].firstMatch.tap()
        XCTAssertTrue(waitForTarget("Screen 1 — Automatic"), log)
        // A click of the wheel makes the server end the stream of the settings window (`DemoServer`).
        tap("DeckWheel")
        XCTAssertTrue(waitForLog("ended Settings"), log)
        element("ControlsClose").tap()
        XCTAssertTrue(waitForLog("controls false"), log)
        XCTAssertTrue(app.otherElements["RemoteCanvas"].waitForExistence(timeout: 5))
        sleep(1)
        let after = log.components(separatedBy: "controls false").last ?? ""
        XCTAssertTrue(after.contains("active Letter"), log)
    }

    /// A message that stops the input covers the controls, and only its button works.
    @MainActor
    func testAMessageCoversTheControls() {
        launch(["-DMDemoLocked"])
        showServer()
        element("ControlsOnlyButton").tap()
        // The entire screen shows the lock screen itself, which the controls can work; a window does not.
        XCTAssertTrue(waitForTarget("Screen 1 — Automatic"), log)
        element("ControlTarget").tap()
        app.buttons["Letter — TextEdit"].firstMatch.tap()
        XCTAssertTrue(waitForTarget("Letter"), log)
        // The page of the server under the controls has a button of that name too.
        let unlock = element("ControlsOnly").buttons["Unlock…"]
        XCTAssertTrue(unlock.waitForExistence(timeout: 5))
        let panel = element("ControlsOnly").frame
        let corner = app.windows.firstMatch.coordinate(withNormalizedOffset: .zero)
            .withOffset(CGVector(dx: panel.minX + panel.width * 0.2, dy: panel.maxY - 50))
        corner.tap()
        corner.press(forDuration: 0.05, thenDragTo: corner.withOffset(CGVector(dx: 60, dy: -20)))
        // The key palette beside the panel is off as well; what the controls work on can still be chosen.
        let palette = element("ControlsOnly").buttons["Escape"].firstMatch
        XCTAssertTrue(palette.exists)
        XCTAssertFalse(palette.isEnabled)
        palette.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
        sleep(1)
        XCTAssertFalse(log.contains("move") || log.contains("down") || log.contains("key"), log)
        XCTAssertTrue(element("ControlTarget").isEnabled)
        unlock.tap()
        XCTAssertTrue(app.secureTextFields.firstMatch.waitForExistence(timeout: 3))
    }

    @MainActor
    func testThePanelsOfTheControls() {
        launch()
        showServer()
        element("ControlsOnlyButton").tap()
        XCTAssertTrue(waitForTarget("Screen 1"), log)
        let isPhone = UIDevice.current.userInterfaceIdiom == .phone
        XCTAssertEqual(element("ScreenKey.04").exists, !isPhone)
        element("StageKeyboard").tap()
        let field = app.textFields["TextInput"]
        XCTAssertTrue(field.waitForExistence(timeout: 3))
        XCTAssertGreaterThan(element("DeckTrackpad").frame.height, 80)
        XCTAssertGreaterThan(element("DeckTrackpad").frame.minY, field.frame.maxY)
        if app.keyboards.firstMatch.waitForExistence(timeout: 3) {
            XCTAssertLessThanOrEqual(element("DeckLeftButton").frame.maxY, app.keyboards.firstMatch.frame.minY + 1)
        }
        element("DeckGamepad").tap()
        let left = element("VirtualGamepadLeft"), right = element("VirtualGamepadRight")
        XCTAssertTrue(left.waitForExistence(timeout: 3))
        XCTAssertLessThanOrEqual(left.frame.maxX, right.frame.minX)
        XCTAssertGreaterThanOrEqual(left.frame.minY, element("DeckGamepad").frame.maxY)
        element("DeckKeyboard").tap()
        XCTAssertTrue(element("DeckTrackpad").waitForExistence(timeout: 3))
        XCTAssertFalse(field.exists)
        element("DeckLeftButton").tap()
        XCTAssertTrue(waitForLog("down left 1, up left 1"), log)
    }

    /// The review ba6c972..1a6a7df (agy R3): the lit keyboard button brings back the keyboard that was put away.
    @MainActor
    func testTheKeyboardPutAwayComesBackWithItsButton() throws {
        launch()
        showServer()
        element("ControlsOnlyButton").tap()
        XCTAssertTrue(waitForTarget("Screen 1"), log)
        element("StageKeyboard").tap()
        let keyboard = app.keyboards.firstMatch
        try XCTSkipUnless(keyboard.waitForExistence(timeout: 5), "The simulator has a hardware keyboard")
        let hide = app.keyboards.buttons["Hide keyboard"]
        try XCTSkipUnless(hide.exists, "An iPhone's keyboard has no key that puts it away")
        // With a hardware keyboard it can be there, but below the screen.
        try XCTSkipUnless(app.frame.contains(hide.frame), "The simulator has a hardware keyboard")
        hide.tap()
        XCTAssertTrue(keyboard.waitForNonExistence(timeout: 5))
        XCTAssertTrue(app.textFields["TextInput"].exists)
        element("StageKeyboard").tap()
        XCTAssertTrue(keyboard.waitForExistence(timeout: 5))
    }

    /// Another panel, or a turn of the device, brings another trackpad: it works as the one before it did.
    @MainActor
    func testTheTrackpadWorksAfterThePanelChanges() {
        continueAfterFailure = true
        launch()
        showServer()
        element("ControlsOnlyButton").tap()
        XCTAssertTrue(waitForTarget("Screen 1"), log)
        assertTrackpadWorks("at first")
        element("StageKeyboard").tap()
        XCTAssertTrue(app.textFields["TextInput"].waitForExistence(timeout: 3))
        assertTrackpadWorks("beside the text field")
        element("DeckKeyboard").tap()
        XCTAssertTrue(app.textFields["TextInput"].waitForNonExistence(timeout: 3))
        assertTrackpadWorks("after the text field")
        XCUIDevice.shared.orientation = .landscapeLeft
        XCTAssertTrue(element("ScreenKey.04").waitForExistence(timeout: 5))
        assertTrackpadWorks("on its side")
        XCUIDevice.shared.orientation = .portrait
        if UIDevice.current.userInterfaceIdiom == .phone {
            XCTAssertTrue(element("ScreenKey.04").waitForNonExistence(timeout: 5))
        }
        assertTrackpadWorks("upright again")
    }

    /// A finger moves the cursor, and the button beside the trackpad clicks there. The log then ends with the click, which tells
    /// the next moves from these (the same entry twice in a row is written once).
    @MainActor
    private func assertTrackpadWorks(_ message: String, line: UInt = #line) {
        let pad = element("DeckTrackpad")
        XCTAssertTrue(pad.waitForExistence(timeout: 3), message, line: line)
        sleep(1)
        XCTAssertFalse(log.hasSuffix("move"), message, line: line)
        pad.coordinate(withNormalizedOffset: CGVector(dx: 0.3, dy: 0.4))
            .press(forDuration: 0.05, thenDragTo: pad.coordinate(withNormalizedOffset: CGVector(dx: 0.6, dy: 0.6)))
        XCTAssertTrue(waitForLogEnd("move"), "\(message): \(log)", line: line)
        element("DeckLeftButton").tap()
        XCTAssertTrue(waitForLogEnd("move, down left 1, up left 1"), "\(message): \(log)", line: line)
    }

    @MainActor
    private func waitForLogEnd(_ text: String) -> Bool {
        let predicate = NSPredicate(format: "label ENDSWITH %@", text)
        return XCTWaiter.wait(for: [XCTNSPredicateExpectation(predicate: predicate, object: app.staticTexts["InputLog"])], timeout: 4) == .completed
    }
}

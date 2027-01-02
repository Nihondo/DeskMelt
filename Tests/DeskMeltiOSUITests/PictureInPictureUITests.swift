import XCTest

/// Picture in Picture on a real iPad or iPhone with a real server (I-76): the simulator has none. Runs only with
/// `TEST_RUNNER_DM_PIP_SERVER` (the saved server's name) and `TEST_RUNNER_DM_PIP_WINDOW` (part of the window's title).
final class PictureInPictureUITests: XCTestCase {
    private var app: XCUIApplication!

    @MainActor
    private func shot(_ name: String) {
        let attachment = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
    }

    @MainActor
    private func openWindow(_ arguments: [String]) throws {
        let environment = ProcessInfo.processInfo.environment
        guard let server = environment["DM_PIP_SERVER"], let window = environment["DM_PIP_WINDOW"] else {
            throw XCTSkip("needs a device, a saved server and a window")
        }
        continueAfterFailure = false
        app = XCUIApplication()
        app.launchArguments = ["-DMPictureInPictureProbe", "-DMNoWelcome", "-AppleLanguages", "(en)"] + arguments
        app.launch()
        // The server is connected to by choosing it; the list is long, so the window is searched for.
        let row = app.staticTexts.matching(NSPredicate(format: "label ==[c] %@", server)).firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 5))
        row.tap()
        XCTAssertTrue(app.buttons["Disconnect"].firstMatch.waitForExistence(timeout: 15))
        let search = app.descendants(matching: .any).matching(identifier: "MainSearchField").firstMatch
        search.tap()
        search.typeText(window)
        let card = app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@ AND identifier != 'MainSearchField'", window)).firstMatch
        if !card.waitForExistence(timeout: 10) { shot("no card"); XCTFail("no window card") }
        card.tap()
        XCTAssertTrue(app.descendants(matching: .any).matching(identifier: "WindowOptions").firstMatch.waitForExistence(timeout: 10))
        sleep(3)
    }

    @MainActor
    private func startFromMenu() {
        app.descendants(matching: .any).matching(identifier: "WindowOptions").firstMatch.tap()
        app.descendants(matching: .any).matching(identifier: "StageMenu.display").firstMatch.tap()
        let row = app.buttons["Picture in Picture"].firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 3))
        shot("menu")
        row.tap()
    }

    /// The system's Picture in Picture window, over whatever app is in front.
    @MainActor
    private var systemWindow: XCUIElement {
        XCUIApplication(bundleIdentifier: "com.apple.springboard").descendants(matching: .any)
            .matching(identifier: "PIP-SBInteractionPassThroughView").firstMatch
    }

    /// Started from the "…" menu (or by leaving the app, with `DM_PIP_ON_LEAVE`); the seconds away come from `DM_PIP_SECONDS`, with a picture of the screen at the start and the end.
    @MainActor
    func testStaysWhileAnotherAppIsUsed() throws {
        let environment = ProcessInfo.processInfo.environment
        let startsOnLeave = environment["DM_PIP_ON_LEAVE"] != nil
        try openWindow((startsOnLeave ? ["-startsPictureInPictureOnLeave", "<true/>"] : [])
            + (environment["DM_PIP_ARGUMENTS"] ?? "").split(separator: " ").map(String.init))
        shot("stage")
        if !startsOnLeave { startFromMenu(); sleep(3); shot("started") }
        XCUIDevice.shared.press(.home)
        sleep(3)
        shot("home")
        let other = XCUIApplication(bundleIdentifier: "com.apple.Preferences")
        other.launch()
        sleep(3)
        shot("other app")
        XCTAssertTrue(systemWindow.exists, "not in Picture in Picture over another app")
        sleep(UInt32(environment["DM_PIP_SECONDS"] ?? "20")!)
        shot("other app later")
        XCTAssertTrue(systemWindow.exists, "Picture in Picture ended by itself")
        app.activate()
        sleep(4)
        shot("back")
        // The stage shows the window itself again.
        XCTAssertFalse(systemWindow.exists)
    }

    /// Started by leaving the app; paused, played and closed with the buttons of the system's window.
    @MainActor
    func testStartsOnLeavingAndIsClosedThere() throws {
        try openWindow(["-startsPictureInPictureOnLeave", "<true/>"] + (ProcessInfo.processInfo.environment["DM_PIP_ARGUMENTS"] ?? "").split(separator: " ").map(String.init))
        XCUIDevice.shared.press(.home)
        sleep(4)
        shot("left")
        let window = systemWindow
        XCTAssertTrue(window.waitForExistence(timeout: 3))
        // The buttons are in the tree also while they are hidden: a tap shows them, and they are pressed where they are.
        for (name, x, y) in [("pause", 0.5, 0.5), ("play", 0.5, 0.5), ("close", 0.067, 0.13)] {
            // Paused, they stay.
            if name != "play" { window.coordinate(withNormalizedOffset: CGVector(dx: 0.3, dy: 0.85)).tap() }
            shot("controls " + name)
            window.coordinate(withNormalizedOffset: CGVector(dx: x, dy: y)).tap()
            sleep(6)
            shot(name)
            // Closed there, before the app is back: the app's return would end it too.
            XCTAssertEqual(window.exists, name != "close", "after \(name)")
        }
        sleep(5)
        app.activate()
        sleep(4)
        shot("returned")
    }

    /// Paused and played while the app stays in front: the probe's log tells that the stream is suspended in between.
    @MainActor
    func testPausedWhileTheAppStaysInFront() throws {
        try openWindow((ProcessInfo.processInfo.environment["DM_PIP_ARGUMENTS"] ?? "").split(separator: " ").map(String.init))
        startFromMenu()
        XCTAssertTrue(systemWindow.waitForExistence(timeout: 5))
        sleep(4)
        systemWindow.coordinate(withNormalizedOffset: CGVector(dx: 0.3, dy: 0.85)).tap()
        for name in ["pause", "play"] {
            systemWindow.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
            sleep(6)
            shot(name)
            XCTAssertTrue(systemWindow.exists, "after \(name)")
            XCTAssertEqual(app.state, .runningForeground)
        }
    }

    /// With the window switcher up over the stage, leaving the app does not start it; with the switcher closed it does.
    @MainActor
    func testDoesNotStartWithTheWindowSwitcherOpen() throws {
        try openWindow(["-startsPictureInPictureOnLeave", "<true/>"])
        let switcher = app.buttons["WindowSwitcher"].firstMatch
        for isSwitcherOpen in [true, false] {
            if isSwitcherOpen { switcher.tap() }
            sleep(2)
            shot("switcher open \(isSwitcherOpen)")
            XCUIDevice.shared.press(.home)
            sleep(4)
            shot("left, switcher open \(isSwitcherOpen)")
            XCTAssertEqual(systemWindow.exists, !isSwitcherOpen)
            app.activate()
            sleep(3)
            // Outside the popover and above the software keyboard.
            if isSwitcherOpen { app.coordinate(withNormalizedOffset: CGVector(dx: 0.6, dy: 0.25)).tap() }
        }
    }

    /// Without the setting, leaving the app starts nothing, and the menu still does.
    @MainActor
    func testDoesNotStartOnLeavingWithoutTheSetting() throws {
        try openWindow(["-startsPictureInPictureOnLeave", "<false/>"])
        XCUIDevice.shared.press(.home)
        sleep(4)
        shot("left")
        XCTAssertFalse(systemWindow.exists)
        app.activate()
        sleep(3)
        startFromMenu()
        XCTAssertTrue(systemWindow.waitForExistence(timeout: 5))
    }

    /// The window it shows closes while another app is in front, with its parent's stream still open: it ends, and the parent
    /// is not shown or heard in its place (the probe's log). Needs a server window that opens a window of its own at a tap and
    /// closes that about 20 seconds later (`DM_PIP_CHILD`).
    @MainActor
    func testEndsWhenItsWindowCloses() throws {
        guard ProcessInfo.processInfo.environment["DM_PIP_CHILD"] != nil else { throw XCTSkip("needs a window that opens another") }
        try openWindow((ProcessInfo.processInfo.environment["DM_PIP_ARGUMENTS"] ?? "").split(separator: " ").map(String.init))
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.6, dy: 0.25)).tap()
        sleep(4)
        shot("child")
        startFromMenu()
        XCTAssertTrue(systemWindow.waitForExistence(timeout: 5))
        XCUIDevice.shared.press(.home)
        sleep(3)
        XCTAssertTrue(systemWindow.exists)
        XCTAssertTrue(systemWindow.waitForNonExistence(timeout: 25))
        sleep(4)
        shot("ended")
        app.activate()
        sleep(4)
        shot("parent")
        XCTAssertFalse(systemWindow.exists)
    }
}

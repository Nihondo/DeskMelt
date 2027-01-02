import XCTest
import UIKit

/// The demo window's remote menus (like TextEdit's), behind the Menus button.
final class MenuUITests: XCTestCase {
    @MainActor
    func testChoosingRemoteMenuItems() {
        let app = XCUIApplication()
        app.launchArguments = ["-DMDemoWindow", "-windowSizeMode", "fit"]
        app.launchInEnglish()
        XCTAssertTrue(app.otherElements["RemoteCanvas"].waitForExistence(timeout: 5))
        let log = app.staticTexts["InputLog"]

        app.buttons["Menus"].tap()
        app.buttons["File"].tap()
        app.buttons["Save"].tap()
        XCTAssertTrue(log.label.hasSuffix("menu File > Save"), log.label)

        app.buttons["Menus"].tap()
        app.buttons["File"].tap()
        app.buttons["Open Recent"].tap()
        app.buttons["Notes.rtf"].tap()
        XCTAssertTrue(log.label.hasSuffix("menu File > Open Recent > Notes.rtf"), log.label)

        // A disabled item is not chosen.
        app.buttons["Menus"].tap()
        app.buttons["File"].tap()
        XCTAssertFalse(app.buttons["Revert To"].isEnabled)
    }

    /// Leaves a screenshot of the File menu behind the Menus button when `DM_SCREENSHOT_DIR` is set.
    @MainActor
    func testMenuListScreenshot() throws {
        guard let directory = ProcessInfo.processInfo.environment["DM_SCREENSHOT_DIR"] else { throw XCTSkip("no screenshot directory") }
        let app = XCUIApplication()
        app.launchArguments = ["-DMDemoWindow", "-windowSizeMode", "fit"]
        app.launchInEnglish()
        XCTAssertTrue(app.otherElements["RemoteCanvas"].waitForExistence(timeout: 5))
        app.buttons["Menus"].tap()
        app.buttons["File"].tap()
        sleep(1)
        try XCUIScreen.main.screenshot().pngRepresentation.write(to: URL(fileURLWithPath: directory + "/menu-list.png"))
    }
}


/// DeskMelt's own stage menu and its per-app input controls.
final class ClientMenuUITests: XCTestCase {
    @MainActor
    func testDemoUsesAnEmptyServerStore() {
        let app = XCUIApplication()
        app.launchArguments = ["-DMDemoWindow"]
        app.launchInEnglish()
        XCTAssertTrue(app.otherElements["RemoteCanvas"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.staticTexts["InputLog"].label.contains("demo saved servers 0"))
        app.buttons["StageServers"].tap()
        XCTAssertTrue(app.otherElements["RemoteCanvas"].waitForNonExistence(timeout: 5))
    }

    @MainActor
    func testNativeMenusFollowStageOnPhysicalIPad() throws {
        guard UIDevice.current.userInterfaceIdiom == .pad else { throw XCTSkip("The native menu bar is an iPad interface") }
        XCUIDevice.shared.orientation = .portrait
        let app = XCUIApplication()
        app.launchArguments = ["-DMDemoWindow", "-DMClientMenuVisibilityProbe"]
        app.launchInEnglish()
        let canvas = app.otherElements["RemoteCanvas"]
        XCTAssertTrue(canvas.waitForExistence(timeout: 5))
        let log = app.staticTexts["InputLog"]
        func revealAndCheck(client: Bool) {
            app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: 175, dy: 16)).tap()
            let expected = "native menus client=\(client) application=true remote=\(client)"
            let predicate = NSPredicate { _, _ in
                log.label.components(separatedBy: ", ").last(where: { $0.hasPrefix("native menus ") }) == expected
            }
            XCTAssertEqual(XCTWaiter.wait(for: [XCTNSPredicateExpectation(predicate: predicate, object: nil)], timeout: 5), .completed, log.label)
            app.coordinate(withNormalizedOffset: CGVector(dx: 0.8, dy: 0.7)).tap()
        }
        revealAndCheck(client: true)
        app.buttons["StageServers"].tap()
        XCTAssertTrue(canvas.waitForNonExistence(timeout: 5))
        revealAndCheck(client: false)
        app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "Windows (")).firstMatch.tap()
        XCTAssertTrue(canvas.waitForExistence(timeout: 5))
        revealAndCheck(client: true)
    }

    @MainActor
    func testNativeClientMenuFollowsStageVisibilityAndKeepsTheApplicationMenu() throws {
        guard UIDevice.current.userInterfaceIdiom == .pad else { throw XCTSkip("The native menu bar is an iPad interface") }
        XCUIDevice.shared.orientation = .portrait
        let app = XCUIApplication()
        app.launchArguments = ["-DMDemoWindow", "-DMClientMenuVisibilityProbe"]
        app.launchInEnglish()
        let canvas = app.otherElements["RemoteCanvas"]
        XCTAssertTrue(canvas.waitForExistence(timeout: 5))
        let log = app.staticTexts["InputLog"]
        func waitForMenus(client: Bool, remote: Bool) {
            if client {
                app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: 175, dy: 16)).tap()
            }
            let expected = "native menus client=\(client) application=true remote=\(remote)"
            let matches = NSPredicate { _, _ in
                log.label.components(separatedBy: ", ").last(where: { $0.hasPrefix("native menus ") }) == expected
            }
            let result = XCTWaiter.wait(for: [XCTNSPredicateExpectation(predicate: matches, object: nil)], timeout: 5)
            XCTAssertEqual(result, .completed, log.label)
            if client {
                app.coordinate(withNormalizedOffset: CGVector(dx: 0.8, dy: 0.7)).tap()
            }
        }
        waitForMenus(client: true, remote: true)
        for _ in 0..<2 {
            app.buttons["StageServers"].tap()
            XCTAssertTrue(canvas.waitForNonExistence(timeout: 5))
            // iPadOS defers rebuilding its hidden menu bar until it is revealed from the app name.
            app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: 175, dy: 16)).tap()
            waitForMenus(client: false, remote: false)
            let screenshot = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
            screenshot.name = "Server list native menu bar"
            screenshot.lifetime = .keepAlways
            add(screenshot)
            app.coordinate(withNormalizedOffset: CGVector(dx: 0.8, dy: 0.7)).tap()
            app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "Windows (")).firstMatch.tap()
            XCTAssertTrue(canvas.waitForExistence(timeout: 5))
            waitForMenus(client: true, remote: true)
        }
        // The stage's touch menu continues to work through the existing shared command model.
        app.descendants(matching: .any).matching(identifier: "WindowOptions").firstMatch.tap()
        XCTAssertTrue(app.buttons["StageMenu.settings"].waitForExistence(timeout: 3))
        app.buttons["StageMenu.settings"].tap()
        let settingsBar = app.navigationBars["Settings"]
        XCTAssertTrue(settingsBar.waitForExistence(timeout: 3))
        app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: 175, dy: 16)).tap()
        waitForMenus(client: false, remote: false)
        settingsBar.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).press(
            forDuration: 0.05, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.9)))
        XCTAssertTrue(settingsBar.waitForNonExistence(timeout: 5))
        XCTAssertTrue(canvas.waitForExistence(timeout: 5))
        waitForMenus(client: true, remote: true)
    }

    @MainActor
    func testNativePasteControlDeliversItemProviders() {
        let app = XCUIApplication()
        app.launchArguments = ["-DMDemoWindow", "-DMPasteTest", "-shareClipboard", "YES"]
        app.launchInEnglish()
        let paste = app.buttons["StagePaste"]
        XCTAssertTrue(paste.waitForExistence(timeout: 5))
        let enabled = NSPredicate(format: "enabled == true")
        wait(for: [expectation(for: enabled, evaluatedWith: paste)], timeout: 3)
        // Beside the disc, which is smaller than what takes the touch.
        XCTAssertGreaterThanOrEqual(paste.frame.width, 44)
        paste.coordinate(withNormalizedOffset: CGVector(dx: 0.96, dy: 0.5)).tap()
        let received = NSPredicate(format: "label CONTAINS %@", "pasted text: DeskMelt paste probe")
        wait(for: [expectation(for: received, evaluatedWith: app.staticTexts["InputLog"])], timeout: 5)
    }

    @MainActor
    func testStopViewingIsVisibleWithoutScrollingAndDoesNotCloseRemote() {
        defer { XCUIDevice.shared.orientation = .portrait }
        for orientation in [UIDeviceOrientation.portrait, .landscapeLeft] {
            XCUIDevice.shared.orientation = orientation
            let app = XCUIApplication()
            app.launchArguments = ["-DMDemoWindow", "-DMTextMode", "-closeButtonAction", "closeRemote"]
            app.launchInEnglish()
            XCTAssertTrue(app.otherElements["RemoteCanvas"].waitForExistence(timeout: 5))
            app.textFields["TextInput"].tap()
            app.descendants(matching: .any).matching(identifier: "WindowOptions").firstMatch.tap()
            let actions = app.descendants(matching: .any).matching(identifier: "StageMenu.windowActions").firstMatch
            XCTAssertTrue(actions.waitForExistence(timeout: 3))
            XCTAssertTrue(actions.isHittable, "no swipe or scroll is required")
            actions.tap()
            XCTAssertTrue(app.buttons["Window Picture…"].firstMatch.waitForExistence(timeout: 3))
            // The keyboard shortcut's hidden button under the menu has the same words.
            // So has the bar's ×.
            let sameWords = app.buttons.matching(NSPredicate(format: "label == %@ AND identifier != %@", "Stop Viewing Window", "StageStopViewing"))
                .allElementsBoundByIndex
            guard let stop = sameWords.first(where: \.isHittable) else {
                XCTFail("no swipe or scroll is required")
                return
            }
            let screenshot = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
            screenshot.name = "DeskMelt menu \(orientation.rawValue)"
            screenshot.lifetime = .keepAlways
            add(screenshot)
            // Stop Viewing comes first in the window's submenu (G-121), far from Close on Remote.
            XCTAssertLessThan(stop.frame.minY, app.buttons["Window Picture…"].firstMatch.frame.minY)
            stop.tap()
            XCTAssertTrue(app.otherElements["RemoteCanvas"].waitForNonExistence(timeout: 5))
            XCTAssertFalse(app.staticTexts["InputLog"].label.contains("close remote"))
            app.terminate()
        }
    }

    /// The × at the bar's right end ends the viewing only, whatever the setting of the close button says, and the second of two
    /// quick taps does not end the window that came under it (I-77).
    @MainActor
    func testTheBarsCrossStopsViewingOneWindowAndDoesNotCloseRemote() {
        let app = XCUIApplication()
        app.launchArguments = ["-DMDemoWindow", "-DMMenuTestWindows", "-closeButtonAction", "closeRemote"]
        app.launchInEnglish()
        let cross = app.buttons["StageStopViewing"], switcher = app.buttons["WindowSwitcher"]
        XCTAssertTrue(cross.waitForExistence(timeout: 5))
        XCTAssertEqual(cross.value as? String, "Demo")
        func windowCount() -> Int {
            switcher.tap()
            let crosses = app.buttons.matching(identifier: "SwitcherStopViewing")
            XCTAssertTrue(crosses.firstMatch.waitForExistence(timeout: 3))
            let count = crosses.count
            let screenshot = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
            screenshot.name = "window switcher \(count)"
            screenshot.lifetime = .keepAlways
            add(screenshot)
            return count
        }
        func closeSwitcher() {
            app.coordinate(withNormalizedOffset: CGVector(dx: 0.95, dy: 0.06)).tap()
            XCTAssertTrue(app.buttons["SwitcherStopViewing"].firstMatch.waitForNonExistence(timeout: 3))
        }
        let before = windowCount()
        XCTAssertGreaterThanOrEqual(before, 4)
        // The ×s of the list: each ends its own window, and the list stays.
        app.buttons.matching(identifier: "SwitcherStopViewing").matching(NSPredicate(format: "value == %@", "DemoOtherHost")).firstMatch.tap()
        XCTAssertTrue(app.buttons["DemoOtherHost"].waitForNonExistence(timeout: 3))
        XCTAssertEqual(app.buttons.matching(identifier: "SwitcherStopViewing").count, before - 1)
        app.buttons["Demo"].firstMatch.tap()
        XCTAssertTrue(app.buttons["SwitcherStopViewing"].firstMatch.waitForNonExistence(timeout: 3))
        cross.doubleTap()
        XCTAssertTrue(app.otherElements["RemoteCanvas"].waitForExistence(timeout: 3))
        XCTAssertNotEqual(cross.value as? String, "Demo")
        XCTAssertEqual(windowCount(), before - 2)
        XCTAssertFalse(app.staticTexts["InputLog"].label.contains("close remote"))
    }

    /// G-95: the stage's … › Keyboard submenu holds "Use This Device's Input Method", the same switch as the bar's keyboard button.
    @MainActor
    func testKeyboardSubmenuSwitchesThisDevicesInputMethod() {
        let app = XCUIApplication()
        app.launchArguments = ["-DMDemoWindow"]
        app.launchInEnglish()
        XCTAssertTrue(app.otherElements["RemoteCanvas"].waitForExistence(timeout: 5))
        app.useKeysMode()
        func chooseLocalInput() {
            app.descendants(matching: .any).matching(identifier: "WindowOptions").firstMatch.tap()
            let keyboard = app.descendants(matching: .any).matching(identifier: "StageMenu.keyboard").firstMatch
            XCTAssertTrue(keyboard.waitForExistence(timeout: 3))
            keyboard.tap()
            let row = app.buttons["Use This Device's Input Method"]
            XCTAssertTrue(row.waitForExistence(timeout: 3))
            row.tap()
        }
        chooseLocalInput()
        XCTAssertTrue(app.textFields["TextInput"].waitForExistence(timeout: 5), "the row turns the text mode on")
        chooseLocalInput()
        XCTAssertTrue(app.textFields["TextInput"].waitForNonExistence(timeout: 5), "and off again")
    }

    @MainActor
    func testTouchButtonRemembersAppsAcrossHostsAndCanReturnToDefault() {
        let app = XCUIApplication()
        app.launchArguments = ["-DMDemoWindow", "-DMMenuTestWindows", "-touchMode", "trackpad", "-windowSizeMode", "keep"]
        app.launchInEnglish()
        let touch = app.descendants(matching: .any).matching(identifier: "TouchMode").firstMatch
        XCTAssertTrue(touch.waitForExistence(timeout: 5))
        func mode() -> String { touch.value as? String ?? "" }
        let hadTextField = app.textFields["TextInput"].exists
        XCTAssertTrue(mode().contains("Trackpad"))
        // One tap switches this app from the default (trackpad) to touch.
        touch.tap()
        XCTAssertTrue(mode().contains("Touch"), mode())
        XCTAssertEqual(app.textFields["TextInput"].exists, hadTextField)
        func show(_ name: String) {
            app.buttons["WindowSwitcher"].tap()
            let row = app.buttons[name]
            XCTAssertTrue(row.waitForExistence(timeout: 3))
            row.tap()
        }
        // Another app still has the default.
        show("DemoTerminal")
        XCTAssertTrue(mode().contains("Trackpad"), mode())
        touch.tap()
        XCTAssertTrue(mode().contains("Touch"), mode())
        touch.tap()
        XCTAssertTrue(mode().contains("Trackpad"), mode())
        // The first app on another host keeps what it was given.
        show("DemoOtherHost")
        XCTAssertTrue(mode().contains("Touch"), mode())
        // A long press offers the default again.
        touch.press(forDuration: 1)
        app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "Use Default (")).firstMatch.tap()
        XCTAssertTrue(mode().contains("Trackpad"), mode())
        show("DemoTerminal")
        XCTAssertTrue(mode().contains("Trackpad"), mode())
    }

    @MainActor
    func testEntireDisplayOmitsWindowSizeAndRemoteWindowCommands() {
        let app = XCUIApplication()
        app.launchArguments = ["-DMDemoWindow", "-DMMenuTestWindows"]
        app.launchInEnglish()
        func open(_ submenu: String) {
            app.descendants(matching: .any).matching(identifier: "WindowOptions").firstMatch.tap()
            app.descendants(matching: .any).matching(identifier: submenu).firstMatch.tap()
        }
        func row(_ title: String) -> XCUIElement {
            app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", title)).firstMatch
        }
        func closeMenu() { app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.95)).tap() }
        let switcher = app.buttons["WindowSwitcher"]
        XCTAssertTrue(switcher.waitForExistence(timeout: 5))
        // An ordinary window has them all, found the same way.
        open("StageMenu.display")
        XCTAssertTrue(row("Keep Remote Size").waitForExistence(timeout: 3))
        closeMenu()
        open("StageMenu.windowActions")
        XCTAssertTrue(row("Minimize on Remote").waitForExistence(timeout: 3))
        XCTAssertTrue(row("Close on Remote").exists)
        closeMenu()

        switcher.tap()
        app.buttons["DemoDisplay"].tap()
        open("StageMenu.display")
        XCTAssertTrue(row("Show Whole Window").waitForExistence(timeout: 3))
        XCTAssertFalse(row("Keep Remote Size").exists)
        closeMenu()
        open("StageMenu.windowActions")
        XCTAssertTrue(row("Stop Viewing").waitForExistence(timeout: 3))
        XCTAssertFalse(row("Minimize on Remote").exists)
        XCTAssertFalse(row("Close on Remote").exists)
    }

    @MainActor
    func testToolbarFitsOneRowAndKeeps44PointTargets() {
        defer { XCUIDevice.shared.orientation = .portrait }
        let layouts: [(UIDeviceOrientation, Bool)] = [(.portrait, true), (.portrait, false), (.landscapeLeft, true), (.landscapeLeft, false)]
        for (orientation, sharesClipboard) in layouts {
            XCUIDevice.shared.orientation = orientation
            let app = XCUIApplication()
            app.launchArguments = ["-DMDemoWindow", "-windowSizeMode", "fit", "-shareClipboard", sharesClipboard ? "YES" : "NO"]
            app.launchInEnglish()
            let options = app.descendants(matching: .any).matching(identifier: "WindowOptions").firstMatch
            let touch = app.descendants(matching: .any).matching(identifier: "TouchMode").firstMatch
            XCTAssertTrue(touch.waitForExistence(timeout: 5))
            let positioned = NSPredicate { _, _ in
                let difference = touch.frame.midY - options.frame.midY
                return abs(difference) < 2
            }
            wait(for: [expectation(for: positioned, evaluatedWith: nil)], timeout: 3)
            var buttons = [options, touch, app.buttons["StageServers"], app.buttons["StageKeyboard"], app.buttons["WindowSwitcher"]]
            let menus = app.buttons["Menus"]
            if menus.exists {
                buttons.append(menus)
            } else {
                // A regular-width iPhone shows the remote menu strip instead of the compact button.
                XCTAssertTrue(app.buttons["File"].waitForExistence(timeout: 5))
            }
            if sharesClipboard { buttons.append(app.buttons["StagePaste"]) }
            for (left, right) in zip(buttons, buttons.dropFirst()) {
                // All controls stay on the same row, including Servers and the window switcher.
                XCTAssertEqual(left.frame.midY, right.frame.midY, accuracy: 2)
            }
            for button in buttons {
                XCTAssertGreaterThanOrEqual(button.frame.width, 44)
                XCTAssertGreaterThanOrEqual(button.frame.height, 44)
            }
            let switcher = app.buttons["WindowSwitcher"]
            // The window's title is at the other end of the bar, never between the buttons (I-74).
            XCTAssertEqual(switcher.frame.width, 44, accuracy: 1)
            let row = buttons.sorted { $0.frame.minX < $1.frame.minX }
            XCTAssertEqual(row.prefix(2).map(\.identifier), ["StageServers", "WindowSwitcher"])
            XCTAssertEqual(row.last?.identifier, "WindowOptions")
            // The × is at the other end, with the bar's own button beside it where the title keeps its width (I-77).
            let cross = app.buttons["StageStopViewing"]
            XCTAssertEqual(cross.frame.midY, options.frame.midY, accuracy: 2)
            XCTAssertGreaterThanOrEqual(cross.frame.width, 44)
            XCTAssertGreaterThanOrEqual(cross.frame.minX, options.frame.maxX)
            let hide = app.buttons["StageHideToolbar"]
            XCTAssertEqual(hide.exists, UIDevice.current.userInterfaceIdiom == .pad || orientation != .portrait)
            if hide.exists { XCTAssertLessThanOrEqual(hide.frame.maxX, cross.frame.minX) }
            XCTAssertLessThan(options.frame.maxX - app.buttons["StageServers"].frame.minX, 9 * 46 + 8)
            XCTAssertTrue((switcher.value as? String)?.contains("Demo") == true)
            let screenshot = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
            screenshot.name = "DeskMelt toolbar \(orientation.rawValue) clipboard \(sharesClipboard)"
            screenshot.lifetime = .keepAlways
            add(screenshot)
            app.terminate()
        }
    }

    @MainActor
    func testTouchModeChangeReleasesDragAndStopsMomentum() {
        let app = XCUIApplication()
        app.launchArguments = ["-DMDemoWindow", "-DMTouchModeProbe"]
        app.launchInEnglish()
        let log = app.staticTexts["InputLog"]
        XCTAssertTrue(log.waitForExistence(timeout: 5))
        let passed = NSPredicate(format: "label CONTAINS %@", "touch mode probe passed")
        wait(for: [expectation(for: passed, evaluatedWith: log)], timeout: 5)
    }

    /// The ring around the finger (or the cursor) goes through resting, long press, drag and the end, with the mouse input.
    @MainActor
    func testTheRingFollowsALongPressAndADrag() {
        let app = XCUIApplication()
        app.launchArguments = ["-DMDemoWindow", "-DMFeedbackProbe"]
        app.launchInEnglish()
        let log = app.staticTexts["InputLog"]
        XCTAssertTrue(log.waitForExistence(timeout: 5))
        let passed = NSPredicate(format: "label CONTAINS %@", "feedback probe passed")
        wait(for: [expectation(for: passed, evaluatedWith: log)], timeout: 10)
    }

    @MainActor
    func testZoomedInFitViewMovesWithTwoFingersInTouchModeAndScrollsInTrackpadMode() {
        let app = XCUIApplication()
        app.launchArguments = ["-DMDemoWindow", "-DMViewProbe"]
        app.launchInEnglish()
        let log = app.staticTexts["InputLog"]
        XCTAssertTrue(log.waitForExistence(timeout: 5))
        let passed = NSPredicate(format: "label CONTAINS %@", "view probe passed")
        wait(for: [expectation(for: passed, evaluatedWith: log)], timeout: 10)
    }

    /// Fit mode zooms by pinching too, and Show Whole Window brings the whole window back; neither sends anything.
    @MainActor
    func testPinchZoomsInFitModeAndShowWholeWindowResetsIt() {
        let app = XCUIApplication()
        app.launchArguments = ["-DMDemoWindow", "-windowSizeMode", "fit", "-DMNavigatorFadeDelay", "600"]
        app.launchInEnglish()
        app.useKeysMode()
        let canvas = app.otherElements["RemoteCanvas"]
        XCTAssertTrue(canvas.waitForExistence(timeout: 5))
        func zoom() -> Double {
            Double((canvas.value as? String ?? "").split(separator: ",").first.map(String.init) ?? "") ?? 0
        }
        XCTAssertEqual(zoom(), 1, accuracy: 0.01)
        let log = app.staticTexts["InputLog"]
        let before = log.label
        canvas.pinch(withScale: 2.5, velocity: 2)
        XCTAssertGreaterThan(zoom(), 1.5)
        XCTAssertEqual(log.label, before, "pinching sends nothing to the remote window")
        let options = app.descendants(matching: .any).matching(identifier: "WindowOptions").firstMatch
        options.tap()
        app.descendants(matching: .any).matching(identifier: "StageMenu.display").firstMatch.tap()
        let whole = app.buttons["Show Whole Window"]
        XCTAssertTrue(whole.waitForExistence(timeout: 3))
        XCTAssertTrue(whole.isEnabled)
        whole.tap()
        let reset = NSPredicate(format: "value BEGINSWITH %@", "1.00")
        wait(for: [expectation(for: reset, evaluatedWith: canvas)], timeout: 3)
        XCTAssertEqual(log.label, before)
        options.tap()
        app.descendants(matching: .any).matching(identifier: "StageMenu.display").firstMatch.tap()
        XCTAssertTrue(app.buttons["Show Whole Window"].waitForExistence(timeout: 3))
        XCTAssertFalse(app.buttons["Show Whole Window"].isEnabled, "nothing to reset at the whole window")
    }

    @MainActor
    func testTrackpadScrollsAtTheEdgesOfAZoomedInView() {
        let app = XCUIApplication()
        app.launchArguments = ["-DMDemoWindow", "-DMEdgeScrollProbe"]
        app.launchInEnglish()
        let log = app.staticTexts["InputLog"]
        XCTAssertTrue(log.waitForExistence(timeout: 5))
        let passed = NSPredicate(format: "label CONTAINS %@", "edge scroll probe passed")
        wait(for: [expectation(for: passed, evaluatedWith: log)], timeout: 15)
    }

    @MainActor
    func testNativeCommandsKeepTheirTargetAcrossRebuildAndDoNotFallBackAfterClose() {
        let app = XCUIApplication()
        app.launchArguments = ["-DMDemoWindow", "-DMDemoDialog", "-DMMenuTestWindows", "-DMStageMenuProbe"]
        app.launchInEnglish()
        let log = app.staticTexts["InputLog"]
        XCTAssertTrue(log.waitForExistence(timeout: 5))
        XCTAssertTrue(log.label.contains("client menu probe passed"), log.label)
    }

    @MainActor
    func testSettingsOpenFromTheStageAndAppControlsStaySeparate() {
        let app = XCUIApplication()
        app.launchArguments = ["-DMDemoWindow"]
        app.launchInEnglish()
        let options = app.descendants(matching: .any).matching(identifier: "WindowOptions").firstMatch
        if !options.waitForExistence(timeout: 5) { print(app.debugDescription) }
        XCTAssertTrue(options.exists)
        // G-95: the app's controls are submenus of "…"; "App Controls…" is no row of it any more.
        app.descendants(matching: .any).matching(identifier: "WindowOptions").firstMatch.tap()
        XCTAssertFalse(app.buttons["App Controls…"].exists)
        app.descendants(matching: .any).matching(identifier: "StageMenu.gameController").firstMatch.tap()
        XCTAssertTrue(app.buttons["Show On-Screen Game Pad"].waitForExistence(timeout: 3))
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
        app.descendants(matching: .any).matching(identifier: "WindowOptions").firstMatch.tap()
        app.descendants(matching: .any).matching(identifier: "StageMenu.keyPalette").firstMatch.tap()
        let float = app.buttons["Float Key Palette"]
        XCTAssertTrue(float.waitForExistence(timeout: 3))
        float.tap()
        XCTAssertTrue(app.otherElements["FloatingKeyPalette"].waitForExistence(timeout: 5))
        // The app now remembers something: Settings › App Settings lists it and opens its controls (Q10).
        app.descendants(matching: .any).matching(identifier: "WindowOptions").firstMatch.tap()
        app.buttons["Settings…"].tap()
        app.buttons["App Settings"].tap()
        XCTAssertTrue(app.navigationBars["App Settings"].waitForExistence(timeout: 3))
        let row = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "TextEdit")).allElementsBoundByIndex.first { $0.isHittable }
        XCTAssertNotNil(row, app.debugDescription)
        row?.tap()
        let floating = app.switches["Float Key Palette"]
        XCTAssertTrue(floating.waitForExistence(timeout: 3))
        XCTAssertEqual(floating.value as? String, "1")
        // The game pad row is below the sheet's edge, and a List makes no row it does not show: scroll to it.
        let pad = app.switches["Show On-Screen Game Pad"]
        if !pad.exists { floating.swipeUp() }
        XCTAssertTrue(pad.waitForExistence(timeout: 3))
        app.navigationBars.buttons.element(boundBy: 0).tap()
        app.navigationBars.buttons.element(boundBy: 0).tap()
        XCTAssertTrue(app.buttons["Game Controller"].waitForExistence(timeout: 3))
        // The stage bar has a Touch button too, behind the sheet: the page row is the one that can be hit.
        let touchPage = app.buttons.matching(NSPredicate(format: "label == %@", "Touch")).allElementsBoundByIndex.first { $0.isHittable }
        XCTAssertNotNil(touchPage)
        touchPage?.tap()
        XCTAssertTrue(app.staticTexts["Default Touch"].waitForExistence(timeout: 3))
    }
}

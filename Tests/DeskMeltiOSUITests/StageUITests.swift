import XCTest

final class StatisticsUITests: XCTestCase {
    @MainActor
    func testCompactStatisticsFollowAllFourCorners() {
        for corner in ["topLeading", "topTrailing", "bottomLeading", "bottomTrailing"] {
            let app = XCUIApplication()
            app.launchArguments = ["-DMDemoWindow", "-windowSizeMode", "keep", "-showStatistics", "YES",
                                   "-statisticsStyle", "compact", "-statisticsCorner", corner]
            app.launchInEnglish()
            app.useKeysMode()
            let canvas = app.otherElements["RemoteCanvas"]
            let summary = app.staticTexts["StatisticsSummary"]
            XCTAssertTrue(summary.waitForExistence(timeout: 5))
            XCTAssertEqual(summary.label, "60 fps  19 ms")
            if corner.hasPrefix("top") {
                XCTAssertLessThan(summary.frame.midY, canvas.frame.midY)
            } else {
                XCTAssertGreaterThan(summary.frame.midY, canvas.frame.midY)
            }
            if corner.hasSuffix("Leading") {
                XCTAssertLessThan(summary.frame.midX, canvas.frame.midX)
            } else {
                XCTAssertGreaterThan(summary.frame.midX, canvas.frame.midX)
            }
            app.terminate()
        }
    }

    @MainActor
    func testDetailedStatisticsAndBottomPlacementAboveTextBar() {
        let app = XCUIApplication()
        app.launchArguments = ["-DMDemoWindow", "-DMTextMode", "-windowSizeMode", "keep", "-showStatistics", "YES",
                               "-statisticsStyle", "detailed", "-statisticsCorner", "bottomTrailing"]
        app.launchInEnglish()
        let field = app.textFields["TextInput"]
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        let detail = app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH %@", "demo ")).firstMatch
        XCTAssertTrue(detail.waitForExistence(timeout: 5))
        XCTAssertFalse(app.staticTexts["StatisticsSummary"].exists)
        XCTAssertLessThan(detail.frame.maxY, field.frame.minY)
    }
}

/// Drives the stage with a demo window (no server): `-DMDemoWindow` in DEBUG builds.
final class StageUITests: XCTestCase {
    @MainActor
    func testKeepRemoteSizeZoomsWithPinch() throws {
        let app = XCUIApplication()
        app.launchArguments = ["-DMDemoWindow", "-windowSizeMode", "keep"]
        app.launchInEnglish()
        app.useKeysMode()
        let canvas = app.otherElements["RemoteCanvas"]
        XCTAssertTrue(canvas.waitForExistence(timeout: 5))
        let start = try zoom(canvas)
        canvas.pinch(withScale: 2, velocity: 0.5)
        let zoomedIn = try zoom(canvas)
        canvas.pinch(withScale: 2, velocity: 0.5)
        let zoomedFurther = try zoom(canvas)
        canvas.pinch(withScale: 0.1, velocity: -2)
        let zoomedOut = try zoom(canvas)
        XCTAssertGreaterThan(zoomedIn, start * 1.3)
        XCTAssertGreaterThan(zoomedFurther, zoomedIn * 1.3)
        // Never smaller than the whole window.
        XCTAssertEqual(zoomedOut, start, accuracy: 0.01)
    }

    /// The usual way: a window opens fitted to the screen, then the window options switch it to the remote size.
    @MainActor
    func testSwitchingToKeepRemoteSizeThenPinching() throws {
        let app = XCUIApplication()
        app.launchArguments = ["-DMDemoWindow", "-windowSizeMode", "fit"]
        app.launchInEnglish()
        app.useKeysMode()
        let canvas = app.otherElements["RemoteCanvas"]
        XCTAssertTrue(canvas.waitForExistence(timeout: 5))
        app.descendants(matching: .any).matching(identifier: "WindowOptions").firstMatch.tap()
        app.descendants(matching: .any).matching(identifier: "StageMenu.display").firstMatch.tap()
        app.buttons["Keep Remote Size"].tap()
        sleep(2)
        let start = try zoom(canvas)
        canvas.pinch(withScale: 2, velocity: 0.5)
        let zoomedIn = try zoom(canvas)
        print("switched: \(start) → \(zoomedIn)")
        XCTAssertGreaterThan(zoomedIn, start * 1.3)
    }

    /// Going back to Fit asks the server for the stage's size again although the stage itself did not change.
    @MainActor
    func testSwitchingBackToFitResizesTheRemoteWindowAgain() throws {
        let app = XCUIApplication()
        app.launchArguments = ["-DMDemoWindow", "-windowSizeMode", "fit"]
        app.launchInEnglish()
        app.useKeysMode()
        XCTAssertTrue(app.otherElements["RemoteCanvas"].waitForExistence(timeout: 5))
        let log = app.staticTexts["InputLog"]
        func resizes() -> [String] {
            log.label.components(separatedBy: ", ").filter { $0.hasPrefix("resize ") }
        }
        // The window opens fitted to the stage.
        let start = NSPredicate { _, _ in !resizes().isEmpty }
        wait(for: [expectation(for: start, evaluatedWith: nil)], timeout: 5)
        let fitted = try XCTUnwrap(resizes().first)
        app.descendants(matching: .any).matching(identifier: "WindowOptions").firstMatch.tap()
        app.descendants(matching: .any).matching(identifier: "StageMenu.display").firstMatch.tap()
        app.buttons["Keep Remote Size"].tap()
        // Keep gives the remote window its own size back (the demo window is 1400 x 1000).
        let restored = NSPredicate { _, _ in resizes().last == "resize 1400x1000" }
        wait(for: [expectation(for: restored, evaluatedWith: nil)], timeout: 5)
        app.descendants(matching: .any).matching(identifier: "WindowOptions").firstMatch.tap()
        app.descendants(matching: .any).matching(identifier: "StageMenu.display").firstMatch.tap()
        app.buttons["Keep Remote Size"].tap()  // checked: the same row switches back to Fit
        let refitted = NSPredicate { _, _ in resizes().last == fitted }
        wait(for: [expectation(for: refitted, evaluatedWith: nil)], timeout: 5)
        XCTAssertEqual(resizes().count, 3)
    }

    /// Two fingers always scroll the remote window, so the visible part of a zoomed video is moved on a map of it.
    @MainActor
    func testNavigatorMovesTheZoomedVideo() throws {
        let app = XCUIApplication()
        app.launchArguments = ["-DMDemoWindow", "-windowSizeMode", "keep", "-DMNavigatorFadeDelay", "60"]
        app.launchInEnglish()
        app.useKeysMode()
        let canvas = app.otherElements["RemoteCanvas"]
        XCTAssertTrue(canvas.waitForExistence(timeout: 5))
        let navigator = app.otherElements["ViewportNavigator"]
        // All of the window is visible: no map.
        XCTAssertFalse(navigator.exists)
        canvas.pinch(withScale: 2, velocity: 0.5)
        XCTAssertTrue(navigator.waitForExistence(timeout: 5))
        let log = app.staticTexts["InputLog"].label
        let start = try position(navigator).x
        navigator.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
            .press(forDuration: 0.05, thenDragTo: navigator.coordinate(withNormalizedOffset: CGVector(dx: 0.95, dy: 0.5)))
        let right = try position(navigator).x
        XCTAssertGreaterThan(right, start)
        // Touching the map outside the visible part moves the part there.
        navigator.coordinate(withNormalizedOffset: CGVector(dx: 0.02, dy: 0.5)).tap()
        XCTAssertLessThan(try position(navigator).x, right)
        XCTAssertEqual(app.staticTexts["InputLog"].label, log)
        // Back to the whole window: the map goes away.
        canvas.pinch(withScale: 0.1, velocity: -2)
        XCTAssertTrue(navigator.waitForNonExistence(timeout: 5))
    }

    /// The map fades when left alone; a tap where it was then reaches the remote window, and one elsewhere shows it again.
    @MainActor
    func testNavigatorFadesAndLetsTouchesThrough() throws {
        let app = XCUIApplication()
        // Long enough to find the map after the pinch, whose synthesis takes seconds.
        app.launchArguments = ["-DMDemoWindow", "-windowSizeMode", "keep", "-DMNavigatorFadeDelay", "3"]
        app.launchInEnglish()
        app.useKeysMode()
        let canvas = app.otherElements["RemoteCanvas"]
        XCTAssertTrue(canvas.waitForExistence(timeout: 5))
        let navigator = app.otherElements["ViewportNavigator"]
        // Cover even a tall phone canvas: the vanished map must be over video, not a letterbox that rejects input.
        canvas.pinch(withScale: 3, velocity: 0.5)
        XCTAssertTrue(navigator.waitForExistence(timeout: 5))
        let frame = navigator.frame
        XCTAssertTrue(navigator.waitForNonExistence(timeout: 6))
        let log = app.staticTexts["InputLog"].label
        app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: frame.midX, dy: frame.midY)).tap()
        XCTAssertNotEqual(app.staticTexts["InputLog"].label, log)
        XCTAssertFalse(navigator.exists)
        canvas.coordinate(withNormalizedOffset: CGVector(dx: 0.3, dy: 0.3)).tap()
        XCTAssertTrue(navigator.waitForExistence(timeout: 2))
    }

    /// The map's value is where the visible part starts, in percent of the video: "x, y".
    @MainActor
    private func position(_ navigator: XCUIElement) throws -> (x: Double, y: Double) {
        let parts = (navigator.value as? String ?? "").split(separator: ",").map { Double($0.trimmingCharacters(in: .whitespaces)) }
        return try (XCTUnwrap(parts.first ?? nil), XCTUnwrap(parts.last ?? nil))
    }

    private func zoom(_ canvas: XCUIElement) throws -> Double {
        // "zoom, keyboard shift"
        try XCTUnwrap(Double((canvas.value as? String ?? "").split(separator: ",").first ?? ""))
    }

    /// On an iPhone the software keyboard and the text bar covered the buttons of the message over a window (W-136,
    /// 2026-12-30): the keyboard goes while the message is up and comes back after it.
    @MainActor
    func testTheKeyboardMakesRoomForTheMessageOverAWindow() {
        let app = XCUIApplication()
        app.launchArguments = ["-DMDemoWindow", "-DMTextMode", "-DMDemoConsent"]
        app.launchInEnglish()
        let field = app.textFields["TextInput"]
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        func hasFocus() -> Bool { field.value(forKey: "hasKeyboardFocus") as? Bool == true }
        func waitForFocus(_ expected: Bool) -> Bool {
            let end = Date().addingTimeInterval(5)
            while hasFocus() != expected, Date() < end { Thread.sleep(forTimeInterval: 0.2) }
            return hasFocus() == expected
        }
        let allow = app.buttons["Allow"], notNow = app.buttons["Not Now"]
        for orientation in [UIDeviceOrientation.portrait, .landscapeLeft] {
            XCUIDevice.shared.orientation = orientation
            XCTAssertTrue(allow.waitForExistence(timeout: 10))
            XCTAssertTrue(waitForFocus(false))
            Thread.sleep(forTimeInterval: 1)
            let attachment = XCTAttachment(screenshot: app.screenshot())
            attachment.name = "message \(orientation.rawValue)"
            attachment.lifetime = .keepAlways
            add(attachment)
            for button in [allow, notNow] {
                XCTAssertTrue(app.frame.contains(button.frame), "\(button.frame)")
                XCTAssertLessThanOrEqual(button.frame.maxY, field.frame.minY, "above the text bar")
            }
        }
        XCUIDevice.shared.orientation = .portrait
        Thread.sleep(forTimeInterval: 1)
        notNow.tap()
        XCTAssertTrue(allow.waitForNonExistence(timeout: 5))
        XCTAssertTrue(waitForFocus(true), "the keyboard is back")
    }
}

/// A dialog of the demo window (at 300, 200 in a 1400 × 1000 window, 400 × 300) floats where it is on the remote Mac.
final class DialogUITests: XCTestCase {
    /// The dialog is placed after its window's video has been laid out, a moment after it appears.
    @MainActor
    private func waitForLayout(of dialog: XCUIElement) -> Bool {
        guard dialog.waitForExistence(timeout: 5) else { return false }
        let deadline = Date().addingTimeInterval(3)
        while Date() < deadline {
            if dialog.frame.width > 0 { return true }
        }
        return false
    }

    @MainActor
    func testDialogKeepsItsPlaceRelativeToItsWindow() {
        for sizeMode in ["fit", "keep"] {
            let app = XCUIApplication()
            app.launchArguments = ["-DMDemoWindow", "-DMDemoDialog", "-windowSizeMode", sizeMode]
            app.launchInEnglish()
            app.useKeysMode()
            let canvas = app.otherElements["RemoteCanvas"]
            let dialog = app.otherElements["RemoteDialog"]
            XCTAssertTrue(waitForLayout(of: dialog))
            let space = canvas.frame
            // Fit receives the demo server's resize acknowledgement; Keep retains the original 1400 × 1000 window.
            let remoteSize = sizeMode == "fit" ? space.size : CGSize(width: 1400, height: 1000)
            let scale = min(space.width / remoteSize.width, space.height / remoteSize.height)
            let shown = CGRect(x: space.midX - remoteSize.width * scale / 2,
                               y: space.midY - remoteSize.height * scale / 2,
                               width: remoteSize.width * scale, height: remoteSize.height * scale)
            var expected = CGRect(x: shown.minX + 300 * scale, y: shown.minY + 200 * scale,
                                  width: 400 * scale, height: 300 * scale)
            // A phone cannot always fit the dialog at its remote position; it stays inside the visible canvas.
            let fit = min(space.width / expected.width, space.height / expected.height, 1)
            expected.size = CGSize(width: expected.width * fit, height: expected.height * fit)
            expected.origin.x = min(max(expected.minX, space.minX), space.maxX - expected.width)
            expected.origin.y = min(max(expected.minY, space.minY), space.maxY - expected.height)
            XCTAssertEqual(dialog.frame.minX, expected.minX, accuracy: 2, sizeMode)
            XCTAssertEqual(dialog.frame.minY, expected.minY, accuracy: 2, sizeMode)
            XCTAssertEqual(dialog.frame.width, expected.width, accuracy: 2, sizeMode)
            XCTAssertEqual(dialog.frame.height, expected.height, accuracy: 2, sizeMode)
            app.terminate()
        }
    }

    /// A dialog without a title bar of its own gets no close button: only its window has one.
    @MainActor
    func testADialogWithoutATitleBarHasNoCloseButton() {
        let app = XCUIApplication()
        app.launchArguments = ["-DMDemoWindow", "-DMDemoDialog", "-windowSizeMode", "fit"]
        app.launchInEnglish()
        app.useKeysMode()
        XCTAssertTrue(waitForLayout(of: app.otherElements["RemoteDialog"]))
        XCTAssertEqual(app.buttons.matching(identifier: "WindowButton.close").count, 1)
    }
}

/// A child window with a title bar of its own (a settings window) gets a stage of its own (`ChildStage`, I-60): it is shown
/// in place of its window, with its close button only, and closing it shows its window again.
final class StagedChildUITests: XCTestCase {
    @MainActor
    private func launch(closeButtonAction: String) -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-DMDemoWindow", "-DMDemoStagedDialog", "-windowSizeMode", "fit", "-closeButtonAction", closeButtonAction]
        app.launchInEnglish()
        app.useKeysMode()
        return app
    }

    @MainActor
    private func shownTitle(_ app: XCUIApplication) -> String {
        app.buttons["WindowSwitcher"].value as? String ?? ""
    }

    /// By default the close button drawn over macOS's sharing indicator only stops viewing the window; its window comes back.
    /// A child stage whose stream starts after the user went back to the server list waits in the list (Codex R12); one
    /// that starts while its window is shown comes up.
    @MainActor
    func testALateChildStageDoesNotReopenTheStageFromTheServerList() {
        let app = XCUIApplication()
        app.launchArguments = ["-DMDemoWindow", "-DMDemoLateStagedDialog", "10", "-windowSizeMode", "fit"]
        app.launchInEnglish()
        XCTAssertTrue(app.otherElements["RemoteCanvas"].waitForExistence(timeout: 5))
        app.buttons["StageServers"].tap()
        XCTAssertTrue(app.otherElements["RemoteCanvas"].waitForNonExistence(timeout: 5))
        // The child's stream starts 10 s after the launch, with the server list shown.
        let arrived = XCTNSPredicateExpectation(predicate: NSPredicate(format: "label CONTAINS %@", "late child presented"),
                                                object: app.staticTexts["InputLog"])
        XCTAssertEqual(XCTWaiter().wait(for: [arrived], timeout: 15), .completed, "the late child never came")
        XCTAssertFalse(app.otherElements["RemoteCanvas"].waitForExistence(timeout: 2), "the late child opened the stage again")
    }

    @MainActor
    func testALateChildStageComesUpOverItsShownWindow() {
        let app = XCUIApplication()
        app.launchArguments = ["-DMDemoWindow", "-DMDemoLateStagedDialog", "-windowSizeMode", "fit"]
        app.launchInEnglish()
        app.useKeysMode()
        XCTAssertTrue(app.otherElements["RemoteCanvas"].waitForExistence(timeout: 5))
        let late = XCTNSPredicateExpectation(predicate: NSPredicate(format: "value CONTAINS %@", "Late Settings"),
                                             object: app.buttons["WindowSwitcher"])
        XCTAssertEqual(XCTWaiter().wait(for: [late], timeout: 8), .completed, "shown: \(shownTitle(app))")
    }

    @MainActor
    func testTheCloseButtonStopsViewingAndShowsItsWindow() {
        let app = launch(closeButtonAction: "stopViewing")
        XCTAssertFalse(app.otherElements["RemoteDialog"].exists)
        let switcher = app.buttons["WindowSwitcher"]
        XCTAssertTrue(switcher.waitForExistence(timeout: 5))
        XCTAssertTrue(shownTitle(app).hasPrefix("Settings — TextEdit"), shownTitle(app))
        let closes = app.buttons.matching(identifier: "WindowButton.close")
        XCTAssertTrue(closes.firstMatch.waitForExistence(timeout: 5))
        XCTAssertEqual(closes.count, 1)
        XCTAssertEqual(app.buttons.matching(identifier: "WindowButton.minimize").count, 0)
        closes.firstMatch.tap()
        let back = NSPredicate { _, _ in self.shownTitle(app).hasPrefix("Demo — TextEdit") }
        XCTAssertEqual(XCTWaiter().wait(for: [XCTNSPredicateExpectation(predicate: back, object: nil)], timeout: 3), .completed,
                       shownTitle(app))
        let log = app.staticTexts["InputLog"]
        XCTAssertFalse(log.exists && log.label.contains("close remote"), log.label)
    }

    /// Touching and holding the close button closes on the remote Mac whatever the setting; it is still viewed here until
    /// its stream ends.
    @MainActor
    func testLongPressOnTheCloseButtonClosesOnTheRemoteMac() {
        let app = launch(closeButtonAction: "stopViewing")
        let close = app.buttons.matching(identifier: "WindowButton.close").firstMatch
        XCTAssertTrue(close.waitForExistence(timeout: 5))
        close.press(forDuration: 1)
        let log = app.staticTexts["InputLog"]
        XCTAssertTrue(log.label.hasSuffix("close remote 6"), log.label)
        XCTAssertTrue(shownTitle(app).hasPrefix("Settings — TextEdit"), shownTitle(app))
    }

    /// With the setting, the close button closes it on the remote Mac.
    @MainActor
    func testTheCloseButtonClosesOnTheRemoteMac() {
        let app = launch(closeButtonAction: "closeRemote")
        let close = app.buttons.matching(identifier: "WindowButton.close").firstMatch
        XCTAssertTrue(close.waitForExistence(timeout: 5))
        close.tap()
        let log = app.staticTexts["InputLog"]
        XCTAssertTrue(log.label.hasSuffix("close remote 6"), log.label)
    }
}


/// The bar above the remote window can be hidden to give the window the room, and a faint handle brings it back.
final class ToolbarVisibilityUITests: XCTestCase {
    @MainActor
    func testHidingTheToolbarGivesTheWindowTheRoomAndTheHandleBringsItBack() {
        let app = XCUIApplication()
        app.launchArguments = ["-DMDemoWindow", "-windowSizeMode", "keep"]
        app.launchInEnglish()
        app.useKeysMode()
        let canvas = app.otherElements["RemoteCanvas"]
        XCTAssertTrue(canvas.waitForExistence(timeout: 5))
        let options = app.descendants(matching: .any).matching(identifier: "WindowOptions").firstMatch
        XCTAssertTrue(options.exists)
        let heightWithBar = canvas.frame.height
        options.tap()
        app.buttons.matching(NSPredicate(format: "label == %@ AND identifier != %@", "Hide Toolbar", "StageHideToolbar")).firstMatch.tap()
        let handle = app.buttons["ShowToolbar"]
        XCTAssertTrue(handle.waitForExistence(timeout: 5))
        XCTAssertFalse(options.exists)
        XCTAssertGreaterThan(canvas.frame.height, heightWithBar)
        handle.tap()
        XCTAssertTrue(options.waitForExistence(timeout: 5))
        XCTAssertFalse(handle.exists)
        // The bar's own button does the same, where there is room for it.
        let hide = app.buttons["StageHideToolbar"]
        guard hide.exists else { return }
        hide.tap()
        XCTAssertTrue(handle.waitForExistence(timeout: 5))
        XCTAssertFalse(options.exists)
    }
}

/// A window button the video was scrolled away from (behind the bar) takes no touches: the bar's Servers button below
/// it still goes back to the list instead of closing, minimizing or resizing the remote window.
final class HiddenWindowButtonUITests: XCTestCase {
    @MainActor
    func testButtonsScrolledBehindTheBarDoNotTakeTheBarsTaps() {
        let app = XCUIApplication()
        app.launchArguments = ["-DMDemoWindow", "-windowSizeMode", "keep", "-touchMode", "oneFingerScroll",
                               "-closeButtonAction", "stopViewing", "-DMNavigatorFadeDelay", "600"]
        app.launchInEnglish()
        app.useKeysMode()
        let canvas = app.otherElements["RemoteCanvas"]
        XCTAssertTrue(canvas.waitForExistence(timeout: 5))
        // A phone's tall viewport needs more zoom before the video can pan vertically.
        canvas.pinch(withScale: 4, velocity: 1)
        let navigator = app.otherElements["ViewportNavigator"]
        XCTAssertTrue(navigator.waitForExistence(timeout: 5))
        // The view to the top-left corner of the video, then down the map: the video, and the buttons with it, move up
        // under the bar.
        navigator.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
            .press(forDuration: 0.05, thenDragTo: navigator.coordinate(withNormalizedOffset: CGVector(dx: -1, dy: -1)))
        let close = app.buttons["WindowButton.close"]
        XCTAssertTrue(close.exists)
        var steps = 0
        while close.exists, steps < 20 {
            let origin = navigator.coordinate(withNormalizedOffset: CGVector(dx: 0.1, dy: 0.1))
            origin.press(forDuration: 0.05, thenDragTo: origin.withOffset(CGVector(dx: 0, dy: 3)))
            steps += 1
        }
        if close.exists {
            let attachment = XCTAttachment(screenshot: app.screenshot())
            attachment.name = "Window button still visible"
            attachment.lifetime = .keepAlways
            add(attachment)
        }
        XCTAssertFalse(close.exists, "the close button is still there after \(steps) steps; canvas: \(canvas.value ?? "nil"), navigator: \(navigator.frame), close: \(close.frame)")
        // Where it was is where the Servers button is: the tap goes to the Servers button.
        app.buttons["Servers"].tap()
        XCTAssertTrue(app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "Windows")).firstMatch
            .waitForExistence(timeout: 5), "the window was closed instead of going back to the list")
    }
}

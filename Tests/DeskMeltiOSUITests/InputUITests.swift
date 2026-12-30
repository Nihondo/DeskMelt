import XCTest

/// Touches on the demo window (`-DMDemoWindow`) and the mouse input they would send, read from its input log.
final class InputUITests: XCTestCase {
    private var app: XCUIApplication!
    private var canvas: XCUIElement!

    /// A modifier of the key palette acts on a tap only once its double tap (the lock) has failed: wait until the key
    /// shows that it applies to the next key before typing that key.
    @MainActor
    private func waitUntilItApplies(_ modifier: XCUIElement) {
        let applies = XCTNSPredicateExpectation(predicate: NSPredicate(format: "value == %@", "On for the Next Key"), object: modifier)
        XCTAssertEqual(XCTWaiter.wait(for: [applies], timeout: 3), .completed, "\(modifier.value ?? "")")
    }

    @MainActor
    private func launch(touchMode: String, arguments: [String] = []) {
        app = XCUIApplication()
        // The map of the video stays while the tests use it.
        app.launchArguments = ["-DMDemoWindow", "-windowSizeMode", "fit", "-touchMode", touchMode,
                               "-DMNavigatorFadeDelay", "60"] + arguments
        app.launchInEnglish()
        canvas = app.otherElements["RemoteCanvas"]
        XCTAssertTrue(canvas.waitForExistence(timeout: 5))
        app.useKeysMode()
        let touch = app.buttons["TouchMode"]
        XCTAssertTrue(touch.waitForExistence(timeout: 5))
        let modeName = touchMode == "trackpad" ? "Trackpad" : "Touch"
        XCTAssertTrue((touch.value as? String)?.contains(modeName) == true)
    }

    /// I-01: leaving text mode must give the keys back to the video (the text field took them back while its bar was
    /// still leaving, then left with the bar and left nobody to take them: physical keys did not work until another
    /// round trip). Measured on an iPad 2026-11-16 (`keyboardFocus` is read from the demo canvas, it takes nothing).
    @MainActor
    func testVideoOwnsTheKeysAgainAfterTextModeRoundTrip() {
        app = XCUIApplication()
        app.launchArguments = ["-DMDemoWindow"]
        app.launchInEnglish()
        canvas = app.otherElements["RemoteCanvas"]
        XCTAssertTrue(canvas.waitForExistence(timeout: 5))
        let toggle = app.buttons["StageKeyboard"]
        XCTAssertTrue(toggle.waitForExistence(timeout: 5))
        for round in 1...4 {
            toggle.tap() // text mode (the field takes the keys)
            usleep(round % 2 == 0 ? 2_000_000 : 400_000)
            toggle.tap() // keys mode again
            let owned = NSPredicate(format: "label == %@", "keyboardFocus=video")
            XCTAssertEqual(XCTWaiter.wait(for: [XCTNSPredicateExpectation(predicate: owned, object: canvas)], timeout: 4), .completed,
                           "round \(round): the video must own the keys again, without a tap on it")
        }
        canvas.typeKey("a", modifierFlags: [])
        XCTAssertTrue(log.contains("key 0 down"), log)
    }

    @MainActor
    private var log: String {
        // Keyboard layout changes can append resize events after input on a physical iPad.
        app.staticTexts["InputLog"].label.components(separatedBy: ", ")
            .filter { !$0.hasPrefix("resize ") }
            .joined(separator: ", ")
    }

    @MainActor
    func testOneFingerScrollScrollsAndALongPressDrags() {
        launch(touchMode: "oneFingerScroll")
        canvas.tap()
        XCTAssertTrue(log.hasSuffix("down left 1, up left 1"), log)
        let start = canvas.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.7))
        start.press(forDuration: 0.05, thenDragTo: canvas.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.3)))
        let scrolled = log
        XCTAssertTrue(scrolled.contains("scroll 1"), scrolled)
        XCTAssertTrue(scrolled.contains("scroll 4"), scrolled)
        XCTAssertFalse(scrolled.contains("drag"), scrolled)
        // A long press, then a move, drags from where it was pressed.
        sleep(3)
        start.press(forDuration: 0.8, thenDragTo: canvas.coordinate(withNormalizedOffset: CGVector(dx: 0.7, dy: 0.5)))
        XCTAssertTrue(log.hasSuffix("down left 1, drag, up left 1"), log)
        // A long press lifted in place right-clicks, and so does a tap with two fingers.
        canvas.press(forDuration: 0.8)
        XCTAssertTrue(log.hasSuffix("down right 1, up right 1"), log)
        canvas.twoFingerTap()
        XCTAssertTrue(log.hasSuffix("down right 1, up right 1"), log)
    }

    @MainActor
    func testTrackpadMovesTheCursorAndClicksWhereItIs() {
        launch(touchMode: "trackpad")
        let start = canvas.coordinate(withNormalizedOffset: CGVector(dx: 0.3, dy: 0.5))
        start.press(forDuration: 0.05, thenDragTo: canvas.coordinate(withNormalizedOffset: CGVector(dx: 0.6, dy: 0.6)))
        XCTAssertTrue(log.hasSuffix("move"), log)
        XCTAssertFalse(log.contains("down"), log)
        canvas.tap()
        XCTAssertTrue(log.hasSuffix("down left 1, up left 1"), log)
        // A long press lifted in place right-clicks at the cursor, as two fingers do.
        canvas.press(forDuration: 0.8)
        XCTAssertTrue(log.hasSuffix("down right 1, up right 1"), log)
        canvas.twoFingerTap()
        XCTAssertTrue(log.hasSuffix("down right 1, up right 1"), log)
        // A long press, then a move, drags with the cursor.
        sleep(1)
        start.press(forDuration: 0.8, thenDragTo: canvas.coordinate(withNormalizedOffset: CGVector(dx: 0.7, dy: 0.5)))
        XCTAssertTrue(log.hasSuffix("down left 1, drag, up left 1"), log)
    }

    @MainActor
    func testHardwareKeysAreSentAsMacKeyCodes() {
        launch(touchMode: "oneFingerScroll")
        canvas.tap()
        canvas.typeKey("a", modifierFlags: [])
        XCTAssertTrue(log.contains("key 0 down"), log)
        XCTAssertTrue(log.contains("key 0 up"), log)
        canvas.typeKey("s", modifierFlags: .command)
        XCTAssertTrue(log.contains("flags 55"), log)
        XCTAssertTrue(log.contains("key 1 down"), log)
        // The demo's File › Save has ⌘S as a key command in the menu bar (built by now); the key still goes to the
        // remote window as a key, because the video view takes it first.
        XCTAssertTrue(log.contains("menu built"), log)
        XCTAssertFalse(log.contains("menu bar File > Save"), log)
    }

    /// A sheet over the stage (here the settings; the widget picker in I-62's finding) keeps the keys on this device: the
    /// video view stays first responder under a sheet without a text field, and its keys used to reach the remote window.
    /// Once the sheet is gone the keys go to the remote window again.
    @MainActor
    func testKeysStayOnTheDeviceWhileASheetIsUp() {
        launch(touchMode: "oneFingerScroll")
        canvas.tap()
        canvas.typeKey("a", modifierFlags: [])
        XCTAssertTrue(waitForLogContaining("key 0 up"), log)
        app.descendants(matching: .any).matching(identifier: "WindowOptions").firstMatch.tap()
        XCTAssertTrue(app.buttons["StageMenu.settings"].waitForExistence(timeout: 3))
        app.buttons["StageMenu.settings"].tap()
        let settingsBar = app.navigationBars["Settings"]
        XCTAssertTrue(settingsBar.waitForExistence(timeout: 3))
        sleep(1)
        app.typeKey("b", modifierFlags: [])
        app.typeKey("n", modifierFlags: [])
        settingsBar.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).press(
            forDuration: 0.05, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.9)))
        XCTAssertTrue(settingsBar.waitForNonExistence(timeout: 5))
        XCTAssertTrue(canvas.waitForExistence(timeout: 5))
        XCTAssertFalse(log.contains("key 11 "), log) // b
        XCTAssertFalse(log.contains("key 45 "), log) // n
        canvas.typeKey("c", modifierFlags: [])
        XCTAssertTrue(waitForLogContaining("key 8 up"), log)
    }

    /// Review 09b174a..aab214b (Codex, additional check 1): while the keys stay on this device, a remote menu's key command
    /// does not press its item either (the demo's File › Save, ⌘S). UIKit performs it for the press the video view passes on.
    @MainActor
    func testMenuKeyCommandsDoNothingWhileASheetIsUp() {
        launch(touchMode: "oneFingerScroll")
        canvas.tap()
        canvas.typeKey("a", modifierFlags: [])
        XCTAssertTrue(waitForLogContaining("key 0 up"), log)
        XCTAssertTrue(waitForLogContaining("menu built"), log)
        openSettingsSheet()
        app.typeKey("s", modifierFlags: .command)
        _ = XCTWaiter.wait(for: [XCTestExpectation(description: "settle")], timeout: 1)
        XCTAssertFalse(log.contains("menu bar File > Save"), log)
        XCTAssertFalse(log.contains("key 1 "), log)
        closeSettingsSheet()
    }

    /// Review 09b174a..aab214b (agy R3): in text mode a sheet over the stage keeps the keys on this device too: the
    /// stage's text field, still the first responder behind it, does not type into the remote window.
    @MainActor
    func testTextModeKeysStayOnTheDeviceWhileASheetIsUp() {
        launch(touchMode: "oneFingerScroll", arguments: ["-DMUITestEnglishKeyboard"])
        app.buttons["Type with This Device's Keyboard"].tap()
        let field = app.textFields["TextInput"]
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        field.tap()
        let focused = XCTNSPredicateExpectation(predicate: NSPredicate(format: "hasKeyboardFocus == true"), object: field)
        XCTAssertEqual(XCTWaiter.wait(for: [focused], timeout: 3), .completed)
        field.typeKey("c", modifierFlags: [])
        XCTAssertTrue(waitForLogSuffix("text c"), log)
        openSettingsSheet()
        app.typeKey("b", modifierFlags: [])
        app.typeKey("a", modifierFlags: .command)
        _ = XCTWaiter.wait(for: [XCTestExpectation(description: "settle")], timeout: 1)
        XCTAssertFalse(log.contains("text b"), log)
        XCTAssertFalse(log.contains("key 11 "), log) // b
        XCTAssertFalse(log.contains("key 0 "), log) // ⌘A
        closeSettingsSheet()
    }

    /// The stage's settings, a sheet without a text field the keys could go to.
    private func openSettingsSheet() {
        app.descendants(matching: .any).matching(identifier: "WindowOptions").firstMatch.tap()
        XCTAssertTrue(app.buttons["StageMenu.settings"].waitForExistence(timeout: 3))
        app.buttons["StageMenu.settings"].tap()
        XCTAssertTrue(app.navigationBars["Settings"].waitForExistence(timeout: 3))
        sleep(1)
    }

    private func closeSettingsSheet() {
        let settingsBar = app.navigationBars["Settings"]
        settingsBar.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).press(
            forDuration: 0.05, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.9)))
        XCTAssertTrue(settingsBar.waitForNonExistence(timeout: 5))
    }

    /// G-71 follow-up: ⌃ with the arrow keys and ⌃ with 1 … 9 go to the remote machine (a Mac's Spaces; Win+arrows and Win+1 … 9 on a
    /// Windows server): iPadOS does not use them, and they used to stay on the device and do nothing (`KeyForwardingPolicy.tablet`).
    @MainActor
    func testControlWithArrowsAndDigitsIsSentToTheRemoteMachine() {
        launch(touchMode: "oneFingerScroll")
        canvas.tap()
        // The first key after the tap is not always delivered by the simulator: one plain key comes first.
        canvas.typeKey("a", modifierFlags: [])
        XCTAssertTrue(log.contains("key 0 down"), log)
        canvas.typeKey(XCUIKeyboardKey.leftArrow, modifierFlags: .control)
        XCTAssertTrue(log.contains("key 123 down ⌃"), log)
        canvas.typeKey("1", modifierFlags: .control)
        XCTAssertTrue(log.contains("key 18 down ⌃"), log)
    }

    /// G-64 / I-44: a key with a rule (`-DMKeyRemapJSON`, the JSON the settings keep) is sent as its target, with its release;
    /// the other keys are as before.
    @MainActor
    func testHardwareKeyWithARuleIsSentAsItsTarget() {
        let rules = #"{"macServer":[{"from":0,"to":{"keyCode":11,"modifiers":[]}},{"from":8,"to":{"keyCode":0,"modifiers":["command"]}}],"windowsServer":[]}"#
        launch(touchMode: "oneFingerScroll", arguments: ["-DMKeyRemapJSON", rules])
        canvas.tap()
        canvas.typeKey("a", modifierFlags: [])
        XCTAssertTrue(waitForLogSuffix("key 11 down, key 11 up"), log)
        canvas.typeKey("c", modifierFlags: [])
        XCTAssertTrue(waitForLogSuffix("key 0 down ⌘, key 0 up ⌘"), log)
        canvas.typeKey("d", modifierFlags: [])
        XCTAssertTrue(waitForLogSuffix("key 2 down, key 2 up"), log)
        XCTAssertFalse(log.contains("key 8 "), "C was sent as ⌘A: \(log)")
    }

    /// I-44 (review R7, 2026-11-24): a modifier tapped once on the key palette is for the next key, with a rule or without
    /// one. The rule check used to take it for every key and leave a key without a rule with none.
    @MainActor
    func testAPaletteModifierTappedOnceReachesAHardwareKeyWithoutARule() {
        launch(touchMode: "oneFingerScroll")
        app.descendants(matching: .any).matching(identifier: "WindowOptions").firstMatch.tap()
        app.descendants(matching: .any).matching(identifier: "StageMenu.keyPalette").firstMatch.tap()
        app.buttons["Float Key Palette"].tap()
        XCTAssertTrue(app.otherElements["FloatingKeyPalette"].waitForExistence(timeout: 5))
        canvas.tap()
        let control = app.buttons["Control"]
        XCTAssertTrue(control.waitForExistence(timeout: 5))
        control.tap()
        waitUntilItApplies(control)
        canvas.typeKey("a", modifierFlags: [])
        // The press carries it; the release carries only what the palette holds locked (it went with the press).
        XCTAssertTrue(waitForLogSuffix("key 0 down ⌃, key 0 up"), log)
        // It was for that key only.
        canvas.typeKey("a", modifierFlags: [])
        XCTAssertTrue(waitForLogSuffix("key 0 down, key 0 up"), log)
    }

    /// The same in text mode, for a key the field sends as a key (the right arrow): the rule check there took the modifier too.
    @MainActor
    func testTextModePaletteModifierTappedOnceReachesAKeyWithoutARule() {
        launch(touchMode: "oneFingerScroll", arguments: ["-DMUITestEnglishKeyboard"])
        app.buttons["Type with This Device's Keyboard"].tap()
        let field = app.textFields["TextInput"]
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        field.tap()
        let focused = XCTNSPredicateExpectation(predicate: NSPredicate(format: "hasKeyboardFocus == true"), object: field)
        XCTAssertEqual(XCTWaiter.wait(for: [focused], timeout: 3), .completed)
        // The simulator does not always deliver the first key after the focus: plain ones come first.
        field.typeKey("d", modifierFlags: [])
        _ = waitForLogContaining("text d")
        field.typeKey("d", modifierFlags: [])
        XCTAssertTrue(waitForLogContaining("text d"), log)
        let control = app.buttons["Control"]
        // As in the palette test above: the field has the focus when the modifier is tapped.
        field.tap()
        XCTAssertTrue(control.isHittable)
        control.tap()
        waitUntilItApplies(control)
        field.typeKey(XCUIKeyboardKey.rightArrow, modifierFlags: [])
        // The press carries it; the release carries only what the palette holds locked.
        XCTAssertTrue(waitForLogSuffix("key 124 down ⌃, key 124 up"), log)
    }

    /// I-44 (review R3, 2026-11-24): a shortcut with a rule is sent as its target and nothing else happens: the demo's
    /// File › Save (⌘S in the menu bar) must not run for the ⌘S that was replaced by ⌘A.
    @MainActor
    func testAShortcutWithARuleDoesNotAlsoRunTheMenuItemOfTheOriginalChord() {
        let rules = #"{"macServer":[{"from":1,"to":{"keyCode":0,"modifiers":[]}}],"windowsServer":[]}"#
        launch(touchMode: "oneFingerScroll", arguments: ["-DMKeyRemapJSON", rules])
        canvas.tap()
        canvas.typeKey("s", modifierFlags: .command)
        XCTAssertTrue(waitForLogContaining("key 0 down ⌘"), log)
        // The menu bar is built by now (else its absence below would prove nothing); its key command would be performed
        // at once (or not at all): wait a little, then look.
        XCTAssertTrue(waitForLogContaining("menu built"), log)
        _ = XCTWaiter.wait(for: [XCTestExpectation(description: "settle")], timeout: 1)
        XCTAssertFalse(log.contains("menu bar File > Save"), log)
        XCTAssertFalse(log.contains("key 1 "), "⌘S went through as it was: \(log)")
    }

    @MainActor
    private func waitForLogContaining(_ text: String) -> Bool {
        let condition = NSPredicate { _, _ in
            MainActor.assumeIsolated { self.log.contains(text) }
        }
        return XCTWaiter.wait(for: [XCTNSPredicateExpectation(predicate: condition, object: nil)], timeout: 3) == .completed
    }

    /// I-44: in text mode a key with a rule that is not a typing key (the left arrow, which the field sends as a key) is sent as
    /// its target; a typing key is the input method's still, whatever a rule says.
    @MainActor
    func testTextModeSendsAKeyWithARuleAsItsTargetAndLeavesTypingKeysToTheInputMethod() {
        let rules = #"{"macServer":[{"from":123,"to":{"keyCode":11,"modifiers":[]}},{"from":8,"to":{"keyCode":0,"modifiers":[]}}],"windowsServer":[]}"#
        launch(touchMode: "oneFingerScroll", arguments: ["-DMUITestEnglishKeyboard", "-DMKeyRemapJSON", rules])
        app.buttons["Type with This Device's Keyboard"].tap()
        let field = app.textFields["TextInput"]
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        field.tap()
        let focused = XCTNSPredicateExpectation(predicate: NSPredicate(format: "hasKeyboardFocus == true"), object: field)
        XCTAssertEqual(XCTWaiter.wait(for: [focused], timeout: 3), .completed)
        // The first key after the focus is not always delivered by the simulator: a plain one comes first.
        field.typeKey("d", modifierFlags: [])
        XCTAssertTrue(waitForLogSuffix("text d"), log)
        field.typeKey(XCUIKeyboardKey.leftArrow, modifierFlags: [])
        XCTAssertTrue(waitForLogSuffix("key 11 down, key 11 up"), log)
        XCTAssertFalse(log.contains("key 123 "), "the left arrow was sent as B: \(log)")
        // C has a rule too (to A), but it types: the input method sends it as text.
        field.typeKey("c", modifierFlags: [])
        XCTAssertTrue(waitForLogSuffix("text c"), log)
        XCTAssertFalse(log.contains("key 0 "), log)
    }

    /// The window loses only the text bar's room in text mode (I-52); its video moves up so that where the finger last was stays above the
    /// text bar (and the software keyboard), and back down in keys mode.
    @MainActor
    func testTextModeMovesTheVideoAboveTheTextBar() throws {
        launch(touchMode: "oneFingerScroll")
        let canvasFrame = canvas.frame
        canvas.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.97)).tap()
        XCTAssertTrue(log.hasSuffix("down left 1, up left 1"), "The focus tap must land on the fitted video: \(log)")
        XCTAssertEqual(try keyboardShift(), 0)
        app.buttons["Type with This Device's Keyboard"].tap()
        let field = app.textFields["TextInput"]
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        // Since I-52 the bar alone covers nothing (the stage keeps its room): only the software keyboard hides the bottom. Keyboard
        // accessibility frames can describe a hidden keyboard, so the bar's place tells whether it is up.
        let fieldFrame = settledFrame(of: field)
        guard fieldFrame.maxY < app.windows.firstMatch.frame.maxY - 70 else {
            throw XCTSkip("Needs the software keyboard (the simulator's hardware keyboard keeps it away)")
        }
        XCTAssertTrue(waitForKeyboardShift { $0 > 0 })
        // Only the text bar's own room comes off the bottom (I-52); the keyboard resizes nothing.
        XCTAssertEqual(canvas.frame.minY, canvasFrame.minY)
        XCTAssertEqual(canvas.frame.width, canvasFrame.width)
        // The map of the video appears; dragging it up shows the top again, dragging it down the bottom.
        let navigator = app.otherElements["ViewportNavigator"]
        XCTAssertTrue(navigator.waitForExistence(timeout: 5))
        let shifted = try keyboardShift()
        let logBefore = log
        navigator.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
            .press(forDuration: 0.05, thenDragTo: navigator.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0)))
        XCTAssertTrue(waitForKeyboardShift { $0 < shifted })
        let raised = try keyboardShift()
        navigator.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
            .press(forDuration: 0.05, thenDragTo: navigator.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 1)))
        XCTAssertTrue(waitForKeyboardShift { $0 > raised })
        // Moving the view sends nothing to the remote window.
        XCTAssertEqual(log, logBefore)
        app.buttons["Send Keys to the Remote Machine"].tap()
        XCTAssertTrue(waitForKeyboardShift { $0 == 0 })
        XCTAssertTrue(navigator.waitForNonExistence(timeout: 5))
    }

    /// The canvas's value is "zoom, keyboard shift".
    @MainActor
    private func keyboardShift() throws -> Double {
        let parts = (canvas.value as? String ?? "").split(separator: ",")
        return try XCTUnwrap(parts.count == 2 ? Double(parts[1].trimmingCharacters(in: .whitespaces)) : nil)
    }

    @MainActor
    private func waitForKeyboardShift(_ condition: (Double) -> Bool) -> Bool {
        let deadline = Date().addingTimeInterval(5)
        while Date() < deadline {
            if let shift = try? keyboardShift(), condition(shift) { return true }
        }
        return false
    }

    @MainActor
    private func waitForLogSuffix(_ suffix: String) -> Bool {
        let condition = NSPredicate { _, _ in
            MainActor.assumeIsolated { self.log.hasSuffix(suffix) }
        }
        return XCTWaiter.wait(for: [XCTNSPredicateExpectation(predicate: condition, object: nil)], timeout: 3) == .completed
    }

    @MainActor
    func testTextModeSendsComposedTextAndEditingKeys() {
        launch(touchMode: "oneFingerScroll")
        let canvasFrame = canvas.frame
        app.buttons["Type with This Device's Keyboard"].tap()
        let field = app.textFields["TextInput"]
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        if app.keyboards.firstMatch.waitForExistence(timeout: 3) {
            // The keyboard covers the window instead of resizing it; the bar sits on the keyboard. Only the bar's own room
            // comes off the window's bottom (I-52, `testTextModeKeepsTheBarsRoomUnderTheWindow`).
            XCTAssertEqual(canvas.frame.minY, canvasFrame.minY)
            XCTAssertEqual(canvas.frame.width, canvasFrame.width)
            XCTAssertLessThanOrEqual(field.frame.maxY, app.keyboards.firstMatch.frame.minY + 1)
        }
        field.typeText("ab")
        XCTAssertTrue(log.hasSuffix("text a, text b"), log)
        // Delete in the empty field and Return are keys of the remote window.
        field.typeText(XCUIKeyboardKey.delete.rawValue)
        XCTAssertTrue(log.hasSuffix("key 51 down, key 51 up"), log)
        field.typeText("\n")
        XCTAssertTrue(log.hasSuffix("key 36 down, key 36 up"), log)
        // typeText can bring the software keyboard back asynchronously after hardware-key tests. Wait for the bar
        // to follow it before XCTest resolves the arrow's tap coordinate (I-28).
        field.tap()
        var previousFrame: CGRect?
        let barHasSettled = NSPredicate { _, _ in
            MainActor.assumeIsolated {
                let frame = field.frame
                defer { previousFrame = frame }
                // Keyboard accessibility frames can describe a hidden keyboard. Observe the actual bar instead.
                return previousFrame == frame && field.isHittable
            }
        }
        XCTAssertEqual(XCTWaiter.wait(for: [XCTNSPredicateExpectation(predicate: barHasSettled, object: nil)], timeout: 5), .completed)
        app.buttons["Left Arrow"].tap()
        XCTAssertTrue(waitForLogSuffix("key 123 down, key 123 up"), log)
        XCTAssertTrue(app.state == .runningForeground)
    }

    /// Check focus before sending a key: typeText would silently refocus the field and mask lost input after return.
    @MainActor
    func testTextModeLayoutAndInputSurviveReturningFromAnotherApp() {
        launch(touchMode: "oneFingerScroll", arguments: ["-DMUITestEnglishKeyboard"])
        app.useKeysMode() // iPhone starts in text mode; both devices begin this scenario unobscured.
        canvas.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.97)).tap()
        app.buttons["Type with This Device's Keyboard"].tap()
        let field = app.textFields["TextInput"]
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        field.tap()
        let canvasFrame = canvas.frame
        func sendTextAfterCheckingFocus(_ letter: String) {
            let focused = XCTNSPredicateExpectation(predicate: NSPredicate(format: "hasKeyboardFocus == true"), object: field)
            XCTAssertEqual(XCTWaiter.wait(for: [focused], timeout: 5), .completed)
            field.typeText(letter)
            XCTAssertTrue(waitForLogSuffix("text \(letter)"), log)
        }
        sendTextAfterCheckingFocus("a")
        let otherApp = XCUIApplication(bundleIdentifier: "com.apple.Preferences")
        for letter in ["b", "c", "d"] {
            otherApp.activate()
            XCTAssertTrue(otherApp.wait(for: .runningForeground, timeout: 5))
            app.activate()
            XCTAssertTrue(app.wait(for: .runningForeground, timeout: 5))
            // Do not tap TextInput here: foreground restoration itself must recover its keyboard.
            sendTextAfterCheckingFocus(letter)
            XCTAssertEqual(canvas.frame, canvasFrame)
            assertVideoShiftMatchesCurrentTextBar()
        }
        for letter in ["a", "b", "c", "d"] {
            XCTAssertEqual(log.components(separatedBy: ", ").filter { $0 == "text \(letter)" }.count, 1, log)
        }
        app.buttons["Send Keys to the Remote Machine"].tap()
        XCTAssertTrue(field.waitForNonExistence(timeout: 5))
        XCTAssertTrue(waitForKeyboardShift { $0 == 0 })
    }

    @MainActor
    func testHiddenKeyboardDoesNotLeaveItsOldVideoGapAfterReturning() {
        launch(touchMode: "oneFingerScroll", arguments: ["-DMUITestEnglishKeyboard"])
        app.useKeysMode()
        canvas.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.97)).tap()
        app.buttons["Type with This Device's Keyboard"].tap()
        let field = app.textFields["TextInput"]
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        field.tap()
        let hide = app.keyboards.buttons["Hide keyboard"]
        // With a simulated hardware keyboard, the software keyboard may already be hidden.
        if hide.exists, hide.isHittable { hide.tap() }
        let atBottom = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
            MainActor.assumeIsolated { field.frame.maxY > self.canvas.frame.maxY - 70 }
        }, object: nil)
        XCTAssertEqual(XCTWaiter.wait(for: [atBottom], timeout: 5), .completed)
        assertVideoShiftMatchesCurrentTextBar()
        let otherApp = XCUIApplication(bundleIdentifier: "com.apple.Preferences")
        otherApp.activate()
        XCTAssertTrue(otherApp.wait(for: .runningForeground, timeout: 5))
        app.activate()
        XCTAssertTrue(app.wait(for: .runningForeground, timeout: 5))
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        assertVideoShiftMatchesCurrentTextBar()
    }

    /// I-52: text mode keeps the text bar's room under the window. With the keyboard put away the whole window is above the bar
    /// (a fitted window is resized to that room) and nothing counts as hidden; the keyboard coming back covers the room and
    /// resizes nothing; keys mode gives the room back.
    @MainActor
    func testTextModeKeepsTheBarsRoomUnderTheWindow() throws {
        launch(touchMode: "oneFingerScroll", arguments: ["-DMUITestEnglishKeyboard"])
        let keysFrame = settledCanvasFrame()
        app.buttons["Type with This Device's Keyboard"].tap()
        let field = app.textFields["TextInput"]
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        let hide = app.keyboards.buttons["Hide keyboard"]
        // With a simulated hardware keyboard, the software keyboard may not come up at all.
        if hide.waitForExistence(timeout: 2), hide.isHittable { hide.tap() }
        let preset = app.descendants(matching: .any).matching(identifier: "KeyPresets").firstMatch
        XCTAssertTrue(preset.waitForExistence(timeout: 5))
        let window = app.windows.firstMatch
        let barAtBottom = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
            MainActor.assumeIsolated { field.frame.maxY > window.frame.maxY - 70 }
        }, object: nil)
        // An iPhone's keyboard has no key that puts it away.
        guard XCTWaiter.wait(for: [barAtBottom], timeout: 5) == .completed else {
            throw XCTSkip("The software keyboard could not be put away on this device")
        }
        let textFrame = settledCanvasFrame()
        XCTAssertLessThanOrEqual(textFrame.maxY, preset.frame.minY, "The window must end above the bar: \(textFrame), preset: \(preset.frame)")
        XCTAssertEqual(textFrame.minY, keysFrame.minY)
        XCTAssertLessThan(textFrame.height, keysFrame.height)
        XCTAssertTrue(waitForKeyboardShift { $0 == 0 }, "Nothing is hidden: \(canvas.value ?? "nil")")
        // The fitted demo window was resized to the room above the bar.
        XCTAssertTrue(waitForLastResize { abs(Double($0.height) - textFrame.height) <= 1 }, rawLog)
        field.tap()
        if app.keyboards.firstMatch.waitForExistence(timeout: 3) {
            XCTAssertEqual(settledCanvasFrame(), textFrame)
        }
        app.buttons["Send Keys to the Remote Machine"].tap()
        XCTAssertTrue(field.waitForNonExistence(timeout: 5))
        let roomGiven = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
            MainActor.assumeIsolated { self.canvas.frame == keysFrame }
        }, object: nil)
        XCTAssertEqual(XCTWaiter.wait(for: [roomGiven], timeout: 5), .completed, "\(canvas.frame) vs \(keysFrame)")
    }

    /// The canvas's frame once it has stopped moving (two reads 0.3 s apart agree).
    @MainActor
    private func settledCanvasFrame() -> CGRect {
        settledFrame(of: canvas)
    }

    /// An element's frame once it has stopped moving (two reads 0.3 s apart agree).
    @MainActor
    private func settledFrame(of element: XCUIElement) -> CGRect {
        var previous = element.frame
        for _ in 0..<20 {
            usleep(300_000)
            let frame = element.frame
            if frame == previous { return frame }
            previous = frame
        }
        return previous
    }

    /// The input log with the demo window's resize events.
    @MainActor
    private var rawLog: String { app.staticTexts["InputLog"].label }

    /// Waits until the last "resize WxH" of the log meets the condition.
    @MainActor
    private func waitForLastResize(_ condition: (CGSize) -> Bool) -> Bool {
        let deadline = Date().addingTimeInterval(5)
        while Date() < deadline {
            let last = rawLog.components(separatedBy: ", ").last { $0.hasPrefix("resize ") }
            let parts = last?.dropFirst("resize ".count).split(separator: "x").compactMap { Double($0) } ?? []
            if parts.count == 2, condition(CGSize(width: parts[0], height: parts[1])) { return true }
            usleep(200_000)
        }
        return false
    }

    @MainActor
    private func assertVideoShiftMatchesCurrentTextBar() {
        let preset = app.descendants(matching: .any).matching(identifier: "KeyPresets").firstMatch
        XCTAssertTrue(preset.waitForExistence(timeout: 5))
        // The preset button is inside the palette's top row. Allow its padding and pixel rounding.
        XCTAssertTrue(waitForKeyboardShift { shift in
            shift <= max(0, self.canvas.frame.maxY - preset.frame.minY) + 16
        }, "Video shift must follow the bar's current position: \(canvas.value ?? "nil"), preset: \(preset.frame)")
    }

    /// Keep hardware synthesis separate from typeText: their mixture also drops Undo in a plain UITextField (I-21).
    /// Use an English input mode so the ASCII letter is committed rather than held by the device's Japanese IME.
    @MainActor
    func testTextModeSendsHardwareUndoAndRedo() {
        launch(touchMode: "oneFingerScroll", arguments: ["-DMUITestEnglishKeyboard"])
        app.buttons["Type with This Device's Keyboard"].tap()
        let field = app.textFields["TextInput"]
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        field.tap()
        let focused = XCTNSPredicateExpectation(predicate: NSPredicate(format: "hasKeyboardFocus == true"), object: field)
        XCTAssertEqual(XCTWaiter.wait(for: [focused], timeout: 3), .completed)
        field.typeKey("c", modifierFlags: [])
        XCTAssertEqual(log.components(separatedBy: ", ").filter { $0 == "text c" }.count, 1,
                       "Local field: \(field.value ?? "nil"); remote: \(log)")
        field.typeKey("z", modifierFlags: .command)
        XCTAssertTrue(waitForLogSuffix("key 6 down ⌘, key 6 up ⌘"), log)
        field.typeKey("z", modifierFlags: [.command, .shift])
        XCTAssertTrue(waitForLogSuffix("key 6 down ⌘, key 6 up ⌘, key 6 down ⇧⌘, key 6 up ⇧⌘"), log)
        for event in ["key 6 down ⌘", "key 6 up ⌘", "key 6 down ⇧⌘", "key 6 up ⇧⌘"] {
            XCTAssertEqual(log.components(separatedBy: ", ").filter { $0 == event }.count, 1, log)
        }
        XCTAssertTrue(app.state == .runningForeground)
    }

    /// G-65 / I-43: in text mode a ⌘ or ⌃ shortcut and an F key of a hardware keyboard go to the remote window from the field
    /// itself, once (UIKit must not run them on the field too), and type nothing into it.
    @MainActor
    func testTextModeSendsShortcutsAndFunctionKeysOnceAndTypesNothing() {
        launch(touchMode: "oneFingerScroll", arguments: ["-DMUITestEnglishKeyboard"])
        app.buttons["Type with This Device's Keyboard"].tap()
        let field = app.textFields["TextInput"]
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        field.tap()
        let focused = XCTNSPredicateExpectation(predicate: NSPredicate(format: "hasKeyboardFocus == true"), object: field)
        XCTAssertEqual(XCTWaiter.wait(for: [focused], timeout: 3), .completed)
        // The first key after the field took the focus is not always delivered by the simulator: one plain key comes first
        // (as in the undo test below), and the shortcuts are counted after it.
        field.typeKey("c", modifierFlags: [])
        XCTAssertTrue(waitForLogSuffix("text c"), log)
        field.typeKey("b", modifierFlags: .command)
        XCTAssertTrue(waitForLogSuffix("key 11 down ⌘, key 11 up ⌘"), log)
        field.typeKey("b", modifierFlags: .control)
        XCTAssertTrue(waitForLogSuffix("key 11 down ⌃, key 11 up ⌃"), log)
        field.typeKey("a", modifierFlags: .command)
        XCTAssertTrue(waitForLogSuffix("key 0 down ⌘, key 0 up ⌘"), log)
        field.typeKey(XCUIKeyboardKey.F5, modifierFlags: [])
        // (The simulator's synthesized F5 arrives as the key of Mac code 118, F4: any F key proves the point.)
        let functionKeyPair = ["key 96 down, key 96 up", "key 118 down, key 118 up"]
        XCTAssertTrue(functionKeyPair.contains { waitForLogSuffix($0) }, log)
        for event in ["key 11 down ⌘", "key 11 down ⌃", "key 0 down ⌘"] {
            XCTAssertEqual(log.components(separatedBy: ", ").filter { $0 == event }.count, 1, log)
        }
        XCTAssertEqual(log.components(separatedBy: ", ").filter { $0.hasPrefix("text ") }.count, 1, "a shortcut types nothing into the field: \(log)")
        // Typing still goes through the device's input method afterwards.
        field.typeText("x")
        XCTAssertTrue(waitForLogSuffix("text x"), log)
    }

    /// In text mode the bar stays when the software keyboard is put away, and nobody had the keys: the first keys of a hardware
    /// keyboard were lost (Escape on a UAC prompt, seen on an iPad 2026-12-30, W-136). The first key counts, and is sent once.
    @MainActor
    func testTextModeTakesTheFirstHardwareKeyWithTheSoftwareKeyboardPutAway() {
        launchWithTheKeyboardPutAway()
        app.typeKey(XCUIKeyboardKey.leftArrow, modifierFlags: [])
        XCTAssertTrue(waitForLogSuffix("key 123 down, key 123 up"), log)
        XCTAssertEqual(log.components(separatedBy: ", ").filter { $0 == "key 123 down" }.count, 1, log)
        app.typeKey("c", modifierFlags: [])
        XCTAssertTrue(waitForLogSuffix("text c"), log)
        XCTAssertEqual(log.components(separatedBy: ", ").filter { $0 == "text c" }.count, 1, log)
    }

    @MainActor
    func testTextModeTypesTheFirstLetterWithTheSoftwareKeyboardPutAway() {
        launchWithTheKeyboardPutAway()
        app.typeKey("c", modifierFlags: [])
        XCTAssertTrue(waitForLogSuffix("text c"), log)
        app.typeKey("b", modifierFlags: .command)
        XCTAssertTrue(waitForLogSuffix("text c, key 11 down ⌘, key 11 up ⌘"), log)
    }

    @MainActor
    func testTextModeSendsTheFirstTabWithTheSoftwareKeyboardPutAway() {
        launchWithTheKeyboardPutAway()
        app.typeKey(XCUIKeyboardKey.tab, modifierFlags: [])
        XCTAssertTrue(waitForLogSuffix("key 48 down, key 48 up"), log)
        XCTAssertEqual(log.components(separatedBy: ", ").filter { $0 == "key 48 down" }.count, 1, log)
        app.typeKey(XCUIKeyboardKey.tab, modifierFlags: [])
        XCTAssertTrue(waitForLogSuffix("key 48 down, key 48 up, key 48 down, key 48 up"), log)
    }

    @MainActor
    func testTextModeSendsTheFirstShortcutWithTheSoftwareKeyboardPutAway() {
        launchWithTheKeyboardPutAway()
        // Not ⌘B: the demo app's menu has it, and UIKit then performs the menu item before any press comes.
        app.typeKey("k", modifierFlags: .command)
        XCTAssertTrue(waitForLogSuffix("key 40 down ⌘, key 40 up ⌘"), log)
    }

    /// Text mode with the bar on the screen and nobody holding the keys.
    @MainActor
    private func launchWithTheKeyboardPutAway() {
        launch(touchMode: "oneFingerScroll", arguments: ["-DMUITestEnglishKeyboard", "-DMDemoKeyboardAway"])
        app.buttons["Type with This Device's Keyboard"].tap()
        let field = app.textFields["TextInput"]
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        XCTAssertTrue(waitForLogSuffix("keyboard away"), log)
    }

    /// I-44: in text mode DeskMelt's own ⌃⌥⌘ shortcuts (the stage's previous and next window) stay on the device. The empty
    /// field sends a plain cursor key to the remote window, and it used to send ⌃⌥⌘→ / ⌃⌥⌘← as well (no window changed, and the
    /// remote machine was left with ⌃⌥⌘ held; measured on an iPad 2026-11-26).
    @MainActor
    func testTextModeLeavesTheControlOptionCommandArrowShortcutsOnTheDevice() {
        launch(touchMode: "oneFingerScroll", arguments: ["-DMUITestEnglishKeyboard"])
        app.buttons["Type with This Device's Keyboard"].tap()
        let field = app.textFields["TextInput"]
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        field.tap()
        let focused = XCTNSPredicateExpectation(predicate: NSPredicate(format: "hasKeyboardFocus == true"), object: field)
        XCTAssertEqual(XCTWaiter.wait(for: [focused], timeout: 3), .completed)
        // The first key after the field took the focus is not always delivered by the simulator: one plain key comes first.
        field.typeKey("c", modifierFlags: [])
        XCTAssertTrue(waitForLogSuffix("text c"), log)
        field.typeKey(XCUIKeyboardKey.rightArrow, modifierFlags: [.control, .option, .command])
        field.typeKey(XCUIKeyboardKey.leftArrow, modifierFlags: [.control, .option, .command])
        // A plain cursor key afterwards is still a key of the remote window: it is the last event, and the two shortcuts left none.
        field.typeKey(XCUIKeyboardKey.rightArrow, modifierFlags: [])
        XCTAssertTrue(waitForLogSuffix("key 124 down, key 124 up"), log)
        XCTAssertFalse(log.contains("⌃⌥⌘"), "the shortcuts must not reach the remote window: \(log)")
        XCTAssertEqual(log.components(separatedBy: ", ").filter { $0 == "key 124 down" }.count, 1, log)
        XCTAssertEqual(log.components(separatedBy: ", ").filter { $0 == "key 123 down" }.count, 0, log)
    }

    /// The software keyboard's Tab key moved the focus away from the field. (The simulator's kana keyboard has no Tab
    /// key, so the tab is typed.)
    @MainActor
    func testTabIsARemoteKeyAndKeepsTheField() {
        launch(touchMode: "oneFingerScroll")
        app.buttons["Type with This Device's Keyboard"].tap()
        let field = app.textFields["TextInput"]
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        field.typeText("a\t")
        XCTAssertTrue(log.hasSuffix("text a, key 48 down, key 48 up"), log)
        XCTAssertTrue(field.value(forKey: "hasKeyboardFocus") as? Bool ?? false)
        field.typeText("x")
        XCTAssertTrue(log.hasSuffix("text x"), log)
    }

    /// The key palette's modifiers: a tap applies to the next key (a typed character becomes the shortcut), two taps hold
    /// the modifier down on the remote machine until it is tapped again.
    @MainActor
    func testModifiersOfTheKeyPaletteApplyOnceOrStayHeld() {
        launch(touchMode: "oneFingerScroll", arguments: ["-DMUITestEnglishKeyboard"])
        app.buttons["Type with This Device's Keyboard"].tap()
        let field = app.textFields["TextInput"]
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        // As in the editing-key test (I-28), typeText can move the keyboard after its call returns.
        // Wait before both modifier taps, including the first keyboard appearance.
        func settleBar() {
            field.tap()
            var previousFrame: CGRect?
            let barHasSettled = NSPredicate { _, _ in
                MainActor.assumeIsolated {
                    let frame = field.frame
                    defer { previousFrame = frame }
                    return previousFrame == frame && field.isHittable
                }
            }
            XCTAssertEqual(XCTWaiter.wait(for: [XCTNSPredicateExpectation(predicate: barHasSettled, object: nil)], timeout: 5), .completed)
        }
        settleBar()
        let control = app.buttons["Control"]
        control.tap()
        waitUntilItApplies(control)
        field.typeText("c")
        XCTAssertTrue(log.hasSuffix("key 8 down ⌃, key 8 up ⌃"), log)
        field.typeText("c")
        XCTAssertTrue(log.hasSuffix("text c"), log)
        settleBar()
        XCTAssertTrue(control.isHittable)
        control.doubleTap()
        XCTAssertTrue(waitForLogSuffix("flags 59 ⌃"), log)
        app.buttons["Left Arrow"].tap()
        XCTAssertTrue(log.hasSuffix("key 123 down ⌃, key 123 up ⌃"), log)
        control.tap()
        XCTAssertTrue(waitForLogSuffix("flags 59"), log)
    }

    /// A preset chosen in the key palette replaces its keys (and is remembered for the remote app).
    @MainActor
    func testAPresetIsChosenForTheAppInTheKeyPalette() {
        launch(touchMode: "oneFingerScroll")
        app.buttons["Type with This Device's Keyboard"].tap()
        XCTAssertTrue(app.textFields["TextInput"].waitForExistence(timeout: 5))
        XCTAssertFalse(app.buttons["Control C"].exists)
        app.descendants(matching: .any).matching(identifier: "KeyPresets").firstMatch.tap()
        app.buttons["Terminal"].tap()
        let controlC = app.buttons["Control C"]
        XCTAssertTrue(controlC.waitForExistence(timeout: 5))
        controlC.tap()
        XCTAssertTrue(log.hasSuffix("key 8 down ⌃, key 8 up ⌃"), log)
        XCTAssertEqual(app.descendants(matching: .any).matching(identifier: "KeyPresets").firstMatch.value as? String, "Terminal")
    }

    /// In keys mode (no software keyboard) the key palette floats over the window when asked for in the window options: its
    /// mouse actions click and turn the wheel, its modifiers hold, it moves with its grip and folds into one button.
    @MainActor
    func testTheKeyPaletteFloatsInKeysModeWithMouseActions() {
        launch(touchMode: "oneFingerScroll")
        let canvasFrame = canvas.frame
        app.descendants(matching: .any).matching(identifier: "WindowOptions").firstMatch.tap()
        app.descendants(matching: .any).matching(identifier: "StageMenu.keyPalette").firstMatch.tap()
        app.buttons["Float Key Palette"].tap()
        let bar = app.otherElements["FloatingKeyPalette"]
        XCTAssertTrue(bar.waitForExistence(timeout: 5))
        XCTAssertFalse(app.textFields["TextInput"].exists, "no text bar, no software keyboard")
        XCTAssertEqual(canvas.frame, canvasFrame, "the window keeps its place and size")

        app.descendants(matching: .any).matching(identifier: "KeyPresets").firstMatch.tap()
        app.buttons["Novel Game"].tap()
        let scrollUp = app.buttons["Scroll Up"]
        XCTAssertTrue(scrollUp.waitForExistence(timeout: 5))
        scrollUp.tap()
        XCTAssertTrue(log.hasSuffix("wheel 1 0"), log)
        app.buttons["Right Click"].tap()
        XCTAssertTrue(log.hasSuffix("move, down right 1, up right 1"), log)
        let control = app.buttons["Control"]
        control.doubleTap()
        XCTAssertTrue(waitForLogSuffix("flags 59 ⌃"), log)
        app.buttons["Return"].tap()
        XCTAssertTrue(log.hasSuffix("key 36 down ⌃, key 36 up ⌃"), log)
        control.tap()
        XCTAssertTrue(waitForLogSuffix("flags 59"), log)

        let before = bar.frame
        app.descendants(matching: .any)["MoveKeyPalette"].coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
            .press(forDuration: 0.2, thenDragTo: canvas.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.3)))
        XCTAssertLessThan(bar.frame.midY, before.midY - 100, "moved up with its grip")

        app.buttons["FoldKeyPalette"].tap()
        let unfold = app.buttons["UnfoldKeyPalette"]
        XCTAssertTrue(unfold.waitForExistence(timeout: 5))
        XCTAssertFalse(bar.exists)
        unfold.tap()
        XCTAssertTrue(bar.waitForExistence(timeout: 5))
    }

    /// In text mode a floating key palette takes the keys off the text bar (which keeps only its field) and stays above it.
    @MainActor
    func testAFloatingKeyPaletteLeavesTheTextBarWithOnlyItsField() {
        launch(touchMode: "oneFingerScroll")
        app.buttons["Type with This Device's Keyboard"].tap()
        let field = app.textFields["TextInput"]
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        app.descendants(matching: .any).matching(identifier: "KeyPresets").firstMatch.tap()
        app.buttons["Float Key Palette"].tap()
        let bar = app.otherElements["FloatingKeyPalette"]
        XCTAssertTrue(bar.waitForExistence(timeout: 5))
        XCTAssertEqual(app.buttons.matching(identifier: "KeyPresets").count, 1, "the keys are on the floating bar only")
        XCTAssertLessThanOrEqual(bar.frame.maxY, field.frame.minY, "above the text bar and the keyboard")
        let control = app.buttons["Control"]
        control.tap()
        waitUntilItApplies(control)
        field.typeText("c")
        XCTAssertTrue(log.hasSuffix("key 8 down ⌃, key 8 up ⌃"), log)

        app.descendants(matching: .any).matching(identifier: "KeyPresets").firstMatch.tap()
        app.buttons["Float Key Palette"].tap()
        XCTAssertTrue(bar.waitForNonExistence(timeout: 5))
        XCTAssertTrue(app.buttons["Control"].waitForExistence(timeout: 5), "back on the text bar")
    }

    /// The on-screen game pad (I-34), shown from the window options' Game Controller menu: its buttons are sent as the
    /// keys of the app's profile (A is Z in the default one), held while held; another profile changes the keys.
    @MainActor
    func testTheOnScreenGamePadSendsTheKeysOfTheProfile() {
        launch(touchMode: "oneFingerScroll")
        app.descendants(matching: .any).matching(identifier: "WindowOptions").firstMatch.tap()
        app.descendants(matching: .any).matching(identifier: "StageMenu.gameController").firstMatch.tap()
        app.buttons["Show On-Screen Game Pad"].tap()
        XCTAssertTrue(app.buttons["Show On-Screen Game Pad"].waitForNonExistence(timeout: 3), "the menu closed")
        let right = app.otherElements["VirtualGamepadRight"]
        let left = app.otherElements["VirtualGamepadLeft"]
        XCTAssertTrue(right.waitForExistence(timeout: 5))
        XCTAssertTrue(left.exists)

        // Where `VirtualGamepadLayout` puts A (bottom of the diamond) and the D-pad's up arrow, in points from a group's
        // top left. A group is unit + 50 high (the shoulder row and the gap) and unit × 1.7 + 10 wide since the sticks
        // (G-85): the face buttons' square starts after the right stick and its gap.
        let unit = right.frame.height - 50
        func point(_ group: XCUIElement, _ x: CGFloat, _ y: CGFloat) -> XCUICoordinate {
            group.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: x, dy: y))
        }
        let a = point(right, unit * 0.7 + 10 + unit * 0.5, 50 + unit * 0.82)
        a.tap()
        XCTAssertTrue(log.hasSuffix("key 6 down, key 6 up"), log)
        a.press(forDuration: 0.6)
        XCTAssertTrue(log.hasSuffix("key 6 down, key 6 up"), log)
        let up = point(left, unit * 0.5, 50 + unit * 0.2)
        up.tap()
        XCTAssertTrue(log.hasSuffix("key 126 down, key 126 up"), log)

        app.descendants(matching: .any).matching(identifier: "WindowOptions").firstMatch.tap()
        app.descendants(matching: .any).matching(identifier: "StageMenu.gameController").firstMatch.tap()
        app.buttons["Novel Game"].tap()
        XCTAssertTrue(app.buttons["Novel Game"].waitForNonExistence(timeout: 3), "the menu closed")
        a.tap()
        XCTAssertTrue(log.hasSuffix("key 36 down, key 36 up"), log)

        app.descendants(matching: .any).matching(identifier: "WindowOptions").firstMatch.tap()
        app.descendants(matching: .any).matching(identifier: "StageMenu.gameController").firstMatch.tap()
        app.buttons["Show On-Screen Game Pad"].tap()
        XCTAssertTrue(right.waitForNonExistence(timeout: 5))
    }
}

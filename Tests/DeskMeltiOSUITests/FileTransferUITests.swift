import XCTest

final class FileTransferUITests: XCTestCase {
    @MainActor
    func testSendFilesMenuStateOpensAndCancelsFilesPicker() {
        // Without a connected file-drop handler, Send Files is disabled.
        let bare = XCUIApplication()
        bare.launchArguments = ["-DMDemoWindow", "-windowSizeMode", "fit"]
        bare.launchInEnglish()
        XCTAssertTrue(bare.otherElements["RemoteCanvas"].waitForExistence(timeout: 5))
        bare.descendants(matching: .any).matching(identifier: "WindowOptions").firstMatch.tap()
        bare.descendants(matching: .any).matching(identifier: "StageMenu.windowActions").firstMatch.tap()
        let disabledSend = bare.buttons["Send Files…"]
        XCTAssertTrue(disabledSend.waitForExistence(timeout: 3))
        XCTAssertFalse(disabledSend.isEnabled)
        bare.terminate()

        // With file drops enabled, Send Files opens the system Files picker and cancels cleanly back to canvas.
        let app = XCUIApplication()
        app.launchArguments = ["-DMDemoWindow", "-DMFileTransferTest", "-windowSizeMode", "fit"]
        app.launchInEnglish()
        let canvas = app.otherElements["RemoteCanvas"]
        XCTAssertTrue(canvas.waitForExistence(timeout: 5))

        app.descendants(matching: .any).matching(identifier: "WindowOptions").firstMatch.tap()
        app.descendants(matching: .any).matching(identifier: "StageMenu.windowActions").firstMatch.tap()
        let sendFiles = app.buttons["Send Files…"]
        XCTAssertTrue(sendFiles.waitForExistence(timeout: 3))
        XCTAssertTrue(sendFiles.isEnabled)
        sendFiles.tap()

        let browseView = app.otherElements["Browse View (Picker)"].firstMatch
        let cancelPicker = app.buttons["Cancel"].firstMatch
        XCTAssertTrue(
            browseView.waitForExistence(timeout: 8) || cancelPicker.waitForExistence(timeout: 2),
            app.debugDescription
        )
        if cancelPicker.exists && cancelPicker.isHittable {
            cancelPicker.tap()
        } else {
            let navBar = app.navigationBars["FullDocumentManagerViewControllerNavigationBar"].firstMatch
            if navBar.waitForExistence(timeout: 2) {
                navBar.swipeDown(velocity: .fast)
            } else {
                browseView.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.08))
                    .press(
                        forDuration: 0.05,
                        thenDragTo: browseView.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.9))
                    )
            }
        }
        XCTAssertTrue(canvas.waitForExistence(timeout: 5))
    }

    @MainActor
    func testJapaneseSendFilesMenuLabel() {
        let app = XCUIApplication()
        app.launchArguments = ["-DMDemoWindow", "-DMFileTransferTest", "-windowSizeMode", "fit",
                               "-AppleLanguages", "(ja)", "-AppleLocale", "ja_JP"]
        app.launch()
        XCTAssertTrue(app.otherElements["RemoteCanvas"].waitForExistence(timeout: 5))
        app.descendants(matching: .any).matching(identifier: "WindowOptions").firstMatch.tap()
        app.descendants(matching: .any).matching(identifier: "StageMenu.windowActions").firstMatch.tap()
        let sendFiles = app.buttons["ファイルを送信…"]
        XCTAssertTrue(sendFiles.waitForExistence(timeout: 3))
    }

    @MainActor
    func testTransferQueueOverlayShowsOverflowAndCancelsAboveTextBar() {
        let app = XCUIApplication()
        app.launchArguments = ["-DMDemoWindow", "-DMFileTransferTest", "-DMFileTransferQueueDemo",
                               "-DMTextMode", "-windowSizeMode", "fit"]
        app.launchInEnglish()
        XCTAssertTrue(app.otherElements["RemoteCanvas"].waitForExistence(timeout: 5))

        XCTAssertTrue(app.staticTexts["Sending Report.pdf…"].waitForExistence(timeout: 5), app.debugDescription)
        XCTAssertTrue(app.staticTexts["Waiting to send Archive.zip"].exists)
        XCTAssertTrue(app.staticTexts["Waiting to send Notes.txt"].exists)
        XCTAssertFalse(app.staticTexts["Waiting to send Slides.key"].exists)
        XCTAssertTrue(app.staticTexts["1 more transfer"].exists)

        let textInput = app.textFields["TextInput"]
        let reportText = app.staticTexts["Sending Report.pdf…"]
        if textInput.exists {
            XCTAssertLessThan(reportText.frame.maxY, textInput.frame.minY + 2)
        }

        // Cancelling the active transfer invokes onCancelTransfer(1) and promotes Slides.key out of overflow.
        app.descendants(matching: .button).matching(NSPredicate(format: "label == %@", "Cancel")).firstMatch.tap()

        let log = app.staticTexts["InputLog"]
        let cancelled = NSPredicate(format: "label CONTAINS %@", "cancel transfer 1")
        expectation(for: cancelled, evaluatedWith: log)
        waitForExpectations(timeout: 5)
    }

    @MainActor
    func testTransferFailureRefusalBadgeDisplays() {
        let app = XCUIApplication()
        app.launchArguments = ["-DMDemoWindow", "-DMFileTransferTest", "-DMFileTransferFailureDemo", "-windowSizeMode", "fit"]
        app.launchInEnglish()
        XCTAssertTrue(app.otherElements["RemoteCanvas"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.staticTexts["Could not send Denied.txt: This server does not accept files."].waitForExistence(timeout: 5),
                      app.debugDescription)
    }

    @MainActor
    func testDropInteractionStagingDialogForwardingAndCleanupProbe() {
        let app = XCUIApplication()
        app.launchArguments = ["-DMDemoWindow", "-DMDemoDialog", "-DMFileTransferProbe", "-windowSizeMode", "fit"]
        app.launchInEnglish()
        XCTAssertTrue(app.otherElements["RemoteCanvas"].waitForExistence(timeout: 5))

        let log = app.staticTexts["InputLog"]
        let finished = NSPredicate(format: "label CONTAINS %@", "file transfer probe ")
        expectation(for: finished, evaluatedWith: log)
        waitForExpectations(timeout: 15)
        XCTAssertTrue(log.label.contains("file transfer probe passed"), log.label)
    }
}
